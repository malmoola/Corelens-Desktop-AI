//! The counter-change that takes a FortiOS change back.
//!
//! FortiOS keeps nothing Corelens can restore once a configuration
//! transaction is committed, and its revision restore reboots the unit.
//! What it does keep is the configuration itself, read block by block
//! before the push and after it ([`super::platform::baseline_reads`]). The
//! reverse is worked out from those two reads: in each `config` block and
//! each `edit` entry, every setting the change altered is set back to the
//! value it had (a secret in the device's own encrypted form, as read),
//! every setting it added is unset, every entry it created is deleted, and
//! every entry it deleted is made again whole and moved back to its place
//! in its table. Typed in a transaction of its own, it is an ordinary
//! change that needs its own approval.
//!
//! Before the push the same reverse is worked out against the
//! configuration the change's lines would leave ([`predict`]), so the
//! approval dialog can say how the change would be undone, or that it
//! could not be, before anything is sent.

/// A block of a FortiOS configuration: its own line, its settings (each
/// with its key), the blocks and entries in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Node {
    /// `config <path>` or `edit <name>`, the name written as `show` writes
    /// it; empty for the top.
    head: String,
    sets: Vec<(String, String)>,
    children: Vec<Node>,
}

impl Node {
    fn is_entry(&self) -> bool {
        self.head.starts_with("edit ")
    }

    fn name(&self) -> &str {
        self.head
            .strip_prefix("edit ")
            .or_else(|| self.head.strip_prefix("config "))
            .unwrap_or(&self.head)
    }

    fn child(&self, head: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.head == head)
    }

    fn child_mut(&mut self, head: &str) -> &mut Node {
        let at = match self.children.iter().position(|c| c.head == head) {
            Some(at) => at,
            None => {
                self.children.push(Node {
                    head: head.to_string(),
                    ..Node::default()
                });
                self.children.len() - 1
            }
        };
        &mut self.children[at]
    }
}

/// `edit port5` and `edit "port5"` are the same entry; a number stays a
/// number. A `config` path is kept as written.
fn canonical(line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.first().copied() {
        Some("edit") => {
            let name = words[1..].join(" ");
            let bare = name.trim_matches('"');
            if bare.parse::<u64>().is_ok() {
                format!("edit {bare}")
            } else {
                format!("edit \"{bare}\"")
            }
        }
        _ => words.join(" "),
    }
}

/// The key a `set` or `unset` line names.
fn key_of(line: &str) -> Option<&str> {
    line.split_whitespace().nth(1)
}

/// Whether a line leaves a quoted value open: a value written across lines
/// (a certificate, a key, a script), which is not read here.
fn open_quote(line: &str) -> bool {
    let mut open = false;
    let mut escaped = false;
    for c in line.chars() {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => open = !open,
            _ => escaped = false,
        }
    }
    open
}

/// A configuration as `show` prints it, read into its blocks.
fn parse(text: &str) -> Result<Node, String> {
    let mut stack = vec![Node::default()];
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let first = line.split_whitespace().next().unwrap_or_default();
        match first {
            "config" | "edit" => stack.push(Node {
                head: canonical(line),
                ..Node::default()
            }),
            "next" | "end" => {
                // `end` closes a `config`; `next` an `edit`.
                let want_entry = first == "next";
                if stack.len() < 2 || stack.last().is_some_and(|n| n.is_entry() != want_entry) {
                    return Err(format!("`{line}` closes no block it could close"));
                }
                let done = stack.pop().unwrap_or_default();
                if let Some(top) = stack.last_mut() {
                    // A block is read once at its level; where `show` prints
                    // one twice (a domain's blocks on a unit with several),
                    // which of the two a change means is not known here.
                    if top.children.iter().any(|c| c.head == done.head) {
                        return Err(format!("`{}` is read twice at one level", done.head));
                    }
                    top.children.push(done);
                }
            }
            "set" => {
                if open_quote(line) {
                    return Err(format!(
                        "`{}` holds a value written across several lines, which Corelens does not read back to type again",
                        line.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
                    ));
                }
                let key = key_of(line).ok_or_else(|| format!("`{line}` names no setting"))?;
                if stack.len() < 2 {
                    return Err(format!("`{line}` stands outside every block"));
                }
                if let Some(top) = stack.last_mut() {
                    top.sets.retain(|(k, _)| k != key);
                    top.sets.push((key.to_string(), line.to_string()));
                }
            }
            _ => {
                return Err(format!(
                    "a line beginning `{first}` is not one Corelens reads in a configuration"
                ))
            }
        }
    }
    if stack.len() != 1 {
        return Err("a block read is not closed".into());
    }
    Ok(stack.pop().unwrap_or_default())
}

