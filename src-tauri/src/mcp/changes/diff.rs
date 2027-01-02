//! Configuration text as a tree, and what a change does to it.
//!
//! Two jobs, both for the platforms whose configuration is a Cisco-style
//! indented list (IOS, IOS-XE, NX-OS, AOS-CX):
//!
//! - **Before approval, a predicted diff.** The proposed lines applied to
//!   the running configuration the way such a device applies them —
//!   entering a block opens it, `no …` removes what it names, a setting
//!   that holds one value replaces the one there — and the blocks that
//!   change shown with their lines added and removed. It is a prediction,
//!   and the dialog says so; the device's own result is read back after
//!   the push and compared line by line ([`line_diff`]).
//! - **Reverse commands**, for a device whose own rollback did not work:
//!   what puts each changed block back as it was.
//!
//! Every function here is pure, so each rule has a test.
//!
//! **Cisco ASA** ([`Dialect::Asa`]) is read with rules of its own beside
//! the shared ones. An access list is flat `access-list` lines, one per
//! entry, in an order that matters: an entry is added beside the others,
//! `line N` puts it before the entry at that place (remarks count), and the
//! reverse puts a removed entry back with `line N`. Where the order cannot
//! be put back line by line, the reverse is refused rather than typed out
//! of order. `object network` and `object service` open blocks. ASA prints
//! a pre-shared key, an AAA key or an LDAP password as `*****`
//! ([`masked`]): a reverse line holding one is never typed, and a line
//! typed with such a value took effect where the device shows the setting
//! masked, the value itself being unreadable. Built from Cisco's ASA
//! documentation; none of it has met an ASA.

use std::collections::{HashMap, HashSet};

/// One line of configuration and the lines under it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    pub text: String,
    pub children: Vec<Node>,
}

/// A configuration: its top-level lines in order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tree {
    pub lines: Vec<Node>,
}

/// One line of a diff.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    /// `" "` context, `"+"` added, `"-"` removed.
    pub mark: String,
    pub text: String,
}

impl DiffLine {
    fn new(mark: &str, text: &str) -> DiffLine {
        DiffLine {
            mark: mark.into(),
            text: text.into(),
        }
    }
}

/// Which configuration language a tree is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// IOS, IOS-XE, NX-OS, AOS-CX.
    Cisco,
    Asa,
}

/// What ASA prints in place of a secret it keeps: a pre-shared key, an
/// AAA server's key, an LDAP login password.
pub const ASA_MASK: &str = "*****";

/// Whether a line holds a secret the device printed only as its mask: a
/// line that cannot be typed back, since it would set the mask itself.
pub fn masked(line: &str) -> bool {
    line.split_whitespace().any(|w| w.contains(ASA_MASK))
}

/// The lines a `show running-config` prints that are not configuration.
fn is_noise(line: &str) -> bool {
    let t = line.trim();
    t.is_empty()
        // ASA's header and trailer: `: Saved`, `: Serial Number: …`,
        // `ASA Version …`, `Cryptochecksum:…`, `: end`.
        || t.starts_with(':')
        || t.starts_with("Cryptochecksum:")
        || t.starts_with("ASA Version ")
        // `!` alone separates blocks; `!Time:`, `!Version …` and the like
        // are comments the device writes.
        || t.starts_with('!')
        || t == "end"
        || t.starts_with("Building configuration")
        || t.starts_with("Current configuration")
        || t.starts_with("Last configuration change")
        || t.starts_with("! Last configuration")
        || t.starts_with("!Time:")
        || t.starts_with("!Command:")
        || t.starts_with("version ") && line.starts_with("version")
}

fn indent(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ').count()
}

/// The configuration as a tree, by indentation.
pub fn parse(text: &str) -> Tree {
    let mut tree = Tree::default();
    // (indent, path of indices) for the open blocks.
    let mut stack: Vec<(usize, Vec<usize>)> = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim_end_matches('\r');
        if is_noise(raw) {
            continue;
        }
        let depth = indent(raw);
        let node = Node {
            text: raw.trim().to_string(),
            children: Vec::new(),
        };
        while stack.last().is_some_and(|(d, _)| *d >= depth) {
            stack.pop();
        }
        match stack.last() {
            None => {
                tree.lines.push(node);
                stack.push((depth, vec![tree.lines.len() - 1]));
            }
            Some((_, path)) => {
                let path = path.clone();
                let parent = node_at(&mut tree, &path);
                parent.children.push(node);
                let mut child = path;
                child.push(parent.children.len() - 1);
                stack.push((depth, child));
            }
        }
    }
    tree
}

fn node_at<'a>(tree: &'a mut Tree, path: &[usize]) -> &'a mut Node {
    let mut node = &mut tree.lines[path[0]];
    for i in &path[1..] {
        node = &mut node.children[*i];
    }
    node
}

/// An interface name as the device prints it in its configuration:
/// `Gi1/0/5` → `GigabitEthernet1/0/5`.
pub fn full_interface(name: &str) -> String {
    const LONG: &[(&str, &str)] = &[
        ("hundredgigabitethernet", "HundredGigabitEthernet"),
        ("fortygigabitethernet", "FortyGigabitEthernet"),
        ("twentyfivegige", "TwentyFiveGigE"),
        ("tengigabitethernet", "TenGigabitEthernet"),
        ("twogigabitethernet", "TwoGigabitEthernet"),
        ("fivegigabitethernet", "FiveGigabitEthernet"),
        ("gigabitethernet", "GigabitEthernet"),
        ("fastethernet", "FastEthernet"),
        ("ethernet", "Ethernet"),
        ("port-channel", "Port-channel"),
        ("loopback", "Loopback"),
        ("vlan", "Vlan"),
        ("tunnel", "Tunnel"),
        ("mgmt", "mgmt"),
        ("management", "Management"),
        ("serial", "Serial"),
    ];
    const SHORT: &[(&str, &str)] = &[
        ("hu", "HundredGigabitEthernet"),
        ("fo", "FortyGigabitEthernet"),
        ("twe", "TwentyFiveGigE"),
        ("te", "TenGigabitEthernet"),
        ("tw", "TwoGigabitEthernet"),
        ("fi", "FiveGigabitEthernet"),
        ("gi", "GigabitEthernet"),
        ("gig", "GigabitEthernet"),
        ("fa", "FastEthernet"),
        ("eth", "Ethernet"),
        ("et", "Ethernet"),
        ("po", "Port-channel"),
        ("lo", "Loopback"),
        ("vl", "Vlan"),
        ("tu", "Tunnel"),
    ];
    let name = name.trim();
    let split = name
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(name.len());
    let (word, rest) = name.split_at(split);
    let lower = word.trim().to_ascii_lowercase();
    for (long, proper) in LONG {
        if lower == *long {
            return format!("{proper}{rest}");
        }
    }
    for (short, proper) in SHORT {
        if lower == *short {
            return format!("{proper}{rest}");
        }
    }
    // Any other shortening the device completes: the one name it begins.
    if lower.len() >= 2 && !rest.is_empty() {
        let mut begun = LONG.iter().filter(|(long, _)| long.starts_with(&lower));
        if let (Some((_, proper)), None) = (begun.next(), begun.next()) {
            return format!("{proper}{rest}");
        }
    }
    name.to_string()
}

/// A block-opening line in its canonical spelling (`int gi1/0/5` →
/// `interface GigabitEthernet1/0/5`), or the line itself.
pub fn canonical(line: &str) -> String {
    let t = line.trim();
    let mut words = t.splitn(2, char::is_whitespace);
    let first = words.next().unwrap_or("");
    let rest = words.next().unwrap_or("").trim();
    let f = first.to_ascii_lowercase();
    if !rest.is_empty() && ("interface".starts_with(&f) && f.len() >= 3) {
        // `interface Gi1/0/5`, `interface range …` left alone.
        if rest.to_ascii_lowercase().starts_with("range") {
            return format!("interface {rest}");
        }
        return format!("interface {}", full_interface(rest));
    }
    t.to_string()
}

/// `word` as IOS completes it among `keywords`: itself where it is one,
/// otherwise the one keyword it begins, and `None` where it begins none or
/// several (the device then says it is ambiguous and takes nothing).
fn completed<'a>(word: &str, keywords: &[&'a str]) -> Option<&'a str> {
    if let Some(k) = keywords.iter().find(|k| **k == word) {
        return Some(k);
    }
    let mut it = keywords.iter().filter(|k| k.starts_with(word));
    match (it.next(), it.next()) {
        (Some(k), None) => Some(k),
        _ => None,
    }
}

/// The keywords of a `crypto key` or `crypto pki` line written out in
/// full and in lower case, as IOS reads a line typed shortened (`cry key
/// gen rsa mod 2048`); every other word, a label or a number, as written.
/// A line that is not one of these comes back split into its words, in
/// lower case. The keyword lists are those of the IOS Security Command
/// Reference for `crypto`, `crypto key`, `crypto pki` and `crypto key
/// generate rsa`.
pub fn crypto_spelled(line: &str) -> Vec<String> {
    const CRYPTO: &[&str] = &[
        "ca",
        "call",
        "ctcp",
        "dynamic-map",
        "engine",
        "gdoi",
        "identity",
        "ikev2",
        "ipsec",
        "isakmp",
        "key",
        "keyring",
        "logging",
        "map",
        "mib",
        "pki",
        "provisioning",
        "vpn",
        "wui",
    ];
    const KEY: &[&str] = &[
        "decrypt",
        "encrypt",
        "export",
        "generate",
        "import",
        "lock",
        "move",
        "pubkey-chain",
        "storage",
        "unlock",
        "zeroize",
    ];
    const PKI: &[&str] = &[
        "authenticate",
        "benchmark",
        "cert",
        "certificate",
        "crl",
        "enroll",
        "export",
        "import",
        "profile",
        "server",
        "token",
        "trustpoint",
        "trustpool",
        "validate",
    ];
    const KIND: &[&str] = &["rsa", "ec"];
    const RSA: &[&str] = &[
        "general-keys",
        "usage-keys",
        "signature",
        "encryption",
        "label",
        "modulus",
        "exportable",
        "storage",
        "redundancy",
        "on",
    ];
    const TAKES_VALUE: &[&str] = &["label", "modulus", "storage", "on"];
    let typed: Vec<&str> = line.split_whitespace().collect();
    let lower: Vec<String> = typed.iter().map(|w| w.to_ascii_lowercase()).collect();
    let as_typed = || lower.clone();
    let Some(first) = lower.first() else {
        return Vec::new();
    };
    if !(first.len() >= 3 && "crypto".starts_with(first.as_str())) {
        return as_typed();
    }
    let mut out = vec!["crypto".to_string()];
    let Some(second) = lower.get(1).and_then(|w| completed(w, CRYPTO)) else {
        out.extend(lower[1..].iter().cloned());
        return out;
    };
    out.push(second.to_string());
    let verbs = match second {
        "key" => KEY,
        "pki" => PKI,
        _ => {
            out.extend(lower[2..].iter().cloned());
            return out;
        }
    };
    let Some(verb) = lower.get(2).and_then(|w| completed(w, verbs)) else {
        out.extend(lower[2..].iter().cloned());
        return out;
    };
    out.push(verb.to_string());
    if !(second == "key" && verb == "generate") {
        out.extend(typed[3..].iter().map(|w| w.to_string()));
        return out;
    }
    let Some(kind) = lower.get(3).and_then(|w| completed(w, KIND)) else {
        out.extend(lower[3..].iter().cloned());
        return out;
    };
    out.push(kind.to_string());
    let mut i = 4;
    while i < typed.len() {
        match completed(&lower[i], RSA) {
            Some(k) => {
                out.push(k.to_string());
                if TAKES_VALUE.contains(&k) {
                    if let Some(v) = typed.get(i + 1) {
                        out.push(v.to_string());
                    }
                    i += 1;
                }
            }
            None => out.push(typed[i].to_string()),
        }
        i += 1;
    }
    out
}

/// A line typed in IOS's configuration mode whose effect is kept outside
/// the running configuration: a key pair made, removed, loaded, written out
/// or moved (`crypto key generate`, `zeroize`, `import`, `export`, `move`),
/// and a certificate asked for or loaded (`crypto pki enroll`,
/// `authenticate`, `import`). None is a line of the running configuration,
/// so none is predicted there, looked for there, or reversed from it: a key
/// made by a change stays until someone removes it.
pub fn outside_running(line: &str) -> bool {
    let w = crypto_spelled(line);
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    match w[..] {
        ["crypto", "key", verb, ..] => {
            matches!(verb, "generate" | "zeroize" | "import" | "export" | "move")
        }
        ["crypto", "pki", verb, ..] => matches!(verb, "enroll" | "authenticate" | "import"),
        _ => false,
    }
}

/// Which of `commands` are configuration: every line but those
/// [`outside_running`], and the lines a key or certificate loaded from the
/// terminal is typed in, up to the `quit` that ends them.
pub fn configuration_lines(commands: &[String]) -> Vec<&String> {
    let mut out = Vec::new();
    let mut loading = false;
    for raw in commands {
        let line = raw.trim();
        if loading {
            loading = !line.eq_ignore_ascii_case("quit");
            continue;
        }
        if outside_running(line) {
            let w = crypto_spelled(line);
            loading = w.iter().any(|w| w.eq_ignore_ascii_case("terminal"))
                && w.get(2).is_some_and(|v| v == "import");
            continue;
        }
        out.push(raw);
    }
    out
}

/// Whether typing `typed` takes `existing` out of the configuration: a
/// `no` that names it, or a second value of the same single-valued
/// setting (`ip ssh time-out 90` over `ip ssh time-out 60`).
pub fn replaced_by(existing: &str, typed: &str) -> bool {
    let (existing, typed) = (existing.trim(), typed.trim());
    match typed.strip_prefix("no ") {
        Some(named) => removed_by(existing, &canonical(named)),
        None => {
            !many_valued_in(Dialect::Cisco, existing, true)
                && allowed_words(typed).is_none()
                && key_of(existing) == key_of(typed)
        }
    }
}

/// Lines that open a block at the top level of a Cisco-style
/// configuration.
pub fn opens_block(line: &str) -> bool {
    opens_block_in(Dialect::Cisco, line)
}

/// [`opens_block`] in a dialect.
pub fn opens_block_in(dialect: Dialect, line: &str) -> bool {
    if dialect == Dialect::Asa {
        return asa_opens_block(line);
    }
    let l = canonical(line).to_ascii_lowercase();
    const OPENERS: &[&str] = &[
        "interface ",
        "line ",
        "vlan ",
        "router ",
        "ip access-list ",
        "ipv6 access-list ",
        "mac access-list ",
        "class-map ",
        "policy-map ",
        "route-map ",
        "ip prefix-list ",
        "aaa group server ",
        "crypto ",
        "archive",
        "spanning-tree mst configuration",
        "vrf definition ",
        "vrf context ",
        "ip vrf ",
        "object-group ",
        "monitor session ",
        "track ",
        "key chain ",
        "snmp-server view ",
        "controller ",
        "redundancy",
        "ip dhcp pool ",
        "event manager applet ",
        // AAA servers and the identity-based networking blocks.
        "radius server ",
        "tacacs server ",
        "ldap server ",
        "aaa server radius dynamic-author",
        "service-template ",
        "parameter-map ",
        "template ",
        "dot1x credentials ",
    ];
    !l.starts_with("no ") && OPENERS.iter().any(|o| l.starts_with(o) || l == o.trim_end())
        // `vlan 10` opens a block; `vlan internal allocation …` does not.
        && !(l.starts_with("vlan ") && !l[5..].trim().chars().next().is_some_and(|c| c.is_ascii_digit()))
}

/// Settings that hold more than one value, so a new one is added beside
/// the others instead of replacing them.
///
/// In a dialect, for a line at the top level (`top`) or inside a block.
fn many_valued_in(dialect: Dialect, line: &str, top: bool) -> bool {
    if dialect == Dialect::Asa && asa_many_valued(line, top) {
        return true;
    }
    let l = line.to_ascii_lowercase();
    [
        "ip helper-address",
        "permit",
        "deny",
        "remark",
        "neighbor ",
        "network ",
        "seq ",
        "ip address ", /* secondary handled below */
        "standby ",
        "vrrp ",
        "logging host",
        "logging server",
        "ntp server",
        "snmp-server host",
        "ip route ",
        "ipv6 route ",
        "ip name-server",
        "match ",
        "set ",
        "channel-group",
    ]
    .iter()
    .any(|p| l.starts_with(p))
        && !(l.starts_with("ip address ") && !l.ends_with(" secondary"))
}

/// What identifies a setting, so a second value for it replaces the
/// first: `description`, `switchport access vlan`, `ip address`,
/// `hostname`…
fn key_of(line: &str) -> String {
    key_of_in(Dialect::Cisco, line)
}