/// What the lines of a change leave of `before`, where every line is one
/// whose effect is known: `config`, `edit`, `set`, `unset`, `delete`,
/// `next` and `end`.
fn apply(before: &Node, commands: &[String]) -> Result<Node, String> {
    let mut root = before.clone();
    let mut path: Vec<String> = Vec::new();
    fn at<'n>(root: &'n mut Node, path: &[String]) -> &'n mut Node {
        let mut n = root;
        for head in path {
            n = n.child_mut(head);
        }
        n
    }
    for line in commands.iter().map(|l| l.trim()) {
        let first = line.split_whitespace().next().unwrap_or_default();
        match first {
            "" => {}
            "config" | "edit" => {
                let head = canonical(line);
                at(&mut root, &path).child_mut(&head);
                path.push(head);
            }
            "next" => {
                if path.last().is_some_and(|h| h.starts_with("edit ")) {
                    path.pop();
                }
            }
            "end" => {
                if path.last().is_some_and(|h| h.starts_with("edit ")) {
                    path.pop();
                }
                path.pop();
            }
            "set" => {
                if open_quote(line) {
                    return Err(
                        "a value written across several lines is not worked out beforehand".into(),
                    );
                }
                let key = key_of(line).ok_or_else(|| format!("`{line}` names no setting"))?;
                let n = at(&mut root, &path);
                match n.sets.iter().position(|(k, _)| k == key) {
                    Some(i) => n.sets[i].1 = line.to_string(),
                    None => n.sets.push((key.to_string(), line.to_string())),
                }
            }
            "unset" => {
                let key = key_of(line).ok_or_else(|| format!("`{line}` names no setting"))?;
                at(&mut root, &path).sets.retain(|(k, _)| k != key);
            }
            "delete" => {
                let head = canonical(&format!("edit {}", line["delete".len()..].trim()));
                at(&mut root, &path).children.retain(|c| c.head != head);
            }
            "move" => {
                let w: Vec<&str> = line.split_whitespace().collect();
                let (Some(x), Some(side), Some(y)) = (w.get(1), w.get(2), w.get(3)) else {
                    return Err(format!("`{line}` is not a move Corelens reads"));
                };
                let (x, y) = (
                    canonical(&format!("edit {x}")),
                    canonical(&format!("edit {y}")),
                );
                let n = at(&mut root, &path);
                let xi = n.children.iter().position(|c| c.head == x);
                let (Some(xi), true) = (xi, n.children.iter().any(|c| c.head == y)) else {
                    return Err(format!("`{line}` names an entry that is not there"));
                };
                let entry = n.children.remove(xi);
                let yi = n
                    .children
                    .iter()
                    .position(|c| c.head == y)
                    .unwrap_or_default();
                let at_ = if *side == "after" { yi + 1 } else { yi };
                n.children.insert(at_, entry);
            }
            other => {
                return Err(format!(
                    "what `{other}` does to the configuration is not worked out beforehand"
                ))
            }
        }
    }
    Ok(root)
}

/// The lines that make the inside of a block read as `want` from what it
/// reads now, `now`; each line indented by `depth`.
///
/// What refers to an entry is taken back before the entry goes: the
/// block's own settings first, then the blocks and entries in it, and
/// only then the entries the change created, the last made first.
fn walk(want: &Node, now: &Node, depth: usize, out: &mut Vec<String>) {
    let pad = "    ".repeat(depth);
    for (key, line) in &want.sets {
        let same = now.sets.iter().any(|(k, l)| k == key && l == line);
        if !same {
            out.push(format!("{pad}{line}"));
        }
    }
    for (key, _) in &now.sets {
        if !want.sets.iter().any(|(k, _)| k == key) {
            out.push(format!("{pad}unset {key}"));
        }
    }
    // Blocks and entries in both, and blocks only one has.
    for c in &want.children {
        let empty = Node {
            head: c.head.clone(),
            ..Node::default()
        };
        let there = now.child(&c.head);
        if c.is_entry() && there.is_none() {
            // Made again whole.
            out.push(format!("{pad}{}", c.head));
            whole(c, depth + 1, out);
            out.push(format!("{pad}next"));
            continue;
        }
        let mut inner = Vec::new();
        walk(c, there.unwrap_or(&empty), depth + 1, &mut inner);
        if !inner.is_empty() {
            out.push(format!("{pad}{}", c.head));
            out.extend(inner);
            out.push(format!(
                "{pad}{}",
                if c.is_entry() { "next" } else { "end" }
            ));
        }
    }
    for c in now.children.iter().filter(|c| !c.is_entry()) {
        if want.child(&c.head).is_none() {
            let empty = Node {
                head: c.head.clone(),
                ..Node::default()
            };
            let mut inner = Vec::new();
            walk(&empty, c, depth + 1, &mut inner);
            if !inner.is_empty() {
                out.push(format!("{pad}{}", c.head));
                out.extend(inner);
                out.push(format!("{pad}end"));
            }
        }
    }
    // Entries the change created, the last made first.
    for c in now.children.iter().rev().filter(|c| c.is_entry()) {
        if want.child(&c.head).is_none() {
            out.push(format!("{pad}delete {}", c.name()));
        }
    }
    // The entries in the order `want` has them: each moved before the one
    // that follows it there, from the last, where it is not already.
    let want_order: Vec<&str> = want
        .children
        .iter()
        .filter(|c| c.is_entry())
        .map(|c| c.head.as_str())
        .collect();
    let mut order: Vec<&str> = now
        .children
        .iter()
        .filter(|c| c.is_entry() && want.child(&c.head).is_some())
        .map(|c| c.head.as_str())
        .collect();
    for head in &want_order {
        if !order.contains(head) {
            order.push(head);
        }
    }
    for i in (0..want_order.len().saturating_sub(1)).rev() {
        let (x, y) = (want_order[i], want_order[i + 1]);
        let xi = order.iter().position(|h| *h == x).unwrap_or_default();
        let yi = order.iter().position(|h| *h == y).unwrap_or_default();
        if xi + 1 != yi {
            order.remove(xi);
            let yi = order.iter().position(|h| *h == y).unwrap_or_default();
            order.insert(yi, x);
            let name = |h: &str| h.strip_prefix("edit ").unwrap_or(h).to_string();
            out.push(format!("{pad}move {} before {}", name(x), name(y)));
        }
    }
}

/// Every line of a block, to make it again.
fn whole(n: &Node, depth: usize, out: &mut Vec<String>) {
    let pad = "    ".repeat(depth);
    for (_, line) in &n.sets {
        out.push(format!("{pad}{line}"));
    }
    for c in &n.children {
        out.push(format!("{pad}{}", c.head));
        whole(c, depth + 1, out);
        out.push(format!(
            "{pad}{}",
            if c.is_entry() { "next" } else { "end" }
        ));
    }
}