/// [`key_of`] in a dialect.
fn key_of_in(dialect: Dialect, line: &str) -> String {
    if dialect == Dialect::Asa {
        if let Some(k) = asa_key(line) {
            return k;
        }
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    let lower = |i: usize| words.get(i).map(|w| w.to_ascii_lowercase());
    let take = match lower(0).as_deref() {
        // Each `ip ssh` setting stands alone: `ip ssh version`, `ip ssh
        // time-out`, `ip ssh rsa keypair-name`, `ip ssh dh min size`, and
        // each list of `ip ssh server|client algorithm <kind>`.
        Some("ip") if lower(1).as_deref() == Some("ssh") => {
            match (lower(2).as_deref(), lower(3).as_deref()) {
                (Some("server" | "client"), Some("algorithm")) => 5,
                (Some("dh"), _) => 5,
                (Some("rsa"), _) => 4,
                _ => 3,
            }
        }
        Some("switchport") => match words.get(1).map(|w| w.to_ascii_lowercase()).as_deref() {
            Some("access") | Some("voice") => 3,
            Some("trunk") => 4.min(words.len()).max(3),
            _ => 2,
        },
        Some("ip")
        | Some("ipv6")
        | Some("spanning-tree")
        | Some("storm-control")
        | Some("power")
        | Some("lldp")
        | Some("cdp") => 2,
        Some("speed")
        | Some("duplex")
        | Some("mtu")
        | Some("description")
        | Some("hostname")
        | Some("shutdown")
        | Some("name")
        | Some("encapsulation")
        | Some("bandwidth") => 1,
        _ => 2,
    };
    words
        .iter()
        .take(take.min(words.len()))
        .map(|w| w.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `existing` is what `no <named>` removes: the words named,
/// in order, at its start (`no description` removes `description X`;
/// `no shutdown` removes `shutdown`).
fn removed_by(existing: &str, named: &str) -> bool {
    let e: Vec<String> = existing
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .collect();
    let n: Vec<String> = named
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .collect();
    !n.is_empty() && e.len() >= n.len() && e[..n.len()] == n[..]
}

const ALLOWED: &str = "switchport trunk allowed vlan";

/// A list of VLANs (`1,10,20-30`) as the VLANs in it.
fn vlans_in(list: &str) -> std::collections::BTreeSet<u16> {
    let mut out = std::collections::BTreeSet::new();
    for part in list.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        if let (Ok(a), Ok(b)) = (a.trim().parse::<u16>(), b.trim().parse::<u16>()) {
            out.extend(a.min(b)..=a.max(b).min(4094));
        }
    }
    out
}

/// VLANs as a device writes a list of them: runs closed up.
fn vlan_list(vlans: &std::collections::BTreeSet<u16>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut run: Option<(u16, u16)> = None;
    for &v in vlans {
        run = match run {
            Some((a, b)) if v == b + 1 => Some((a, v)),
            Some((a, b)) => {
                parts.push(if a == b {
                    a.to_string()
                } else {
                    format!("{a}-{b}")
                });
                Some((v, v))
            }
            None => Some((v, v)),
        };
    }
    if let Some((a, b)) = run {
        parts.push(if a == b {
            a.to_string()
        } else {
            format!("{a}-{b}")
        });
    }
    parts.join(",")
}

/// What a `switchport trunk allowed vlan …` line says after those words:
/// the word that says what to do with the list, and the list.
fn allowed_words(line: &str) -> Option<(String, String)> {
    let l = line.trim().to_ascii_lowercase();
    let rest = l.strip_prefix(ALLOWED)?.trim().to_string();
    let mut words = rest.splitn(2, char::is_whitespace);
    let first = words.next().unwrap_or("").to_string();
    Some(match first.as_str() {
        "add" | "remove" | "except" => (first, words.next().unwrap_or("").replace(' ', "")),
        "all" | "none" => (first, String::new()),
        _ => ("set".into(), rest.replace(' ', "")),
    })
}

/// The VLANs a port's trunk carries, from the lines of its block: its list
/// and the `add` lines a long list is cut into. `None` where it has no
/// list, which is every VLAN.
fn trunk_carries(lines: &[String]) -> Option<std::collections::BTreeSet<u16>> {
    let mut out: Option<std::collections::BTreeSet<u16>> = None;
    for line in lines {
        match allowed_words(line) {
            Some((word, list)) if word == "set" || word == "add" => out
                .get_or_insert_with(Default::default)
                .extend(vlans_in(&list)),
            Some((word, _)) if word == "none" => {
                out.get_or_insert_with(Default::default);
            }
            _ => {}
        }
    }
    out
}

/// A change to the list of VLANs a trunk carries, made to the list that is
/// there: `add` and `remove` change it, `except` and a list replace it,
/// `all` takes it away. A trunk with no list carries every VLAN, so adding
/// to it changes nothing and removing from it leaves the rest.
fn apply_allowed(lines: &mut Vec<Node>, word: &str, list: &str) {
    let texts: Vec<String> = lines.iter().map(|n| n.text.clone()).collect();
    let every = || (1..=4094).collect::<std::collections::BTreeSet<u16>>();
    let now = trunk_carries(&texts);
    let named = vlans_in(list);
    let then = match word {
        "add" => now.map(|mut v| {
            v.extend(&named);
            v
        }),
        "remove" => Some(
            now.unwrap_or_else(every)
                .difference(&named)
                .copied()
                .collect(),
        ),
        "except" => Some(every().difference(&named).copied().collect()),
        "none" => Some(Default::default()),
        "all" => None,
        _ => Some(named),
    };
    let at = lines.iter().position(|n| allowed_words(&n.text).is_some());
    lines.retain(|n| allowed_words(&n.text).is_none());
    if let Some(v) = then {
        let text = if v.is_empty() {
            format!("{ALLOWED} none")
        } else {
            format!("{ALLOWED} {}", vlan_list(&v))
        };
        lines.insert(
            at.unwrap_or(lines.len()).min(lines.len()),
            Node {
                text,
                children: Vec::new(),
            },
        );
    }
}

/// Applies one line inside a block's children (or the top level, `top`).
fn apply_line(dialect: Dialect, lines: &mut Vec<Node>, line: &str, top: bool) {
    let t = line.trim();
    if dialect == Dialect::Asa && top {
        if let Some((no, ace)) = asa_ace_typed(t) {
            apply_ace(lines, &ace, no);
            return;
        }
    }
    if let Some((word, list)) = allowed_words(t) {
        apply_allowed(lines, &word, &list);
        return;
    }
    if let Some(named) = t.strip_prefix("no ") {
        // `no shutdown` on a block that has no `shutdown` is the device's
        // default; nothing to remove. A `no` that names a block removes it.
        let named = canonical(named);
        lines.retain(|n| !removed_by(&n.text, &named));
        return;
    }
    if t.eq_ignore_ascii_case("shutdown") {
        if !lines
            .iter()
            .any(|n| n.text.eq_ignore_ascii_case("shutdown"))
        {
            lines.push(Node {
                text: "shutdown".into(),
                children: Vec::new(),
            });
        }
        return;
    }
    if !many_valued_in(dialect, t, top) {
        let key = key_of_in(dialect, t);
        if let Some(n) = lines
            .iter_mut()
            .find(|n| key_of_in(dialect, &n.text) == key && n.children.is_empty())
        {
            n.text = t.to_string();
            return;
        }
    }
    if !lines.iter().any(|n| n.text == t) {
        lines.push(Node {
            text: t.to_string(),
            children: Vec::new(),
        });
    }
}

/// The configuration after `commands` — the lines a person would type in
/// configuration mode, one per entry, sub-mode lines indented or not.
pub fn apply(before: &Tree, commands: &[String]) -> Tree {
    apply_in(Dialect::Cisco, before, commands)
}

/// [`apply`] in a dialect.
pub fn apply_in(dialect: Dialect, before: &Tree, commands: &[String]) -> Tree {
    applied(dialect, before, commands).0
}

/// A line as it was applied: the block it went in, and whether a `no`
/// found anything to take out.
struct Step {
    block: Option<String>,
    line: String,
    removed: bool,
}

/// A line of a change the predicted configuration does not show, with the
/// block it was typed in: its effect is not known, and is said so.
pub type Untraced = (Option<String>, String);

/// The lines of `commands` the prediction leaves no trace of, or places
/// where the device may not: a `no` that finds nothing to take out (a word
/// shortened, a default the device does not print, a setting deeper than
/// the block it was typed in), a line a later one is taken to replace, a
/// port the device does not have under the name typed, and a setting typed
/// inside a block it is none of.
pub fn untraced(dialect: Dialect, before: &Tree, commands: &[String]) -> Vec<Untraced> {
    let (after, steps) = applied(dialect, before, commands);
    let holds = |block: &Option<String>, line: &str| {
        let lines = match block {
            None => Some(&after.lines),
            Some(b) => after
                .lines
                .iter()
                .find(|n| n.text.eq_ignore_ascii_case(b))
                .map(|n| &n.children),
        };
        lines.is_some_and(|l| l.iter().any(|n| n.text.eq_ignore_ascii_case(line)))
    };
    let mut out: Vec<Untraced> = Vec::new();
    for s in steps {
        let lower = s.line.to_ascii_lowercase();
        let named = lower.strip_prefix("no ").map(str::trim);
        let lost = match named {
            // The device's default, said again.
            Some("shutdown" | "shut" | "description" | "desc") => false,
            Some(_) => !s.removed,
            None if dialect == Dialect::Asa => false,
            None if allowed_words(&s.line).is_some() => false,
            // A port that is not there and that typing its name cannot
            // make: the device has it under another name.
            None if s.block.is_none() && lower.starts_with("interface ") => {
                let name = &lower["interface ".len()..];
                const PORTS: [&str; 5] = ["gigabit", "ethernet", "mgmt", "management", "serial"];
                let made = name.contains('.')
                    || name.starts_with("range")
                    || [
                        "loopback",
                        "vlan",
                        "tunnel",
                        "port-channel",
                        "nve",
                        "bdi",
                        "lag",
                    ]
                    .iter()
                    .any(|m| name.starts_with(m));
                !made
                    && !before
                        .lines
                        .iter()
                        .any(|n| n.text.eq_ignore_ascii_case(&lower))
                    && !PORTS.iter().any(|p| name.contains(p))
            }
            None => !single_valued(&lower) && !holds(&s.block, &s.line),
        };
        let strange = dialect == Dialect::Cisco
            && s.block
                .as_deref()
                .is_some_and(|b| !belongs_in(b, named.unwrap_or(&lower)));
        if (lost || strange) && !out.iter().any(|(b, l)| *b == s.block && *l == s.line) {
            out.push((s.block, s.line));
        }
    }
    out
}

/// A setting a second value of which plainly takes the place of the first.
fn single_valued(line: &str) -> bool {
    [
        "description",
        "hostname",
        "name ",
        "speed",
        "duplex",
        "mtu",
        "encapsulation",
        "bandwidth",
        "shutdown",
        "switchport access vlan",
        "switchport voice vlan",
        "switchport mode",
        "ip address ",
    ]
    .iter()
    .any(|p| line.starts_with(p))
}

/// Whether `line` (lower case, without its `no`) is a setting of the block
/// `header`. The device takes a setting of the top level from inside any
/// block, whatever its indent, so one typed there is not the block's.
fn belongs_in(header: &str, line: &str) -> bool {
    let header = header.to_ascii_lowercase();
    let w: Vec<&str> = line.split_whitespace().collect();
    let (first, second) = (
        w.first().copied().unwrap_or(""),
        w.get(1).copied().unwrap_or(""),
    );
    if header.starts_with("interface ") {
        const OF_A_PORT: &[&str] = &[
            "access-session",
            "active-gateway",
            "address",
            "apply",
            "arp",
            "authentication",
            "autostate",
            "bandwidth",
            "beacon",
            "bfd",
            "carrier-delay",
            "cdp",
            "channel",
            "channel-group",
            "channel-protocol",
            "crypto",
            "cts",
            "dampening",
            "default",
            "delay",
            "description",
            "device-tracking",
            "dot1x",
            "duplex",
            "encapsulation",
            "fabric",
            "fec",
            "flow",
            "flowcontrol",
            "glbp",
            "group",
            "hold-queue",
            "host-reachability",
            "hsrp",
            "ip",
            "ipv4",
            "ipv6",
            "isis",
            "keepalive",
            "l2protocol-tunnel",
            "lacp",
            "lag",
            "link",
            "lldp",
            "load-interval",
            "logging",
            "loop-protect",
            "mab",
            "mac",
            "mac-address",
            "macsec",
            "management",
            "mdix",
            "media-type",
            "medium",
            "member",
            "mka",
            "mls",
            "mtu",
            "name",
            "nameif",
            "nat",
            "negotiation",
            "nmsp",
            "ntp",
            "ospf",
            "ospfv3",
            "peer",
            "platform",
            "poe",
            "port-access",
            "port-security",
            "port-type",
            "power",
            "power-over-ethernet",
            "preempt",
            "priority",
            "priority-flow-control",
            "priority-queue",
            "private-vlan",
            "qos",
            "queue",
            "random-detect",
            "rate-limit",
            "rate-mode",
            "routing",
            "security-level",
            "service-policy",
            "shutdown",
            "shut",
            "snmp",
            "source",
            "source-interface",
            "source-template",
            "spanning-tree",
            "speed",
            "srr-queue",
            "standby",
            "storm-control",
            "switchport",
            "timers",
            "track",
            "tunnel",
            "tx-ring-limit",
            "udld",
            "vlan",
            "vpc",
            "vrf",
            "vrrp",
            "zone-member",
            "allow",
            "forwarding",
            "load-balance",
            "split-horizon",
            "trust",
        ];
        return OF_A_PORT.contains(&first)
            && match first {
                "ip" | "ipv6" => ![
                    "http",
                    "route",
                    "ssh",
                    "domain",
                    "domain-name",
                    "domain-lookup",
                    "name-server",
                    "default-gateway",
                    "default-network",
                    "routing",
                    "access-list",
                    "prefix-list",
                    "scp",
                    "ftp",
                    "tftp",
                    "sla",
                    "forward-protocol",
                    "host",
                    "community-list",
                    "as-path",
                    "local",
                    "unicast-routing",
                    "source-route",
                    "finger",
                    "bootp",
                    "identd",
                    "rcmd",
                    "tacacs",
                    "radius",
                ]
                .contains(&second),
                "logging" => second == "event" || second == "ip",
                "ntp" => ["broadcast", "multicast", "disable"].contains(&second),
                "crypto" => second == "map" || second == "ipsec",
                "spanning-tree" => second != "mode" && second != "mst" || w.len() > 3,
                "snmp" => second == "trap" || second == "ifindex",
                "vlan" => second == "access" || second == "trunk",
                _ => true,
            };
    }
    // Elsewhere, what is plainly the whole device's.
    !([
        "hostname",
        "username",
        "privilege",
        "kron",
        "boot",
        "banner",
        "snmp-server",
        "enable",
        "interface",
        "service",
        "scheduler",
        "event-handler",
    ]
    .contains(&first)
        || first == "ip" && ["http", "ssh", "scp", "routing"].contains(&second)
        || first == "event" && second == "manager"
        || first == "logging"
            && (second == "host" || second.starts_with(|c: char| c.is_ascii_digit()))
        || first == "ntp" && second == "server")
}

fn applied(dialect: Dialect, before: &Tree, commands: &[String]) -> (Tree, Vec<Step>) {
    let mut steps: Vec<Step> = Vec::new();
    let mut after = before.clone();
    // The open block: its index among the top-level lines.
    let mut open: Option<usize> = None;
    for raw in configuration_lines(commands) {
        let indented = raw.starts_with(' ') || raw.starts_with('\t');
        let line = raw.trim();
        if line.is_empty() || line == "!" {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower == "exit" || lower == "end" {
            open = None;
            continue;
        }
        if !indented && opens_block_in(dialect, line) {
            let text = canonical(line);
            let at = match after
                .lines
                .iter()
                .position(|n| n.text.eq_ignore_ascii_case(&text))
            {
                Some(i) => i,
                None => {
                    after.lines.push(Node {
                        text: text.clone(),
                        children: Vec::new(),
                    });
                    after.lines.len() - 1
                }
            };
            open = Some(at);
            steps.push(Step {
                block: None,
                line: text,
                removed: false,
            });
            continue;
        }
        // A `no` naming a whole block at the top level removes it: also one
        // typed while a block is open, where it names an interface, a VLAN
        // or a routing process, which no block holds one of.
        if !indented {
            if let Some(named) = line.strip_prefix("no ") {
                let named = canonical(named);
                let l = named.to_ascii_lowercase();
                let whole = ["interface ", "vlan ", "router "]
                    .iter()
                    .any(|p| l.starts_with(p));
                if opens_block_in(dialect, &named) && (open.is_none() || whole) {
                    let had = after.lines.len();
                    // The open block stays open only where it is found again.
                    let inside = open.take().map(|i| after.lines[i].text.clone());
                    after.lines.retain(|n| !n.text.eq_ignore_ascii_case(&named));
                    if !whole {
                        open = inside.and_then(|t| after.lines.iter().position(|n| n.text == t));
                    }
                    steps.push(Step {
                        block: None,
                        line: line.to_string(),
                        removed: after.lines.len() != had,
                    });
                    continue;
                }
            }
        }
        let into = match open {
            Some(i) if indented || !global_only_in(dialect, line) => Some(i),
            _ => None,
        };
        let scope = |t: &Tree| match into {
            Some(i) => t.lines[i].children.len(),
            None => t.lines.len(),
        };
        let had = scope(&after);
        let block = into.map(|i| after.lines[i].text.clone());
        match open {
            // A line typed flush left while a block is open goes into it
            // unless it is a setting only the top level has.
            Some(i) if indented || !global_only_in(dialect, line) => {
                apply_line(dialect, &mut after.lines[i].children, line, false)
            }
            _ => {
                open = None;
                apply_line(dialect, &mut after.lines, line, true);
            }
        }
        steps.push(Step {
            block,
            line: line.to_string(),
            removed: scope(&after) != had,
        });
    }
    (after, steps)
}

/// Settings that only exist at the top level, so typing one leaves the
/// block that was open (as the device does).
fn global_only_in(dialect: Dialect, line: &str) -> bool {
    let l = line.trim_start_matches("no ").to_ascii_lowercase();
    if dialect == Dialect::Asa {
        return ASA_GLOBAL.iter().any(|p| l.starts_with(p));
    }
    [
        "hostname",
        "ip route",
        "ipv6 route",
        "ip default-gateway",
        "ip domain",
        "ip name-server",
        "snmp-server",
        "logging ",
        "ntp ",
        "username ",
        "aaa ",
        "banner ",
        "service ",
        "clock ",
        "boot ",
        "enable ",
        "vtp ",
        "ip ssh",
        "ip http",
        "spanning-tree mode",
        "spanning-tree vlan",
        "errdisable",
        "cdp run",
        "lldp run",
    ]
    .iter()
    .any(|p| l.starts_with(p))
}

/// The blocks and top-level lines that differ between two trees, each
/// changed block with its own line as context.
pub fn tree_diff(before: &Tree, after: &Tree) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let find = |t: &Tree, text: &str| t.lines.iter().find(|n| n.text == text).cloned();
    let mut seen = HashSet::new();
    for node in before.lines.iter().chain(after.lines.iter()) {
        if !seen.insert(node.text.clone()) {
            continue;
        }
        match (find(before, &node.text), find(after, &node.text)) {
            (Some(b), Some(a)) if b == a => {}
            (Some(b), Some(a)) => {
                out.push(DiffLine::new(" ", &b.text));
                let bset: Vec<String> = b.children.iter().map(flat).collect();
                let aset: Vec<String> = a.children.iter().map(flat).collect();
                for l in &bset {
                    if !aset.contains(l) {
                        out.push(DiffLine::new("-", &format!(" {l}")));
                    }
                }
                for l in &aset {
                    if !bset.contains(l) {
                        out.push(DiffLine::new("+", &format!(" {l}")));
                    }
                }
                // The first entry that matches decides, so one that only
                // moved is a change too.
                if unnumbered_list(&b) {
                    for l in moved(&bset, &aset) {
                        out.push(DiffLine::new("-", &format!(" {l}")));
                        out.push(DiffLine::new("+", &format!(" {l}")));
                    }
                }
            }
            (Some(b), None) => {
                out.push(DiffLine::new("-", &b.text));
                for c in &b.children {
                    out.push(DiffLine::new("-", &format!(" {}", flat(c))));
                }
            }
            (None, Some(a)) => {
                out.push(DiffLine::new("+", &a.text));
                for c in &a.children {
                    out.push(DiffLine::new("+", &format!(" {}", flat(c))));
                }
            }
            (None, None) => {}
        }
    }
    out
}

/// Whether a block is an access list printed without sequence numbers, in
/// which an entry is where it stands and one typed goes to the end.
fn unnumbered_list(n: &Node) -> bool {
    let t = n.text.to_ascii_lowercase();
    ["ip access-list ", "ipv6 access-list ", "mac access-list "]
        .iter()
        .any(|p| t.starts_with(p))
        && !n
            .children
            .iter()
            .any(|c| c.text.starts_with(|c: char| c.is_ascii_digit()))
}

/// The lines of both that stand in another order in `after`: the fewest
/// that, taken out, leave the rest in one order.
fn moved<'a>(before: &[String], after: &'a [String]) -> Vec<&'a String> {
    let place: HashMap<&String, usize> = before.iter().enumerate().map(|(i, l)| (l, i)).collect();
    let common: Vec<(&String, usize)> = after
        .iter()
        .filter_map(|l| place.get(l).map(|&i| (l, i)))
        .collect();
    // The longest run that keeps its order, by the last of each length.
    let mut ends: Vec<usize> = Vec::new();
    let mut from: Vec<Option<usize>> = Vec::new();
    for (k, (_, i)) in common.iter().enumerate() {
        let at = ends.partition_point(|&e| common[e].1 < *i);
        from.push(at.checked_sub(1).map(|p| ends[p]));
        if at == ends.len() {
            ends.push(k);
        } else {
            ends[at] = k;
        }
    }
    let mut stays = HashSet::new();
    let mut next = ends.last().copied();
    while let Some(k) = next {
        stays.insert(k);
        next = from[k];
    }
    common
        .iter()
        .enumerate()
        .filter(|(k, _)| !stays.contains(k))
        .map(|(_, (l, _))| *l)
        .collect()
}

/// The access list whose entries the reverse lines would leave in another
/// order than they had: a removed entry typed again goes to the end, after
/// entries that may take its traffic first.
fn out_of_order<'t>(before: &'t Tree, after: &Tree) -> Option<&'t str> {
    before
        .lines
        .iter()
        .filter(|b| unnumbered_list(b))
        .find_map(|b| {
            let a = after.lines.iter().find(|a| a.text == b.text)?;
            let has = |n: &Node, t: &str| n.children.iter().any(|c| c.text == t);
            let kept = a.children.iter().filter(|c| has(b, &c.text));
            let again = b.children.iter().filter(|c| !has(a, &c.text));
            let back: Vec<&str> = kept.chain(again).map(|c| c.text.as_str()).collect();
            let was: Vec<&str> = b.children.iter().map(|c| c.text.as_str()).collect();
            (back != was).then_some(b.text.as_str())
        })
}

fn flat(n: &Node) -> String {
    if n.children.is_empty() {
        n.text.clone()
    } else {
        format!(
            "{} {{{}}}",
            n.text,
            n.children.iter().map(flat).collect::<Vec<_>>().join("; ")
        )
    }
}

/// The commands that turn `after` back into `before`, block by block:
/// lines added are removed with `no`, lines removed are typed again, a
/// block that was created is removed, a block that was removed is typed
/// again whole.
#[cfg(test)]
pub fn reverse(before: &Tree, after: &Tree) -> Vec<String> {
    reverse_blocks(Dialect::Cisco, before, after)
}

/// The reverse commands (see `reverse`) in a dialect, or why the reverse cannot be typed line by
/// line. On ASA the access lists are put back entry by entry, in their
/// order: an entry the change added is removed, one it removed is put back
/// with `line N` at the place it held, and a change that moves entries
/// relative to each other cannot be undone that way, so it is refused. A
/// binding (`access-group`) the change added is taken off before the
/// entries go, and one it removed is put back last, once its list has its
/// entries again: ASA refuses to bind an empty list, and drops a binding
/// whose list loses its last entry.
pub fn reverse_in(dialect: Dialect, before: &Tree, after: &Tree) -> Result<Vec<String>, String> {
    if dialect == Dialect::Cisco {
        if let Some(list) = out_of_order(before, after) {
            return Err(format!("the entries of `{list}` are printed without sequence numbers, so one put back goes to the end of the list and not where it stood, where another entry may take its traffic first"));
        }
        return Ok(reverse_blocks(dialect, before, after));
    }
    let (mut removals, mut insertions) = (Vec::new(), Vec::new());
    for name in acl_names(&[before, after]) {
        let (b, a) = (acl_entries(before, &name), acl_entries(after, &name));
        for (which, list) in [("before", &b), ("after", &a)] {
            let keys: Vec<String> = list.iter().map(|e| ace_key(e)).collect();
            if keys.iter().enumerate().any(|(i, k)| keys[..i].contains(k)) {
                return Err(format!("access list {name} holds the same entry twice {which} the change, so which of them is which cannot be told line by line"));
            }
        }
        let in_list = |list: &[String], e: &str| list.iter().any(|x| ace_key(x) == ace_key(e));
        let common_b: Vec<String> = b
            .iter()
            .filter(|e| in_list(&a, e))
            .map(|e| ace_key(e))
            .collect();
        let common_a: Vec<String> = a
            .iter()
            .filter(|e| in_list(&b, e))
            .map(|e| ace_key(e))
            .collect();
        if common_b != common_a {
            return Err(format!("the change moves entries of access list {name} relative to each other, and the reverse lines cannot put that order back"));
        }
        for e in a.iter().filter(|e| !in_list(&b, e)) {
            removals.push(format!("no {e}"));
        }
        // The k-th entry put back finds the list holding the entries both
        // share and the k put back before it.
        for (k, (i, e)) in b
            .iter()
            .enumerate()
            .filter(|(_, e)| !in_list(&a, e))
            .enumerate()
        {
            insertions.push(if i < common_b.len() + k {
                at_line(e, i + 1)
            } else {
                e.clone()
            });
        }
    }
    let strip = |t: &Tree| Tree {
        lines: t
            .lines
            .iter()
            .filter(|n| asa_ace(&n.text).is_none())
            .cloned()
            .collect(),
    };
    let rest = reverse_blocks(dialect, &strip(before), &strip(after));
    let binding = |l: &str, no: bool| {
        l.to_ascii_lowercase().starts_with(if no {
            "no access-group "
        } else {
            "access-group "
        })
    };
    let mut out: Vec<String> = rest.iter().filter(|l| binding(l, true)).cloned().collect();
    out.extend(removals);
    out.extend(
        rest.iter()
            .filter(|l| !binding(l, true) && !binding(l, false))
            .cloned(),
    );
    out.extend(insertions);
    out.extend(rest.iter().filter(|l| binding(l, false)).cloned());
    Ok(out)
}

fn reverse_blocks(dialect: Dialect, before: &Tree, after: &Tree) -> Vec<String> {
    let mut out = Vec::new();
    let find = |t: &Tree, text: &str| t.lines.iter().find(|n| n.text == text).cloned();
    let mut seen = HashSet::new();
    for node in after.lines.iter().chain(before.lines.iter()) {
        if !seen.insert(node.text.clone()) {
            continue;
        }
        match (find(before, &node.text), find(after, &node.text)) {
            (Some(b), Some(a)) if b == a => {}
            (Some(b), Some(a)) if b.children.is_empty() && a.children.is_empty() => {
                out.push(b.text.clone());
            }
            (Some(b), Some(a)) => {
                out.push(b.text.clone());
                for c in &a.children {
                    if !b.children.iter().any(|x| x.text == c.text)
                        && !b.children.iter().any(|x| {
                            key_of_in(dialect, &x.text) == key_of_in(dialect, &c.text)
                                && !many_valued_in(dialect, &x.text, false)
                        })
                    {
                        out.push(format!(" {}", negate(&c.text)));
                    }
                }
                for c in &b.children {
                    if !a.children.iter().any(|x| x.text == c.text) {
                        out.push(format!(" {}", c.text));
                    }
                }
                out.push("exit".into());
            }
            (None, Some(a)) => out.push(negate(&a.text)),
            (Some(b), None) => {
                out.push(b.text.clone());
                for c in &b.children {
                    out.push(format!(" {}", c.text));
                }
                if !b.children.is_empty() {
                    out.push("exit".into());
                }
            }
            (None, None) => {}
        }
    }
    out
}

/// `no <line>`, or the line without its `no`.
pub fn negate(line: &str) -> String {
    match line.strip_prefix("no ") {
        Some(rest) => rest.to_string(),
        None => format!("no {line}"),
    }
}

/// A setting a device does not print when it is at its default, so that it
/// took effect where nothing else is set for it: `speed auto` on a port
/// with no `speed` line.
fn unprinted_default(line: &str) -> bool {
    matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "speed auto" | "duplex auto"
    )
}

/// Whether what `commands` set out to do is how `after` stands: each
/// setting as its last line left it, in its block, and each `no …` leaving
/// nothing it names.
///
/// It is the end that is judged, not each line typed. A port bounced with
/// `shutdown` and `no shutdown` ends with no `shutdown`; a VLAN added to a
/// trunk is in the trunk's list, which never holds the word `add`; a
/// default is not printed at all.
#[cfg(test)]
pub fn took_effect(after: &Tree, commands: &[String]) -> Result<(), Vec<String>> {
    took_effect_in(Dialect::Cisco, &Tree::default(), after, commands)
}