/// The top-level blocks a change's lines open, as `show` heads them.
fn touched(commands: &[String]) -> Vec<String> {
    let mut depth = 0usize;
    let mut out = Vec::new();
    for line in commands.iter().map(|l| l.trim()) {
        match line.split_whitespace().next() {
            Some("config") => {
                if depth == 0 {
                    out.push(canonical(line));
                }
                depth += 1;
            }
            Some("end") => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    out
}

/// `text` with only the top-level blocks headed as in `heads`: what the
/// change touches. A block it does not touch is not read, so a value
/// written across lines there (a certificate) stands in the way of
/// nothing.
fn only(text: &str, heads: &[String]) -> String {
    let mut out = Vec::new();
    let (mut depth, mut keep, mut quoted) = (0usize, false, false);
    for raw in text.lines() {
        let line = raw.trim();
        if quoted {
            if keep {
                out.push(raw);
            }
            // The value closes on the line with the quote left open.
            if open_quote(line) {
                quoted = false;
            }
            continue;
        }
        match line.split_whitespace().next() {
            Some("config") | Some("edit") => {
                if depth == 0 {
                    keep = heads.contains(&canonical(line));
                }
                depth += 1;
            }
            Some("end") | Some("next") => {
                if keep {
                    out.push(raw);
                }
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    keep = false;
                }
                continue;
            }
            Some("set") => quoted = open_quote(line),
            _ => {}
        }
        if keep {
            out.push(raw);
        }
    }
    out.join("\n")
}

/// Refuses a change made inside `config vdom` or `config global`: on a
/// unit with several virtual domains `show` prints a `config vdom` block
/// for each, and which settings are whose is not worked out here.
fn single_domain(heads: &[String]) -> Result<(), String> {
    if heads
        .iter()
        .any(|h| h == "config vdom" || h == "config global")
    {
        return Err("the change is made inside `config vdom` or `config global`, on a unit with several virtual domains, whose blocks Corelens does not work out one domain at a time".into());
    }
    Ok(())
}

/// The reverse lines of the top-level blocks the change opened (`heads`),
/// in the reverse of the order it opened them: what was made last is taken
/// back first, so what uses an object is taken back before the object.
fn walk_top(want: &Node, now: &Node, heads: &[String]) -> Vec<String> {
    let mut order: Vec<&String> = Vec::new();
    for h in heads.iter().rev() {
        if !order.contains(&h) {
            order.push(h);
        }
    }
    let one = |n: &Node, head: &str| Node {
        children: n.child(head).cloned().into_iter().collect(),
        ..Node::default()
    };
    let mut out = Vec::new();
    for head in order {
        walk(&one(want, head), &one(now, head), 0, &mut out);
    }
    out
}

/// The lines that take the configuration read after a change (`after`)
/// back to the one read before it (`before`), both as `show` prints them,
/// in the top-level blocks the change's lines (`commands`) open: empty
/// where they read the same.
pub fn reverse(before: &str, after: &str, commands: &[String]) -> Result<Vec<String>, String> {
    let heads = touched(commands);
    if heads.is_empty() {
        return Err("the change's lines open no block".into());
    }
    single_domain(&heads)?;
    let b = parse(&only(before, &heads)).map_err(|e| {
        format!("the configuration read before the change could not be read block by block: {e}")
    })?;
    let a = parse(&only(after, &heads)).map_err(|e| {
        format!("the configuration read after the change could not be read block by block: {e}")
    })?;
    Ok(walk_top(&b, &a, &heads))
}

/// The reverse of a change worked out before it is pushed: from the
/// configuration read for the proposal and what the change's lines would
/// leave of it.
pub fn predict(before: &str, commands: &[String]) -> Result<Vec<String>, String> {
    let heads = touched(commands);
    if heads.is_empty() {
        return Err("the change's lines open no block".into());
    }
    single_domain(&heads)?;
    let b = parse(&only(before, &heads)).map_err(|e| {
        format!("the configuration read for the proposal could not be read block by block: {e}")
    })?;
    let a = apply(&b, commands)?;
    // `edit 0` makes an entry at the next free number, known only once it
    // is made: shown as what it is, not as an entry numbered 0.
    Ok(walk_top(&b, &a, &heads)
        .into_iter()
        .map(|l| match l.strip_suffix("delete 0") {
            Some(pad) if pad.trim().is_empty() => {
                format!("{pad}delete <the number of the entry `edit 0` creates>")
            }
            _ => l,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "config vpn ipsec phase1-interface
    edit \"vpn-to-branch\"
        set interface \"port1\"
        set keylife 28800
        set peertype any
        set remote-gw 198.51.100.7
        set psksecret ENC fixtureStoredPskForm0001==
    next
    edit \"TU2\"
        set interface \"port1\"
        set remote-gw 198.51.100.8
    next
    edit \"TU3\"
        set interface \"port1\"
    next
end
";

    fn lines(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    /// The reverse typed onto `after` by the same rules.
    fn typed_onto(after: &str, reverse: &[String]) -> Node {
        apply(&parse(after).unwrap(), reverse).unwrap()
    }

    #[test]
    fn a_phase1_change_is_set_back_secret_and_all() {
        let change = lines(&[
            "config vpn ipsec phase1-interface",
            "edit \"vpn-to-branch\"",
            "set keylife 3600",
            "set psksecret ENC fixtureOtherForm0002==",
            "set dpd on-idle",
            "next",
            "end",
        ]);
        let back = predict(BEFORE, &change).unwrap();
        assert_eq!(
            back,
            lines(&[
                "config vpn ipsec phase1-interface",
                "    edit \"vpn-to-branch\"",
                "        set keylife 28800",
                "        set psksecret ENC fixtureStoredPskForm0001==",
                "        unset dpd",
                "    next",
                "end",
            ])
        );
        let after = apply(&parse(BEFORE).unwrap(), &change).unwrap();
        let restored = apply(&after, &back).unwrap();
        assert_eq!(restored, parse(BEFORE).unwrap());
    }

    #[test]
    fn an_entry_deleted_is_made_again_in_its_place_and_one_created_is_deleted() {
        let change = lines(&[
            "config vpn ipsec phase1-interface",
            "delete \"TU2\"",
            "edit \"TU9\"",
            "set interface \"port1\"",
            "next",
            "end",
        ]);
        let back = predict(BEFORE, &change).unwrap();
        assert!(back.contains(&"    delete \"TU9\"".to_string()), "{back:?}");
        assert!(back.contains(&"    edit \"TU2\"".to_string()), "{back:?}");
        assert!(
            back.contains(&"    move \"TU2\" before \"TU3\"".to_string()),
            "{back:?}"
        );
        let after = apply(&parse(BEFORE).unwrap(), &change).unwrap();
        let mut a_text = Vec::new();
        whole(&after, 0, &mut a_text);
        let restored = typed_onto(&a_text.join("\n"), &back);
        assert_eq!(restored, parse(BEFORE).unwrap());
    }

    #[test]
    fn nothing_changed_needs_nothing_typed() {
        let touch = lines(&["config vpn ipsec phase1-interface", "end"]);
        assert_eq!(reverse(BEFORE, BEFORE, &touch), Ok(Vec::new()));
    }

    #[test]
    fn a_block_the_change_does_not_touch_is_not_read() {
        let cert = "config vpn certificate local\n    edit \"C\"\n        set private-key \"-----BEGIN\nAAAA\nend\n-----END\"\n    next\nend\n";
        let before = format!("{cert}{BEFORE}");
        let change = lines(&[
            "config vpn ipsec phase1-interface",
            "edit \"vpn-to-branch\"",
            "set keylife 3600",
            "next",
            "end",
        ]);
        let back = predict(&before, &change).unwrap();
        assert_eq!(back[2].trim(), "set keylife 28800", "{back:?}");
        let after = before.replace("set keylife 28800", "set keylife 3600");
        assert_eq!(reverse(&before, &after, &change), Ok(back));
    }

    /// A unit with several virtual domains: `show` prints one `config vdom`
    /// block per domain, and global settings under `config global`.
    const VDOMS: &str = "config vdom
    edit \"root\"
    next
    edit \"V2\"
    next
end
config global
    config system global
        set hostname \"FW-TEST\"
    end
end
config vdom
    edit \"root\"
        config firewall policy
            edit 5
                set name \"P5\"
                set action accept
            next
            edit 6
                set name \"P6\"
                set action accept
            next
        end
    next
end
config vdom
    edit \"V2\"
        config firewall policy
            edit 5
                set name \"OTHER\"
                set action accept
            next
        end
    next
end
";

    #[test]
    fn a_change_inside_a_virtual_domain_is_not_worked_out() {
        let change = lines(&[
            "config vdom",
            "edit root",
            "config firewall policy",
            "edit 5",
            "set action deny",
            "set comments x",
            "next",
            "end",
            "end",
        ]);
        let why = predict(VDOMS, &change).unwrap_err();
        assert!(why.contains("virtual domain"), "{why}");
        let after = VDOMS.replace(
            "set name \"P5\"\n                set action accept",
            "set name \"P5\"\n                set action deny\n                set comments x",
        );
        let why = reverse(VDOMS, &after, &change).unwrap_err();
        assert!(why.contains("virtual domain"), "{why}");
        let global = lines(&[
            "config global",
            "config system global",
            "set hostname \"X\"",
            "end",
            "end",
        ]);
        assert!(predict(VDOMS, &global)
            .unwrap_err()
            .contains("virtual domain"));
    }

    #[test]
    fn a_block_read_twice_at_one_level_is_not_read() {
        let twice = "config firewall address\n    edit \"A\"\n    next\nend\nconfig firewall address\n    edit \"B\"\n    next\nend\n";
        assert!(parse(twice).unwrap_err().contains("twice"));
        let touch = lines(&["config firewall address", "edit \"C\"", "next", "end"]);
        assert!(predict(twice, &touch).is_err());
    }

    const OBJECTS: &str = "config firewall address
    edit \"A\"
        set subnet 192.0.2.1 255.255.255.255
    next
end
config firewall addrgrp
    edit \"G\"
        set member \"A\"
    next
end
config firewall policy
    edit 1
        set name \"P1\"
        set dstaddr \"A\"
    next
end
";

    #[test]
    fn what_uses_an_entry_is_taken_back_before_the_entry_is_deleted() {
        // B is made, then a group and a policy use it; the group G is
        // made to hold the new group N.
        let change = lines(&[
            "config firewall address",
            "edit \"B\"",
            "set subnet 192.0.2.2 255.255.255.255",
            "next",
            "end",
            "config firewall addrgrp",
            "edit \"N\"",
            "set member \"B\"",
            "next",
            "edit \"G\"",
            "set member \"A\" \"N\"",
            "next",
            "end",
            "config firewall policy",
            "edit 1",
            "set dstaddr \"A\" \"B\"",
            "next",
            "end",
        ]);
        let back = predict(OBJECTS, &change).unwrap();
        let at = |l: &str| {
            back.iter()
                .position(|x| x.trim() == l)
                .unwrap_or_else(|| panic!("{l} not in {back:?}"))
        };
        // The blocks in the reverse of the change's order.
        assert!(
            at("config firewall policy") < at("config firewall addrgrp"),
            "{back:?}"
        );
        assert!(
            at("config firewall addrgrp") < at("config firewall address"),
            "{back:?}"
        );
        // In a block, what refers to an entry is set back before it goes.
        assert!(at("set member \"A\"") < at("delete \"N\""), "{back:?}");
        let after = apply(&parse(OBJECTS).unwrap(), &change).unwrap();
        assert_eq!(apply(&after, &back).unwrap(), parse(OBJECTS).unwrap());
    }

    #[test]
    fn an_entry_made_at_the_next_free_number_is_not_shown_as_number_zero() {
        let change = lines(&[
            "config firewall policy",
            "edit 0",
            "set name \"NEW\"",
            "next",
            "end",
        ]);
        let back = predict(OBJECTS, &change).unwrap();
        assert!(!back.iter().any(|l| l.trim() == "delete 0"), "{back:?}");
        assert!(
            back.iter()
                .any(|l| l.contains("delete") && l.contains("the entry")),
            "{back:?}"
        );
    }

    #[test]
    fn what_cannot_be_worked_out_says_why() {
        let append = lines(&[
            "config firewall addrgrp",
            "edit \"G\"",
            "append member \"A\"",
            "next",
            "end",
        ]);
        assert!(predict(BEFORE, &append).unwrap_err().contains("append"));
        let cert = "config vpn certificate local\n    edit \"C\"\n        set private-key \"-----BEGIN\nAAAA\n-----END\"\n    next\nend\n";
        let touch = lines(&["config vpn certificate local", "end"]);
        assert!(reverse(cert, BEFORE, &touch)
            .unwrap_err()
            .contains("several lines"));
    }
}