/// Whether the lines took effect (see `took_effect`), in a dialect, from the configuration `before` the push.
///
/// On ASA an access list the lines change is asked whole: its entries in
/// the device's order against those [`apply_in`] predicted from `before`,
/// since an entry in the wrong place is not the change approved. A line
/// that sets a value ASA prints as [`ASA_MASK`] took effect where the
/// setting is there, masked: its value cannot be read back.
pub fn took_effect_in(
    dialect: Dialect,
    before: &Tree,
    after: &Tree,
    commands: &[String],
) -> Result<(), Vec<String>> {
    let mut missing = Vec::new();
    if dialect == Dialect::Asa {
        let predicted = apply_in(dialect, before, commands);
        let typed: Vec<String> = commands
            .iter()
            .filter(|c| !c.starts_with([' ', '\t']))
            .filter_map(|c| asa_ace_typed(c.trim()).map(|(_, a)| a.name))
            .collect();
        for name in acl_names(&[before, after, &predicted])
            .into_iter()
            .filter(|n| typed.contains(n))
        {
            let keys = |t: &Tree| {
                acl_entries(t, &name)
                    .iter()
                    .map(|e| ace_key(e))
                    .collect::<Vec<_>>()
            };
            let (want, got) = (acl_entries(&predicted, &name), keys(after));
            if want.iter().map(|e| ace_key(e)).collect::<Vec<_>>() != got {
                let absent: Vec<&String> =
                    want.iter().filter(|e| !got.contains(&ace_key(e))).collect();
                missing.push(if absent.is_empty() {
                    format!(
                        "access list {name} in the order predicted ({} entries)",
                        want.len()
                    )
                } else {
                    absent
                        .iter()
                        .map(|e| e.to_string())
                        .collect::<Vec<_>>()
                        .join("; ")
                });
            }
        }
    }
    // Each line with the block it was typed in (`None`: the top level).
    let mut typed: Vec<(Option<String>, String)> = Vec::new();
    let mut open: Option<String> = None;
    for raw in configuration_lines(commands) {
        let indented = raw.starts_with(' ') || raw.starts_with('\t');
        let line = raw.trim();
        let lower = line.to_ascii_lowercase();
        if line.is_empty() || line == "!" {
            continue;
        }
        if lower == "exit" || lower == "end" {
            open = None;
            continue;
        }
        if !indented && opens_block_in(dialect, line) {
            let text = canonical(line);
            if !after
                .lines
                .iter()
                .any(|n| n.text.eq_ignore_ascii_case(&text))
            {
                missing.push(text.clone());
            }
            open = Some(text);
            continue;
        }
        if !(open.is_some() && (indented || !global_only_in(dialect, line))) {
            open = None;
        }
        // An access list's entries are asked whole, above.
        if dialect == Dialect::Asa && open.is_none() && asa_ace_typed(line).is_some() {
            continue;
        }
        typed.push((open.clone(), line.to_string()));
    }
    // Whether a later line in the same block undoes or replaces this one.
    let overtaken = |i: usize| {
        let (block, line) = &typed[i];
        typed[i + 1..]
            .iter()
            .filter(|(b, _)| b == block)
            .any(
                |(_, later)| match (line.strip_prefix("no "), later.strip_prefix("no ")) {
                    // `shutdown`, then `no shutdown`.
                    (None, Some(named)) => removed_by(line, &canonical(named)),
                    // `no shutdown`, then `shutdown`.
                    (Some(named), None) => removed_by(later, &canonical(named)),
                    // `description a`, then `description b`.
                    (None, None) => {
                        allowed_words(line).is_none()
                            && !many_valued_in(dialect, line, block.is_none())
                            && key_of_in(dialect, line) == key_of_in(dialect, later)
                    }
                    (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                },
            )
    };
    for (i, (block, line)) in typed.iter().enumerate() {
        if overtaken(i) {
            continue;
        }
        let scope: Vec<String> = match block {
            Some(b) => after
                .lines
                .iter()
                .find(|n| n.text.eq_ignore_ascii_case(b))
                .map(|n| n.children.iter().map(|c| c.text.clone()).collect())
                .unwrap_or_default(),
            None => after.lines.iter().map(|n| n.text.clone()).collect(),
        };
        let ok = match (line.strip_prefix("no "), allowed_words(line)) {
            // The trunk's list is asked, not the words that changed it.
            (None, Some((word, list))) => {
                let carried = trunk_carries(&scope);
                let named = vlans_in(&list);
                match word.as_str() {
                    "add" => carried.is_none_or(|c| named.is_subset(&c)),
                    "remove" | "except" => carried.is_some_and(|c| named.is_disjoint(&c)),
                    "all" => carried.is_none(),
                    "none" => carried.is_some_and(|c| c.is_empty()),
                    _ => carried.is_some_and(|c| c == named),
                }
            }
            // `no shutdown`: the device prints nothing for it.
            (Some(named), _) => {
                let named = canonical(named);
                !scope.iter().any(|l| removed_by(l, &named))
            }
            (None, None) => {
                scope.iter().any(|l| l.eq_ignore_ascii_case(line))
                    || (unprinted_default(line) && !scope.iter().any(|l| key_of(l) == key_of(line)))
                    || (dialect == Dialect::Asa && shown_masked(&scope, line))
                    || shown_encrypted(&scope, line)
            }
        };
        if !ok {
            missing.push(match block {
                Some(b) => format!("{b} / {line}"),
                None => line.to_string(),
            });
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing)
    }
}

/// A line diff of two texts: the changed runs with three lines of
/// context around each, as a person reads `diff -u`.
pub fn line_diff(before: &str, after: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = before
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !is_volatile(l))
        .collect();
    let b: Vec<&str> = after
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !is_volatile(l))
        .collect();
    // The common head and tail first: a change touches a few lines of a
    // configuration of thousands.
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (am, bm) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let ops = lcs_ops(am, bm);
    let mut full: Vec<DiffLine> = a[..head].iter().map(|l| DiffLine::new(" ", l)).collect();
    full.extend(ops);
    full.extend(a[a.len() - tail..].iter().map(|l| DiffLine::new(" ", l)));
    // Context of three lines around each change.
    let changed: Vec<usize> = full
        .iter()
        .enumerate()
        .filter(|(_, d)| d.mark != " ")
        .map(|(i, _)| i)
        .collect();
    if changed.is_empty() {
        return Vec::new();
    }
    let keep = |i: usize| changed.iter().any(|c| i + 3 >= *c && i <= c + 3);
    let mut out = Vec::new();
    let mut gap = false;
    for (i, d) in full.into_iter().enumerate() {
        if keep(i) {
            if gap && !out.is_empty() {
                out.push(DiffLine::new(" ", "…"));
            }
            gap = false;
            out.push(d);
        } else {
            gap = true;
        }
    }
    out
}

/// Lines that change on their own between two reads (a timestamp in a
/// header), which a diff would otherwise always show.
fn is_volatile(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("! Last configuration change")
        || t.starts_with("! NVRAM config last updated")
        || t.starts_with("!Time:")
        || t.starts_with("Current configuration")
        || t.starts_with("Building configuration")
        // IOS XR: `!! Last configuration change at <time> by <user>`.
        || t.starts_with("!! Last configuration change")
        || t.starts_with("## Last commit:")
        || t.starts_with("#config-version=")
}

fn lcs_ops(a: &[&str], b: &[&str]) -> Vec<DiffLine> {
    // A middle too long to compare line by line is shown as removed and
    // added whole; a single change never comes near this.
    if a.len() * b.len() > 4_000_000 {
        let mut out: Vec<DiffLine> = a.iter().map(|l| DiffLine::new("-", l)).collect();
        out.extend(b.iter().map(|l| DiffLine::new("+", l)));
        return out;
    }
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        if a[i] == b[j] {
            out.push(DiffLine::new(" ", a[i]));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            out.push(DiffLine::new("-", a[i]));
            i += 1;
        } else {
            out.push(DiffLine::new("+", b[j]));
            j += 1;
        }
    }
    out.extend(a[i..].iter().map(|l| DiffLine::new("-", l)));
    out.extend(b[j..].iter().map(|l| DiffLine::new("+", l)));
    out
}

/// A diff as text, `+`/`-`/` ` in front of each line.
pub fn render(diff: &[DiffLine]) -> String {
    diff.iter()
        .map(|d| format!("{}{}\n", d.mark, d.text))
        .collect()
}

/// ASA's settings that only exist at the top level: typing one leaves the
/// block that was open. `nat` is not one: inside `object network` it is
/// the object's own.
const ASA_GLOBAL: &[&str] = &[
    "access-list ",
    "access-group ",
    "route ",
    "ssh ",
    "http ",
    "telnet ",
    "icmp ",
    "logging ",
    "ntp ",
    "snmp-server ",
    "aaa ",
    "aaa-server ",
    "hostname ",
    "domain-name ",
    "names",
    "name ",
    "mtu ",
    "timeout ",
    "crypto map ",
    "same-security-traffic ",
    "management-access ",
    "service-policy ",
    "banner ",
    "username ",
    "tunnel-group ",
    "group-policy ",
    "object ",
    "object-group ",
    "interface ",
    "failover",
    "monitor-interface ",
    "arp ",
    "dns domain-lookup ",
    "pager ",
    "clock ",
    "boot ",
    "enable ",
    "threat-detection ",
    "asdm ",
    "ftp ",
    "console ",
];

/// The blocks of an ASA configuration, by the line that opens them.
fn asa_opens_block(line: &str) -> bool {
    let l = canonical(line).to_ascii_lowercase();
    if l.starts_with("no ") {
        return false;
    }
    const OPENERS: &[&str] = &[
        "interface ",
        "object network ",
        "object service ",
        "object-group ",
        "crypto ikev1 policy ",
        "crypto ikev2 policy ",
        "crypto ipsec ikev2 ipsec-proposal ",
        "crypto ca trustpoint ",
        "crypto ca certificate chain ",
        "class-map ",
        "policy-map ",
        "router ",
        "dns server-group ",
        "dynamic-access-policy-record ",
        "failover group ",
        "ldap attribute-map ",
        "time-range ",
    ];
    let w: Vec<&str> = l.split_whitespace().collect();
    OPENERS.iter().any(|o| l.starts_with(o))
        || l == "webvpn"
        // `tunnel-group X ipsec-attributes`, `group-policy X attributes`,
        // `username X attributes`.
        || (matches!(w.first(), Some(&"tunnel-group") | Some(&"group-policy") | Some(&"username")) && w.len() == 3 && w[2].ends_with("attributes"))
        // `aaa-server ISE (inside) host 192.0.2.11`.
        || (w.first() == Some(&"aaa-server") && w.get(2).is_some_and(|i| i.starts_with('(')) && w.get(3) == Some(&"host"))
}

/// ASA settings that hold more than one value: a management address
/// (`ssh 192.0.2.0 255.255.255.0 inside`), a route, a twice NAT rule at
/// the top level, an object group's members.
fn asa_many_valued(line: &str, top: bool) -> bool {
    let l = line.trim().to_ascii_lowercase();
    let w: Vec<&str> = l.split_whitespace().collect();
    let address = |i: usize| {
        w.get(i)
            .is_some_and(|x| x.parse::<std::net::Ipv4Addr>().is_ok() || x.contains(':'))
    };
    match w.first().copied() {
        Some("ssh") | Some("http") | Some("telnet") => address(1),
        Some("route") | Some("name") => true,
        Some("nat") => top,
        _ => [
            "network-object",
            "service-object",
            "port-object",
            "group-object",
            "icmp-object",
            "protocol-object",
            "logging host",
            "ntp server",
            "snmp-server host",
            "name-server",
            "inspect ",
        ]
        .iter()
        .any(|p| l.starts_with(p)),
    }
}

/// What identifies an ASA setting where it differs from IOS: a binding by
/// its interface and direction, a crypto map entry by all but its value,
/// an object's one address and one NAT rule.
fn asa_key(line: &str) -> Option<String> {
    let l = line.trim().to_ascii_lowercase();
    let w: Vec<&str> = l.split_whitespace().collect();
    Some(match w.as_slice() {
        ["access-group", _, rest @ ..] if !rest.is_empty() => {
            format!("access-group * {}", rest.join(" "))
        }
        ["crypto", "map", .., _] if w.len() > 3 => w[..w.len() - 1].join(" "),
        ["host" | "subnet" | "range" | "fqdn", ..] => "object address".into(),
        ["nat", ..] => "nat".into(),
        ["service", ..] => "service".into(),
        _ => return None,
    })
}

/// One ASA access-list line: the list it belongs to, the place `line N`
/// asked for, and the entry as the device prints it, without the place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ace {
    pub name: String,
    pub line: Option<usize>,
    pub entry: String,
}

/// An `access-list` line as ASA reads it, or `None` where it is not one
/// (an IOS numbered list is not read here).
pub fn asa_ace(line: &str) -> Option<Ace> {
    let w: Vec<&str> = line.split_whitespace().collect();
    if !w
        .first()
        .is_some_and(|f| f.eq_ignore_ascii_case("access-list"))
        || w.len() < 3
    {
        return None;
    }
    let name = w[1].to_string();
    let (at, rest) = if w[2].eq_ignore_ascii_case("line") {
        (Some(w.get(3)?.parse::<usize>().ok()?), &w[4.min(w.len())..])
    } else {
        (None, &w[2..])
    };
    if rest.is_empty() {
        return None;
    }
    Some(Ace {
        entry: format!("access-list {name} {}", rest.join(" ")),
        name,
        line: at,
    })
}

/// A typed line that adds (`false`) or removes (`true`) an access-list
/// entry.
fn asa_ace_typed(line: &str) -> Option<(bool, Ace)> {
    match line.trim().strip_prefix("no ") {
        Some(rest) => asa_ace(rest).map(|a| (true, a)),
        None => asa_ace(line).map(|a| (false, a)),
    }
}

/// An entry with `line N` put in after its list's name.
fn at_line(entry: &str, n: usize) -> String {
    let w: Vec<&str> = entry.split_whitespace().collect();
    format!("{} {} line {n} {}", w[0], w[1], w[2..].join(" "))
}

/// The port names ASA prints in place of a port number, where the name
/// means one port whatever the protocol: an entry typed with the number
/// is the same entry as the one the device prints with the name.
const ASA_PORTS: &[(&str, &str)] = &[
    ("ftp", "21"),
    ("ssh", "22"),
    ("telnet", "23"),
    ("smtp", "25"),
    ("tacacs", "49"),
    ("domain", "53"),
    ("bootps", "67"),
    ("bootpc", "68"),
    ("tftp", "69"),
    ("www", "80"),
    ("pop3", "110"),
    ("nntp", "119"),
    ("ntp", "123"),
    ("imap4", "143"),
    ("snmp", "161"),
    ("snmptrap", "162"),
    ("bgp", "179"),
    ("ldap", "389"),
    ("https", "443"),
    ("ldaps", "636"),
    ("sqlnet", "1521"),
];

/// What tells one access-list entry from another: its words, lower case,
/// a port name as its number, and no `line N`.
pub fn ace_key(entry: &str) -> String {
    let w: Vec<String> = match asa_ace(entry) {
        Some(a) => a
            .entry
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect(),
        None => entry
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect(),
    };
    let mut out = Vec::with_capacity(w.len());
    let mut ports: u8 = 0;
    for word in w {
        let named = (ports > 0)
            .then(|| {
                ASA_PORTS
                    .iter()
                    .find(|(n, _)| *n == word)
                    .map(|(_, p)| p.to_string())
            })
            .flatten();
        ports = match word.as_str() {
            "eq" | "lt" | "gt" | "neq" => 1,
            "range" => 2,
            _ => ports.saturating_sub(1),
        };
        out.push(named.unwrap_or(word));
    }
    out.join(" ")
}

/// The names of the access lists of `trees`, in the order first met.
fn acl_names(trees: &[&Tree]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in trees {
        for n in &t.lines {
            if let Some(a) = asa_ace(&n.text) {
                if !out.contains(&a.name) {
                    out.push(a.name);
                }
            }
        }
    }
    out
}

/// The entries of access list `name`, in order, as the tree holds them.
pub fn acl_entries(tree: &Tree, name: &str) -> Vec<String> {
    tree.lines
        .iter()
        .filter_map(|n| asa_ace(&n.text))
        .filter(|a| a.name == name)
        .map(|a| a.entry)
        .collect()
}

/// An access-list entry added at its place, or removed. A list left with
/// no entry but remarks loses its bindings, as ASA drops the `access-group`
/// of a list whose last entry is removed.
fn apply_ace(lines: &mut Vec<Node>, ace: &Ace, remove: bool) {
    let key = ace_key(&ace.entry);
    let of_list = |n: &Node| asa_ace(&n.text).is_some_and(|a| a.name == ace.name);
    if remove {
        if let Some(i) = lines
            .iter()
            .position(|n| of_list(n) && ace_key(&n.text) == key)
        {
            lines.remove(i);
        }
        let left = lines.iter().filter(|n| of_list(n)).any(|n| {
            !ace_key(&n.text)
                .split_whitespace()
                .nth(2)
                .is_some_and(|w| w == "remark")
        });
        if !left {
            lines.retain(|n| {
                !n.text
                    .split_whitespace()
                    .take(2)
                    .map(str::to_ascii_lowercase)
                    .eq(["access-group".to_string(), ace.name.to_ascii_lowercase()])
            });
        }
        return;
    }
    if lines.iter().any(|n| of_list(n) && ace_key(&n.text) == key) {
        return;
    }
    let at: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, n)| of_list(n))
        .map(|(i, _)| i)
        .collect();
    let i = match (ace.line, at.last()) {
        (Some(n), _) if n >= 1 && n <= at.len() => at[n - 1],
        (_, Some(last)) => last + 1,
        (_, None) => lines.len(),
    };
    lines.insert(
        i,
        Node {
            text: ace.entry.clone(),
            children: Vec::new(),
        },
    );
}

/// Whether a line set in `scope` is how ASA shows `typed` once set: the
/// same words up to where the device prints the mask in place of the
/// value.
/// Whether a secret typed in clear is held in a form the device prints
/// instead: `key X` shown as `key 7 0822…` (or `key 0 X`), and the same for
/// `password` and `secret`. What it was set to cannot be compared; that it
/// is set can.
fn shown_encrypted(scope: &[String], typed: &str) -> bool {
    let t: Vec<&str> = typed.split_whitespace().collect();
    let Some(at) = t.iter().position(|w| {
        matches!(
            w.to_ascii_lowercase().as_str(),
            "key" | "password" | "secret"
        )
    }) else {
        return false;
    };
    // One value after the word, not one already carrying its type.
    if t.len() != at + 2 || (t[at + 1].len() == 1 && t[at + 1].chars().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    scope.iter().any(|s| {
        let w: Vec<&str> = s.split_whitespace().collect();
        w.len() == at + 3
            && w[..=at]
                .iter()
                .zip(&t[..=at])
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
            && match w[at + 1] {
                "0" => w[at + 2] == t[at + 1],
                "5" | "6" | "7" | "8" | "9" => true,
                _ => false,
            }
    })
}

fn shown_masked(scope: &[String], typed: &str) -> bool {
    let t: Vec<&str> = typed.split_whitespace().collect();
    scope.iter().any(|s| {
        let w: Vec<&str> = s.split_whitespace().collect();
        w.iter()
            .position(|x| x.contains(ASA_MASK))
            .is_some_and(|at| {
                at > 0
                    && t.len() > at
                    && !masked(typed)
                    && t[..at]
                        .iter()
                        .zip(&w[..at])
                        .all(|(a, b)| a.eq_ignore_ascii_case(b))
            })
    })
}

/// Why an ASA line is refused before anything is sent: what the model
/// here cannot predict, and so could neither show nor take back.
pub fn asa_unmodelled(line: &str) -> Option<String> {
    let t = line.trim();
    let l = t.to_ascii_lowercase();
    let w: Vec<&str> = l.split_whitespace().collect();
    if w.first() == Some(&"clear") {
        return Some("it clears configuration wholesale, which Corelens can neither show as a diff nor take back line by line".into());
    }
    let bare = l.strip_prefix("no ").unwrap_or(&l);
    let b: Vec<&str> = bare.split_whitespace().collect();
    if b.first() == Some(&"access-list") {
        let parsed = asa_ace(bare);
        if parsed.is_none() || parsed.as_ref().is_some_and(|a| a.line == Some(0)) {
            return Some("it is not an access-list entry Corelens can place: give the list's name, then `line N` with N from 1 if a place is wanted, then the entry".into());
        }
        if parsed.is_some_and(|a| {
            a.entry
                .split_whitespace()
                .nth(2)
                .is_some_and(|k| k.eq_ignore_ascii_case("rename"))
        }) {
            return Some(
                "renaming an access list is not modelled; propose the entries under their new name"
                    .into(),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNNING: &str = "Building configuration...\n\nCurrent configuration : 512 bytes\n!\nversion 15.2\nhostname SW1\n!\ninterface GigabitEthernet1/0/1\n description uplink\n switchport mode trunk\n!\ninterface GigabitEthernet1/0/24\n description spare\n shutdown\n!\ninterface Vlan10\n ip address 192.0.2.10 255.255.255.0\n!\nip default-gateway 192.0.2.1\nline vty 0 4\n login local\n transport input ssh\nend\n";

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// The first entry that matches decides. Where the device prints no
    /// numbers, one taken out and typed again lands at the end: shown as a
    /// change, and never offered as a way back.
    #[test]
    fn an_entry_that_moves_in_an_unnumbered_list_is_shown_and_not_put_back_out_of_place() {
        let list = |e: &[&str]| {
            parse(&format!(
                "ip access-list extended OUT\n {}\n",
                e.join("\n ")
            ))
        };
        let (deny, web, any) = (
            "deny ip any host 192.0.2.7",
            "permit tcp any any eq 443",
            "permit ip any any",
        );
        let before = list(&[deny, web, any]);
        let typed = lines(&[
            "ip access-list extended OUT",
            &format!(" no {deny}"),
            &format!(" {deny}"),
        ]);
        let after = apply_in(Dialect::Cisco, &before, &typed);
        let shown: Vec<String> = tree_diff(&before, &after)
            .into_iter()
            .filter(|d| d.mark != " ")
            .map(|d| format!("{}{}", d.mark, d.text.trim()))
            .collect();
        assert_eq!(shown, [format!("-{deny}"), format!("+{deny}")]);
        let back = |b: &Tree, a: &Tree| reverse_in(Dialect::Cisco, b, a).is_ok();
        assert!(!back(&before, &after));
        assert!(!back(&before, &list(&[web, any])));
        // The last one goes back where it stood, and so does a numbered one.
        assert!(back(&before, &list(&[deny, web])));
        assert!(back(
            &list(&["10 deny ip any any", "20 permit ip any any"]),
            &list(&["20 permit ip any any"]),
        ));
    }

    #[test]
    fn a_running_config_reads_as_blocks_without_its_headers() {
        let t = parse(RUNNING);
        let tops: Vec<&str> = t.lines.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(
            tops,
            [
                "hostname SW1",
                "interface GigabitEthernet1/0/1",
                "interface GigabitEthernet1/0/24",
                "interface Vlan10",
                "ip default-gateway 192.0.2.1",
                "line vty 0 4"
            ]
        );
        assert_eq!(
            t.lines[2]
                .children
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            ["description spare", "shutdown"]
        );
    }

    #[test]
    fn a_description_replaces_the_one_there_and_the_diff_shows_both() {
        let before = parse(RUNNING);
        let after = apply(
            &before,
            &lines(&[
                "interface Gi1/0/24",
                " description LAB-PORT",
                " no shutdown",
            ]),
        );
        let diff = render(&tree_diff(&before, &after));
        assert_eq!(diff, " interface GigabitEthernet1/0/24\n- description spare\n- shutdown\n+ description LAB-PORT\n");
        assert!(took_effect(
            &after,
            &lines(&[
                "interface Gi1/0/24",
                " description LAB-PORT",
                " no shutdown"
            ])
        )
        .is_ok());
    }

    #[test]
    fn lines_typed_flush_left_go_into_the_open_block_until_a_global_one() {
        let before = parse(RUNNING);
        let after = apply(
            &before,
            &lines(&[
                "interface GigabitEthernet1/0/24",
                "description X",
                "ip route 198.51.100.0 255.255.255.0 192.0.2.1",
            ]),
        );
        assert!(after
            .lines
            .iter()
            .any(|n| n.text == "ip route 198.51.100.0 255.255.255.0 192.0.2.1"));
        assert!(after.lines[2]
            .children
            .iter()
            .any(|c| c.text == "description X"));
    }

    #[test]
    fn reverse_commands_put_the_block_back() {
        let before = parse(RUNNING);
        let cmds = lines(&[
            "interface Gi1/0/24",
            " description LAB-PORT",
            " no shutdown",
            "exit",
            "ip route 198.51.100.0 255.255.255.0 192.0.2.1",
        ]);
        let after = apply(&before, &cmds);
        let back = reverse(&before, &after);
        assert_eq!(
            back,
            lines(&[
                "interface GigabitEthernet1/0/24",
                " description spare",
                " shutdown",
                "exit",
                "no ip route 198.51.100.0 255.255.255.0 192.0.2.1"
            ])
        );
        assert_eq!(
            apply(&after, &back),
            before,
            "the reverse commands restore the configuration exactly"
        );
    }

    #[test]
    fn a_new_block_is_removed_and_a_removed_block_is_typed_again() {
        let before = parse(RUNNING);
        let after = apply(
            &before,
            &lines(&[
                "interface Loopback0",
                " description test",
                "exit",
                "no interface Vlan10",
            ]),
        );
        let back = reverse(&before, &after);
        assert!(
            back.contains(&"no interface Loopback0".to_string()),
            "{back:?}"
        );
        assert!(
            back.windows(2)
                .any(|w| w[0] == "interface Vlan10"
                    && w[1] == " ip address 192.0.2.10 255.255.255.0"),
            "{back:?}"
        );
        // A block typed again lands at the end; the device files it in
        // its own order, so the order of blocks is not compared.
        let sorted = |t: Tree| {
            let mut l = t.lines;
            l.sort_by(|a, b| a.text.cmp(&b.text));
            l
        };
        assert_eq!(sorted(apply(&after, &back)), sorted(before));
    }

    // The check asked for each typed line to be in the configuration as it
    // was typed. A port bounced leaves no `shutdown`, an added VLAN is in
    // the list and never under the word `add`, and a default is not
    // printed: each of these worked and was called a failure.
    #[test]
    fn took_effect_judges_how_a_setting_ends_not_each_line_typed() {
        // A bounce: the later line is how it ends.
        let after = parse("interface GigabitEthernet0/3\n description x\n");
        assert_eq!(
            took_effect(
                &after,
                &lines(&["interface Gi0/3", " shutdown", " no shutdown"])
            ),
            Ok(())
        );
        // And the other way round, left shut.
        let shut = parse("interface GigabitEthernet0/3\n description x\n shutdown\n");
        assert_eq!(
            took_effect(
                &shut,
                &lines(&["interface Gi0/3", " no shutdown", " shutdown"])
            ),
            Ok(())
        );
        assert!(
            took_effect(
                &after,
                &lines(&["interface Gi0/3", " no shutdown", " shutdown"])
            )
            .is_err(),
            "it was to end shut and did not"
        );
        // A description typed twice ends as the second.
        let named = parse("interface GigabitEthernet0/3\n description second\n");
        assert_eq!(
            took_effect(
                &named,
                &lines(&[
                    "interface Gi0/3",
                    " description first",
                    " description second"
                ])
            ),
            Ok(())
        );
    }

    #[test]
    fn a_vlan_added_to_a_trunk_is_looked_for_in_the_trunks_list() {
        let add = lines(&["interface Gi1/0/1", " switchport trunk allowed vlan add 20"]);
        let listed =
            parse("interface GigabitEthernet1/0/1\n switchport trunk allowed vlan 1,10,20\n");
        assert_eq!(took_effect(&listed, &add), Ok(()));
        // In a run of them, and in the second line a long list is cut into.
        let run = parse("interface GigabitEthernet1/0/1\n switchport trunk allowed vlan 1,10-30\n");
        assert_eq!(took_effect(&run, &add), Ok(()));
        let cut = parse("interface GigabitEthernet1/0/1\n switchport trunk allowed vlan 1,10\n switchport trunk allowed vlan add 20,30\n");
        assert_eq!(took_effect(&cut, &add), Ok(()));
        // A trunk with no list carries every VLAN.
        let every = parse("interface GigabitEthernet1/0/1\n switchport mode trunk\n");
        assert_eq!(took_effect(&every, &add), Ok(()));
        // Not there is still not there.
        let without =
            parse("interface GigabitEthernet1/0/1\n switchport trunk allowed vlan 1,10\n");
        assert!(took_effect(&without, &add).is_err());
        // And one taken off is looked for the same way.
        let remove = lines(&[
            "interface Gi1/0/1",
            " switchport trunk allowed vlan remove 10",
        ]);
        assert!(took_effect(&without, &remove).is_err());
        assert_eq!(
            took_effect(
                &parse("interface GigabitEthernet1/0/1\n switchport trunk allowed vlan 1,20\n"),
                &remove
            ),
            Ok(())
        );
    }

    #[test]
    fn a_default_that_is_not_printed_took_effect_where_nothing_else_is_set() {
        let auto = lines(&["interface Gi1/0/1", " speed auto", " duplex auto"]);
        assert_eq!(
            took_effect(
                &parse("interface GigabitEthernet1/0/1\n description x\n"),
                &auto
            ),
            Ok(())
        );
        let fixed = took_effect(
            &parse("interface GigabitEthernet1/0/1\n speed 100\n duplex full\n"),
            &auto,
        )
        .unwrap_err();
        assert_eq!(fixed.len(), 2, "{fixed:?}");
    }

    // The prediction shown for approval read `add 20` as a new list, which
    // said VLANs 1 and 10 were being taken off the trunk.
    #[test]
    fn the_prediction_adds_a_vlan_to_the_list_that_is_there() {
        let b = parse("interface GigabitEthernet1/0/1\n switchport trunk allowed vlan 1,10\n");
        let added = apply(
            &b,
            &lines(&[
                "interface Gi1/0/1",
                " switchport trunk allowed vlan add 20-21",
            ]),
        );
        assert_eq!(render(&tree_diff(&b, &added)), " interface GigabitEthernet1/0/1\n- switchport trunk allowed vlan 1,10\n+ switchport trunk allowed vlan 1,10,20-21\n");
        let removed = apply(
            &added,
            &lines(&[
                "interface Gi1/0/1",
                " switchport trunk allowed vlan remove 10,21",
            ]),
        );
        assert_eq!(
            removed.lines[0].children[0].text,
            "switchport trunk allowed vlan 1,20"
        );
        // A trunk with no list carries every VLAN: adding one changes
        // nothing, and taking one off leaves the rest.
        let every = parse("interface GigabitEthernet1/0/1\n switchport mode trunk\n");
        assert_eq!(
            render(&tree_diff(
                &every,
                &apply(
                    &every,
                    &lines(&["interface Gi1/0/1", " switchport trunk allowed vlan add 20"])
                )
            )),
            ""
        );
        let but = apply(
            &every,
            &lines(&[
                "interface Gi1/0/1",
                " switchport trunk allowed vlan remove 20",
            ]),
        );
        assert_eq!(
            but.lines[0].children[1].text,
            "switchport trunk allowed vlan 1-19,21-4094"
        );
    }

    // `radius server X` opens a block on IOS: its lines were looked for at
    // the top level, so a change that took was called missing, and its
    // reverse typed `no address …` where the device refuses it.
    #[test]
    fn a_radius_server_block_is_judged_and_taken_back_as_a_block() {
        let before = parse(RUNNING);
        let typed = lines(&[
            "aaa new-model",
            "radius server AAA-TEST-1",
            "address ipv4 192.0.2.50 auth-port 1812 acct-port 1813",
            "key EXAMPLE-NOT-A-SECRET",
            "timeout 10",
        ]);
        // How IOS prints it with password encryption on.
        let after = parse(&RUNNING.replace(
            "ip default-gateway",
            "aaa new-model\nradius server AAA-TEST-1\n address ipv4 192.0.2.50 auth-port 1812 acct-port 1813\n timeout 10\n key 7 0000FIXTURE0000\nip default-gateway",
        ));
        assert_eq!(
            took_effect_in(Dialect::Cisco, &before, &after, &typed),
            Ok(())
        );
        let predicted = apply_in(Dialect::Cisco, &before, &typed);
        let back = reverse_in(Dialect::Cisco, &before, &predicted).unwrap();
        assert!(
            back.contains(&"no radius server AAA-TEST-1".to_string()),
            "{back:?}"
        );
        assert!(back.contains(&"no aaa new-model".to_string()), "{back:?}");
        assert!(
            !back.iter().any(|l| l.trim().starts_with("no address")),
            "{back:?}"
        );
        // A key the device does not hold is still missing.
        let no_key = parse(&RUNNING.replace(
            "ip default-gateway",
            "aaa new-model\nradius server AAA-TEST-1\n address ipv4 192.0.2.50 auth-port 1812 acct-port 1813\n timeout 10\nip default-gateway",
        ));
        assert_eq!(
            took_effect_in(Dialect::Cisco, &before, &no_key, &typed).unwrap_err(),
            ["radius server AAA-TEST-1 / key EXAMPLE-NOT-A-SECRET"]
        );
    }

    #[test]
    fn took_effect_names_what_the_device_did_not_take() {
        let before = parse(RUNNING);
        let missing = took_effect(
            &before,
            &lines(&["interface Gi1/0/24", " description LAB-PORT"]),
        )
        .unwrap_err();
        assert_eq!(
            missing,
            ["interface GigabitEthernet1/0/24 / description LAB-PORT"]
        );
    }

    // An ASA access list is flat lines in order, one per entry: a second
    // entry was read as a new value of the first, which it replaced.
    #[test]
    fn a_second_access_list_entry_is_added_beside_the_first() {
        let before = parse("access-list OUT extended permit tcp any host 192.0.2.5 eq https\n");
        let after = apply_in(
            Dialect::Asa,
            &before,
            &lines(&["access-list OUT extended permit tcp any host 192.0.2.6 eq https"]),
        );
        let texts: Vec<&str> = after.lines.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "access-list OUT extended permit tcp any host 192.0.2.5 eq https",
                "access-list OUT extended permit tcp any host 192.0.2.6 eq https"
            ]
        );
    }

    const ASA: &str = ": Saved\n:\nASA Version 9.16(4)\n!\nhostname FW1\ninterface GigabitEthernet1/2\n nameif inside\n security-level 100\n ip address 192.0.2.1 255.255.255.0\nobject network WEB\n host 192.0.2.80\naccess-list IN remark staff\naccess-list IN extended permit tcp any any eq www\naccess-list IN extended permit tcp any any eq https\naccess-list IN extended deny ip any any\naccess-list ONE extended permit icmp any any\naccess-group IN in interface inside\naccess-group ONE in interface outside\ntunnel-group 198.51.100.7 type ipsec-l2l\ntunnel-group 198.51.100.7 ipsec-attributes\n ikev1 pre-shared-key *****\nCryptochecksum:0123456789abcdef\n: end\n";

    fn acl(t: &Tree, name: &str) -> Vec<String> {
        acl_entries(t, name)
    }

    #[test]
    fn an_asa_header_and_trailer_are_not_configuration() {
        let t = parse(ASA);
        assert_eq!(t.lines[0].text, "hostname FW1");
        assert!(!t.lines.iter().any(|n| n.text.starts_with(':')
            || n.text.starts_with("Cryptochecksum")
            || n.text.starts_with("ASA Version")));
        assert!(
            t.lines
                .iter()
                .any(|n| n.text == "object network WEB" && n.children[0].text == "host 192.0.2.80"),
            "an object is a block"
        );
    }

    #[test]
    fn an_entry_typed_at_a_line_goes_before_the_entry_there_and_its_reverse_takes_it_out() {
        let before = parse(ASA);
        let cmds =
            lines(&["access-list IN line 3 extended permit tcp any host 192.0.2.80 eq 8443"]);
        let after = apply_in(Dialect::Asa, &before, &cmds);
        assert_eq!(
            acl(&after, "IN"),
            [
                "access-list IN remark staff",
                "access-list IN extended permit tcp any any eq www",
                "access-list IN extended permit tcp any host 192.0.2.80 eq 8443",
                "access-list IN extended permit tcp any any eq https",
                "access-list IN extended deny ip any any"
            ]
        );
        let back = reverse_in(Dialect::Asa, &before, &after).unwrap();
        assert_eq!(
            back,
            ["no access-list IN extended permit tcp any host 192.0.2.80 eq 8443"]
        );
        assert_eq!(
            acl(&apply_in(Dialect::Asa, &after, &back), "IN"),
            acl(&before, "IN")
        );
        assert_eq!(took_effect_in(Dialect::Asa, &before, &after, &cmds), Ok(()));
        // At the end of the list where no place is given, or past its end.
        let end = apply_in(
            Dialect::Asa,
            &before,
            &lines(&["access-list IN line 40 extended permit udp any any eq domain"]),
        );
        assert_eq!(
            acl(&end, "IN").last().unwrap(),
            "access-list IN extended permit udp any any eq domain"
        );
    }

    #[test]
    fn a_removed_entry_is_put_back_at_its_line() {
        let before = parse(ASA);
        let cmds = lines(&[
            "no access-list IN extended permit tcp any any eq www",
            "no access-list IN remark staff",
        ]);
        let after = apply_in(Dialect::Asa, &before, &cmds);
        let back = reverse_in(Dialect::Asa, &before, &after).unwrap();
        assert_eq!(
            back,
            [
                "access-list IN line 1 remark staff",
                "access-list IN line 2 extended permit tcp any any eq www"
            ]
        );
        assert_eq!(
            acl(&apply_in(Dialect::Asa, &after, &back), "IN"),
            acl(&before, "IN")
        );
        // One removed from the end is typed back at the end, with no place.
        let last = apply_in(
            Dialect::Asa,
            &before,
            &lines(&["no access-list IN extended deny ip any any"]),
        );
        assert_eq!(
            reverse_in(Dialect::Asa, &before, &last).unwrap(),
            ["access-list IN extended deny ip any any"]
        );
    }

    #[test]
    fn a_change_that_reorders_a_list_or_holds_an_entry_twice_has_no_reverse() {
        let before = parse(ASA);
        let moved = apply_in(
            Dialect::Asa,
            &before,
            &lines(&[
                "no access-list IN extended deny ip any any",
                "access-list IN line 1 extended deny ip any any",
            ]),
        );
        assert_eq!(
            acl(&moved, "IN")[0],
            "access-list IN extended deny ip any any"
        );
        assert!(reverse_in(Dialect::Asa, &before, &moved)
            .unwrap_err()
            .contains("order"));
        let twice = parse("access-list IN remark x\naccess-list IN extended permit ip any any\naccess-list IN remark x\n");
        let after = apply_in(
            Dialect::Asa,
            &twice,
            &lines(&["access-list IN extended deny ip any any"]),
        );
        assert!(reverse_in(Dialect::Asa, &twice, &after)
            .unwrap_err()
            .contains("twice"));
    }

    #[test]
    fn a_list_emptied_loses_its_binding_and_its_reverse_binds_it_again_last() {
        let before = parse(ASA);
        let after = apply_in(
            Dialect::Asa,
            &before,
            &lines(&["no access-list ONE extended permit icmp any any"]),
        );
        assert!(
            !after
                .lines
                .iter()
                .any(|n| n.text.starts_with("access-group ONE")),
            "ASA drops the binding of an emptied list"
        );
        let back = reverse_in(Dialect::Asa, &before, &after).unwrap();
        assert_eq!(
            back,
            [
                "access-list ONE extended permit icmp any any",
                "access-group ONE in interface outside"
            ]
        );
        // A list and its binding added together: the binding goes first.
        let added = apply_in(
            Dialect::Asa,
            &before,
            &lines(&[
                "access-list DMZ extended permit ip any any",
                "access-group DMZ in interface dmz",
            ]),
        );
        assert_eq!(
            reverse_in(Dialect::Asa, &before, &added).unwrap(),
            [
                "no access-group DMZ in interface dmz",
                "no access-list DMZ extended permit ip any any"
            ]
        );
        // A binding moved to another list on the same interface replaces it.
        let rebound = apply_in(
            Dialect::Asa,
            &before,
            &lines(&["access-group ONE in interface inside"]),
        );
        assert!(!rebound
            .lines
            .iter()
            .any(|n| n.text == "access-group IN in interface inside"));
    }

    #[test]
    fn an_entry_the_device_prints_with_a_port_name_is_the_one_typed_with_its_number() {
        assert_eq!(
            ace_key("access-list IN line 2 extended permit tcp any host 192.0.2.80 eq 443"),
            ace_key("access-list IN extended permit tcp any host 192.0.2.80 eq https")
        );
        assert_ne!(
            ace_key("access-list IN extended permit tcp host 192.0.2.22 any eq 443"),
            ace_key("access-list IN extended permit tcp host 192.0.2.22 any eq 22")
        );
        // Only a port is a port: an address named `www` stays a name.
        assert_eq!(
            ace_key("access-list IN extended permit tcp any object www"),
            "access-list in extended permit tcp any object www"
        );
    }

    #[test]
    fn a_secret_asa_masks_took_effect_where_its_setting_is_shown_masked_and_is_never_typed_back() {
        let before = parse(ASA);
        let cmds = lines(&[
            "tunnel-group 198.51.100.7 ipsec-attributes",
            " ikev1 pre-shared-key fixture-new-psk",
        ]);
        let device = parse(ASA);
        assert_eq!(
            took_effect_in(Dialect::Asa, &before, &device, &cmds),
            Ok(()),
            "the device shows it as *****"
        );
        let after = apply_in(Dialect::Asa, &before, &cmds);
        let back = reverse_in(Dialect::Asa, &before, &after).unwrap();
        assert!(
            back.iter().any(|l| masked(l)),
            "the reverse holds the mask, so it is not typed: {back:?}"
        );
        let gone = parse(&ASA.replace(" ikev1 pre-shared-key *****\n", ""));
        assert!(took_effect_in(Dialect::Asa, &before, &gone, &cmds).is_err());
    }

    #[test]
    fn an_access_list_out_of_its_predicted_order_did_not_take_effect() {
        let before = parse(ASA);
        let cmds =
            lines(&["access-list IN line 2 extended permit tcp any host 192.0.2.80 eq 8443"]);
        let appended = parse(&ASA.replace("access-list IN extended deny ip any any\n", "access-list IN extended deny ip any any\naccess-list IN extended permit tcp any host 192.0.2.80 eq 8443\n"));
        let said = took_effect_in(Dialect::Asa, &before, &appended, &cmds).unwrap_err();
        assert!(said[0].contains("order"), "{said:?}");
    }

    #[test]
    fn what_the_asa_model_cannot_predict_is_named() {
        assert!(asa_unmodelled("clear configure access-list IN").is_some());
        assert!(asa_unmodelled("no access-list IN").is_some());
        assert!(asa_unmodelled("access-list IN line 0 extended permit ip any any").is_some());
        assert!(asa_unmodelled("access-list IN line two extended permit ip any any").is_some());
        assert!(asa_unmodelled("access-list IN line 2 extended permit ip any any").is_none());
        assert!(asa_unmodelled("object network WEB").is_none());
    }

    #[test]
    fn interface_abbreviations_are_spelled_out() {
        assert_eq!(full_interface("Gi1/0/5"), "GigabitEthernet1/0/5");
        assert_eq!(full_interface("te1/1/1"), "TenGigabitEthernet1/1/1");
        assert_eq!(full_interface("Po10"), "Port-channel10");
        assert_eq!(full_interface("vlan 10"), "Vlan10");
        assert_eq!(canonical("int gi1/0/5"), "interface GigabitEthernet1/0/5");
    }

    #[test]
    fn a_line_diff_shows_the_change_with_its_context_and_ignores_timestamps() {
        let before = "! Last configuration change at 10:00\nhostname SW1\na\nb\nc\nd\ne\nf\ng\nh\n";
        let after = "! Last configuration change at 10:05\nhostname SW1\na\nb\nc\nd2\ne\nf\ng\nh\n";
        let d = render(&line_diff(before, after));
        assert_eq!(d, " a\n b\n c\n-d\n+d2\n e\n f\n g\n");
        assert!(line_diff("x\ny\n", "x\ny\n").is_empty());
    }
}

#[cfg(test)]
mod ssh_and_keys {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    const RUNNING: &str = "hostname ACCESS-SW1\n!\nip domain name example.test\nip ssh time-out 60\nip ssh version 2\n!\ninterface Vlan1\n ip address 192.0.2.10 255.255.255.0\n!\nline vty 0 4\n transport input ssh\n";

    fn hardening() -> Vec<String> {
        lines(&[
            "crypto key generate rsa general-keys label LAB-SSH-KEY modulus 2048",
            "ip ssh rsa keypair-name LAB-SSH-KEY",
            "ip ssh version 2",
            "ip ssh dh min size 2048",
            "ip ssh server algorithm encryption aes256-ctr aes192-ctr aes128-ctr",
            "ip ssh server algorithm mac hmac-sha1",
        ])
    }

    // Each `ip ssh` line is a setting of its own: the prediction once kept
    // only the last of them, in place of `ip ssh time-out 60`, which none
    // of them names, and showed the key made as a configuration line.
    #[test]
    fn each_ip_ssh_line_is_its_own_setting_and_a_key_made_is_not_configuration() {
        let before = parse(RUNNING);
        let after = apply(&before, &hardening());
        let d = render(&tree_diff(&before, &after));
        assert_eq!(
            d,
            "+ip ssh rsa keypair-name LAB-SSH-KEY\n+ip ssh dh min size 2048\n+ip ssh server algorithm encryption aes256-ctr aes192-ctr aes128-ctr\n+ip ssh server algorithm mac hmac-sha1\n",
            "{d}"
        );
        // A second value of the same setting still replaces the first.
        let again = apply(
            &after,
            &lines(&[
                "ip ssh time-out 90",
                "ip ssh server algorithm mac hmac-sha2-256",
            ]),
        );
        let d = render(&tree_diff(&after, &again));
        assert!(d.contains("-ip ssh time-out 60\n"), "{d}");
        assert!(d.contains("+ip ssh time-out 90\n"), "{d}");
        assert!(
            d.contains("-ip ssh server algorithm mac hmac-sha1\n"),
            "{d}"
        );
        assert!(
            d.contains("+ip ssh server algorithm mac hmac-sha2-256\n"),
            "{d}"
        );
        assert!(!d.contains("encryption"), "{d}");
    }

    // A key is made, removed or loaded outside the running configuration:
    // its reverse is never worked out from the configuration, and above all
    // is never `crypto key zeroize`, which would take a key away.
    #[test]
    fn a_key_line_is_outside_the_running_configuration_and_is_never_reversed() {
        for l in [
            "crypto key generate rsa general-keys label LAB-SSH-KEY modulus 2048",
            "crypto key generate rsa modulus 2048",
            "crypto key zeroize rsa LAB-SSH-KEY",
            "crypto key import rsa LAB-SSH-KEY pem terminal",
            "crypto key export rsa LAB-SSH-KEY pem terminal 3des",
            "crypto key move rsa LAB-SSH-KEY non-exportable on usbtoken0:",
            // Shortened as a device takes them.
            "crypto key gen rsa modulus 2048",
            "cry key ge rsa mod 2048",
            "crypto key zer rsa LAB-SSH-KEY",
            "crypto key zeroi",
            "cry pki enr TP-LAB",
            "crypto pki auth TP-LAB",
        ] {
            assert!(outside_running(l), "{l}");
        }
        for l in [
            "crypto key pubkey-chain rsa",
            "crypto key storage usbtoken0:",
            "crypto pki trustpoint TP-LAB",
            "ip ssh rsa keypair-name LAB-SSH-KEY",
        ] {
            assert!(!outside_running(l), "{l}");
        }
        let before = parse(RUNNING);
        let after = apply(&before, &hardening());
        let reverse = reverse(&before, &after);
        assert!(reverse.iter().all(|l| !l.contains("crypto")), "{reverse:?}");
        assert!(
            reverse.contains(&"no ip ssh dh min size 2048".to_string()),
            "{reverse:?}"
        );
        // Lines typed after a key line are read at the top level, not as
        // lines of a block it opened.
        assert!(after
            .lines
            .iter()
            .any(|n| n.text == "ip ssh rsa keypair-name LAB-SSH-KEY"));
        assert!(!after.lines.iter().any(|n| n.text.starts_with("crypto key")));
    }

    // Whether the lines took effect is read from the running
    // configuration, where a key made never is: it is not asked for there,
    // and a setting IOS does not print is named as missing, not hidden
    // behind a later `ip ssh` line.
    #[test]
    fn took_effect_does_not_look_for_a_key_and_names_an_ip_ssh_line_it_does_not_find() {
        let after = parse("ip ssh time-out 60\nip ssh rsa keypair-name LAB-SSH-KEY\nip ssh version 2\nip ssh server algorithm mac hmac-sha1\nip ssh server algorithm encryption aes256-ctr aes192-ctr aes128-ctr\n");
        assert_eq!(
            took_effect(&after, &hardening()),
            Err(vec!["ip ssh dh min size 2048".to_string()])
        );
        let mut without = hardening();
        without.retain(|l| !l.contains(" dh "));
        assert_eq!(took_effect(&after, &without), Ok(()));
    }
}
