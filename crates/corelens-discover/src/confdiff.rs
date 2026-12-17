//! A configuration diff in hunks, each under the section it changes.
//!
//! A list of bare added and removed lines does not say where they are: a
//! ` shutdown` taken out could be any interface's. Here every changed line
//! is given with its line numbers on both sides and a few unchanged lines
//! around it, and every hunk is headed by the path of sections it sits in:
//! `interface GigabitEthernet1/0/3`, `router bgp 65000 > address-family
//! ipv4`, `config firewall policy > edit 12`. Stretches with no change are
//! left out and counted.
//!
//! The sections are found from the shape of the text, not from the vendor:
//! indentation (IOS, NX-OS, EOS, ASA, Huawei, Comware), curly braces
//! (Junos), `config`/`edit`/`next`/`end` (FortiOS), XML elements (PAN-OS),
//! and one-line `set` statements (Junos and PAN-OS set form), where the
//! section is what a statement shares with the statements beside it.
//!
//! Nothing is read here but the two texts, and nothing is unmasked: a
//! capture's secrets were masked when it was filed and stay as they are.

use crate::capture::{diff_judged, rewritten_on_read, DiffLine};

/// Unchanged lines shown on each side of a change.
pub const CONTEXT: usize = 3;

/// How a configuration nests its sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// A section's lines are indented under it.
    Indented,
    /// `name {` opens a section and `}` closes it.
    Braces,
    /// One `set` statement per line, its section in its first words.
    SetForm,
    /// `config` and `edit` open, `next` and `end` close.
    FortiOs,
    /// XML elements, one tag per line or so.
    Xml,
}

fn is_comment(t: &str) -> bool {
    t.starts_with('!') || t.starts_with('#')
}

/// The shape of a configuration, judged from its lines.
pub fn shape_of<'a>(lines: impl IntoIterator<Item = &'a str>) -> Shape {
    let (mut counted, mut set, mut xml) = (0usize, 0usize, 0usize);
    let (mut open, mut close) = (0usize, 0usize);
    let (mut config, mut edit, mut end) = (0usize, 0usize, 0usize);
    for line in lines {
        let t = line.trim();
        if t.is_empty() || is_comment(t) {
            continue;
        }
        counted += 1;
        // A set statement starts its line; FortiOS indents its own.
        if set_verb(line).is_some() && !line.starts_with(char::is_whitespace) {
            set += 1;
        }
        if t.starts_with('<') {
            xml += 1;
        }
        if t.ends_with('{') {
            open += 1;
        }
        if t == "}" {
            close += 1;
        }
        if line.starts_with("config ") {
            config += 1;
        }
        if t.starts_with("edit ") {
            edit += 1;
        }
        if t == "end" || t == "next" {
            end += 1;
        }
    }
    if counted == 0 {
        Shape::Indented
    } else if xml * 2 > counted {
        Shape::Xml
    } else if config > 0 && end > 0 && (edit > 0 || config > 1) {
        Shape::FortiOs
    } else if set * 2 > counted {
        Shape::SetForm
    } else if open > 0 && close > 0 {
        Shape::Braces
    } else {
        Shape::Indented
    }
}

/// The words of a set-form statement after its verb, if it is one.
fn set_verb(t: &str) -> Option<Vec<&str>> {
    let mut words = t.split_whitespace();
    match words.next()? {
        "set" | "delete" | "deactivate" | "activate" | "unset" => Some(words.collect()),
        _ => None,
    }
}

/// The sections every line sits in, outermost first. A line that opens a
/// section is not in it: `interface Gi1/0/3` sits at the top.
pub fn section_paths(lines: &[&str], shape: Shape) -> Vec<Vec<String>> {
    match shape {
        Shape::Indented => indented(lines),
        Shape::Braces => braces(lines),
        Shape::SetForm => set_form(lines),
        Shape::FortiOs => fortios(lines),
        Shape::Xml => xml(lines),
    }
}

fn names(stack: &[(usize, String)]) -> Vec<String> {
    stack.iter().map(|(_, s)| s.clone()).collect()
}

fn indented(lines: &[&str]) -> Vec<Vec<String>> {
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            out.push(names(&stack));
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        while stack.last().is_some_and(|(i, _)| *i >= indent) {
            stack.pop();
        }
        out.push(names(&stack));
        // A `!` or `#` separates sections and opens none.
        if !is_comment(t) {
            stack.push((indent, t.to_string()));
        }
    }
    out
}

fn braces(lines: &[&str]) -> Vec<Vec<String>> {
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let t = line.trim();
        out.push(names(&stack));
        if t.starts_with('}') {
            stack.pop();
        } else if let Some(head) = t.strip_suffix('{') {
            stack.push((0, head.trim().to_string()));
        }
    }
    out
}

fn fortios(lines: &[&str]) -> Vec<Vec<String>> {
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut out = Vec::with_capacity(lines.len());
    let in_edit = |s: &Vec<(usize, String)>| s.last().is_some_and(|(_, n)| n.starts_with("edit "));
    for line in lines {
        let t = line.trim();
        out.push(names(&stack));
        if t.starts_with("config ") || t.starts_with("edit ") {
            stack.push((0, t.to_string()));
        } else if t == "next" {
            if in_edit(&stack) {
                stack.pop();
            }
        } else if t == "end" {
            if in_edit(&stack) {
                stack.pop();
            }
            stack.pop();
        }
    }
    out
}

/// How an element is named in a path: an `entry` by its name, another
/// element by its tag and, if it has one, its name.
fn element_label(tag: &str) -> String {
    let body = tag.trim_start_matches('<').trim_end_matches('>');
    let name = body.split_whitespace().next().unwrap_or("").to_string();
    let attr = body.find(" name=\"").map(|i| {
        let rest = &body[i + 7..];
        rest[..rest.find('"').unwrap_or(rest.len())].to_string()
    });
    match attr {
        Some(a) if name == "entry" => a,
        Some(a) => format!("{name} {a}"),
        None => name,
    }
}

fn xml(lines: &[&str]) -> Vec<Vec<String>> {
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        out.push(names(&stack));
        let mut rest = *line;
        while let Some(start) = rest.find('<') {
            let after = &rest[start..];
            let Some(len) = after.find('>') else { break };
            let tag = &after[..=len];
            rest = &after[len + 1..];
            if tag.starts_with("</") {
                stack.pop();
            } else if tag.starts_with("<?") || tag.starts_with("<!") || tag.ends_with("/>") {
                continue;
            } else {
                stack.push((0, element_label(tag)));
            }
        }
    }
    out
}

/// A set statement's section: the most leading words it shares with the
/// statement before or after it, never the whole of it and at least its
/// first word. `set interfaces ge-0/0/1 description x` beside
/// `set interfaces ge-0/0/1 unit 0 ...` is in `interfaces ge-0/0/1`.
fn set_form(lines: &[&str]) -> Vec<Vec<String>> {
    let words: Vec<Option<Vec<&str>>> = lines.iter().map(|l| set_verb(l.trim())).collect();
    let shared = |a: &[&str], b: &Option<Vec<&str>>| {
        b.as_ref()
            .map_or(0, |b| a.iter().zip(b).take_while(|(x, y)| x == y).count())
    };
    (0..lines.len())
        .map(|i| {
            let Some(w) = &words[i] else {
                return Vec::new();
            };
            let before = if i > 0 { shared(w, &words[i - 1]) } else { 0 };
            let after = words.get(i + 1).map_or(0, |n| shared(w, n));
            let k = before.max(after).max(1).min(w.len().saturating_sub(1));
            if k == 0 {
                Vec::new()
            } else {
                vec![w[..k].join(" ")]
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LineKind {
    Same,
    Added,
    Removed,
}

/// One line of a hunk, with its number in the file before and after; a
/// line on one side only has no number on the other.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HunkLine {
    pub kind: LineKind,
    pub value: String,
    pub old: Option<usize>,
    pub new: Option<usize>,
}

/// A run of changes with the unchanged lines around them, under the
/// sections its first change sits in.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    /// The enclosing sections, outermost first; empty at the top level.
    pub path: Vec<String>,
    /// First line number before and after, and how many lines of each side
    /// the hunk holds. A start is the line before when that side has none.
    pub old_start: usize,
    pub old_lines: usize,
    pub new_start: usize,
    pub new_lines: usize,
    /// Unchanged lines left out between the previous hunk, or the start of
    /// the file, and this one.
    pub skipped_before: usize,
    pub lines: Vec<HunkLine>,
}

/// A diff line with its numbers, as the file had them.
struct Numbered<'a> {
    kind: LineKind,
    value: &'a str,
    old: Option<usize>,
    new: Option<usize>,
}

/// The hunks of a diff. `old_numbers` and `new_numbers` give each side's
/// line its number in the file (1-based); `None` numbers them in order.
fn hunks_numbered(
    diff: &[DiffLine],
    old_numbers: Option<&[usize]>,
    new_numbers: Option<&[usize]>,
    context: usize,
) -> Vec<Hunk> {
    let (mut o, mut n) = (0usize, 0usize);
    let mut rows: Vec<Numbered> = Vec::with_capacity(diff.len());
    let (mut old_text, mut new_text): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    // Each row's index into its side's text, for its path.
    let mut side: Vec<(bool, usize)> = Vec::with_capacity(diff.len());
    let num =
        |map: Option<&[usize]>, i: usize| map.and_then(|m| m.get(i).copied()).unwrap_or(i + 1);
    for l in diff {
        match l {
            DiffLine::Same(v) => {
                rows.push(Numbered {
                    kind: LineKind::Same,
                    value: v,
                    old: Some(num(old_numbers, o)),
                    new: Some(num(new_numbers, n)),
                });
                side.push((true, new_text.len()));
                old_text.push(v);
                new_text.push(v);
                o += 1;
                n += 1;
            }
            DiffLine::Added(v) => {
                rows.push(Numbered {
                    kind: LineKind::Added,
                    value: v,
                    old: None,
                    new: Some(num(new_numbers, n)),
                });
                side.push((true, new_text.len()));
                new_text.push(v);
                n += 1;
            }
            DiffLine::Removed(v) => {
                rows.push(Numbered {
                    kind: LineKind::Removed,
                    value: v,
                    old: Some(num(old_numbers, o)),
                    new: None,
                });
                side.push((false, old_text.len()));
                old_text.push(v);
                o += 1;
            }
        }
    }
    let changes: Vec<usize> = (0..rows.len())
        .filter(|&i| rows[i].kind != LineKind::Same)
        .collect();
    if changes.is_empty() {
        return Vec::new();
    }
    let shape = shape_of(old_text.iter().chain(new_text.iter()).copied());
    let (old_paths, new_paths) = (
        section_paths(&old_text, shape),
        section_paths(&new_text, shape),
    );
    let path_of = |i: usize| {
        let (is_new, at) = side[i];
        if is_new {
            &new_paths[at]
        } else {
            &old_paths[at]
        }
    };

    // Changes grouped: one change running straight on from the last is one
    // hunk; with a few unchanged lines between, they are one when they are
    // in the same section.
    struct Group<'p> {
        first: usize,
        last: usize,
        path: &'p Vec<String>,
        last_path: &'p Vec<String>,
    }
    let mut groups: Vec<Group> = Vec::new();
    for &c in &changes {
        let p = path_of(c);
        if let Some(g) = groups.last_mut() {
            let gap = c - g.last - 1;
            if gap == 0 || (gap <= 2 * context && (p == g.path || p == g.last_path)) {
                g.last = c;
                g.last_path = p;
                continue;
            }
        }
        groups.push(Group {
            first: c,
            last: c,
            path: p,
            last_path: p,
        });
    }

    let starts: Vec<usize> = groups
        .iter()
        .enumerate()
        .map(|(k, g)| {
            let s = g.first.saturating_sub(context);
            if k > 0 {
                s.max(groups[k - 1].last + 1)
            } else {
                s
            }
        })
        .collect();
    let mut out = Vec::with_capacity(groups.len());
    let mut shown_to = 0usize;
    for (k, g) in groups.iter().enumerate() {
        let start = starts[k];
        let mut end = (g.last + context).min(rows.len() - 1);
        if let Some(next) = starts.get(k + 1) {
            end = end.min(next - 1);
        }
        let slice = &rows[start..=end];
        let first_number = |pick: fn(&Numbered) -> Option<usize>| {
            slice.iter().find_map(pick).unwrap_or_else(|| {
                // That side has no line here: the line before it.
                rows[..start].iter().rev().find_map(pick).unwrap_or(0)
            })
        };
        out.push(Hunk {
            path: g.path.clone(),
            old_start: first_number(|r| r.old),
            old_lines: slice.iter().filter(|r| r.old.is_some()).count(),
            new_start: first_number(|r| r.new),
            new_lines: slice.iter().filter(|r| r.new.is_some()).count(),
            skipped_before: start - shown_to,
            lines: slice
                .iter()
                .map(|r| HunkLine {
                    kind: r.kind,
                    value: r.value.to_string(),
                    old: r.old,
                    new: r.new,
                })
                .collect(),
        });
        shown_to = end + 1;
    }
    out
}

/// The hunks of a diff, its lines numbered in order on each side.
pub fn hunks(diff: &[DiffLine], context: usize) -> Vec<Hunk> {
    hunks_numbered(diff, None, None, context)
}

/// Hunks cut down to at most `max_changes` changed lines; `true` when
/// something was cut.
pub fn cap_hunks(hunks: Vec<Hunk>, max_changes: usize) -> (Vec<Hunk>, bool) {
    let mut out = Vec::new();
    let mut left = max_changes;
    for mut h in hunks {
        let changes = h.lines.iter().filter(|l| l.kind != LineKind::Same).count();
        if changes <= left {
            left -= changes;
            out.push(h);
            continue;
        }
        if left > 0 {
            let mut seen = 0;
            let cut = h
                .lines
                .iter()
                .position(|l| {
                    if l.kind != LineKind::Same {
                        seen += 1;
                    }
                    seen > left
                })
                .unwrap_or(h.lines.len());
            h.lines.truncate(cut);
            h.old_lines = h.lines.iter().filter(|l| l.old.is_some()).count();
            h.new_lines = h.lines.iter().filter(|l| l.new.is_some()).count();
            out.push(h);
        }
        return (out, true);
    }
    (out, false)
}

/// Two captures compared, in hunks.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDiff {
    pub added: usize,
    pub removed: usize,
    /// Part of it could not be lined up and is given as taken out and put
    /// in whole.
    pub approximate: bool,
    pub hunks: Vec<Hunk>,
}

/// Two texts compared without the lines a device writes anew at every read,
/// each line numbered as it is in its file.
pub fn config_diff(before: &str, after: &str, context: usize) -> ConfigDiff {
    let kept = |text: &str| -> (String, Vec<usize>) {
        let mut out = String::with_capacity(text.len());
        let mut numbers = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if !rewritten_on_read(line) {
                out.push_str(line);
                out.push('\n');
                numbers.push(i + 1);
            }
        }
        (out, numbers)
    };
    let ((b, bn), (a, an)) = (kept(before), kept(after));
    let (all, exact) = diff_judged(&b, &a);
    let added = all
        .iter()
        .filter(|l| matches!(l, DiffLine::Added(_)))
        .count();
    let removed = all
        .iter()
        .filter(|l| matches!(l, DiffLine::Removed(_)))
        .count();
    ConfigDiff {
        added,
        removed,
        approximate: !exact,
        hunks: hunks_numbered(&all, Some(&bn), Some(&an), context),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(text: &str) -> Vec<String> {
        let lines: Vec<&str> = text.lines().collect();
        let shape = shape_of(lines.iter().copied());
        section_paths(&lines, shape)
            .into_iter()
            .map(|p| p.join(" > "))
            .collect()
    }

    /// The path of the one line that is exactly `line`.
    fn path_at(text: &str, line: &str) -> String {
        let i = text
            .lines()
            .position(|l| l == line)
            .unwrap_or_else(|| panic!("no line {line:?}"));
        paths(text)[i].clone()
    }

    // Every configuration here is invented for the test.

    const IOS: &str = "\
hostname EXAMPLE-SW
!
interface GigabitEthernet1/0/3
 description to printer
 switchport access vlan 20
 shutdown
!
router bgp 65000
 bgp log-neighbor-changes
 neighbor 192.0.2.1 remote-as 65001
 !
 address-family ipv4
  network 198.51.100.0 mask 255.255.255.0
  neighbor 192.0.2.1 activate
 exit-address-family
!
end";

    #[test]
    fn ios_lines_sit_under_their_interface_and_address_family() {
        assert_eq!(shape_of(IOS.lines()), Shape::Indented);
        assert_eq!(path_at(IOS, " shutdown"), "interface GigabitEthernet1/0/3");
        assert_eq!(path_at(IOS, "interface GigabitEthernet1/0/3"), "");
        assert_eq!(
            path_at(IOS, " neighbor 192.0.2.1 remote-as 65001"),
            "router bgp 65000"
        );
        assert_eq!(
            path_at(IOS, "  neighbor 192.0.2.1 activate"),
            "router bgp 65000 > address-family ipv4"
        );
        assert_eq!(path_at(IOS, "end"), "");
    }

    const JUNOS: &str = "\
system {
    host-name example-rtr;
}
interfaces {
    ge-0/0/1 {
        description \"to core\";
        unit 0 {
            family inet {
                address 192.0.2.10/31;
            }
        }
    }
}
protocols {
    ospf {
        area 0.0.0.0 {
            interface ge-0/0/1.0;
        }
    }
}";

    #[test]
    fn junos_braces_nest_their_sections() {
        assert_eq!(shape_of(JUNOS.lines()), Shape::Braces);
        assert_eq!(
            path_at(JUNOS, "                address 192.0.2.10/31;"),
            "interfaces > ge-0/0/1 > unit 0 > family inet"
        );
        assert_eq!(
            path_at(JUNOS, "        description \"to core\";"),
            "interfaces > ge-0/0/1"
        );
        assert_eq!(
            path_at(JUNOS, "            interface ge-0/0/1.0;"),
            "protocols > ospf > area 0.0.0.0"
        );
        assert_eq!(path_at(JUNOS, "    host-name example-rtr;"), "system");
    }

    const JUNOS_SET: &str = "\
set system host-name example-rtr
set interfaces ge-0/0/0 description uplink
set interfaces ge-0/0/1 description \"to core\"
set interfaces ge-0/0/1 unit 0 family inet address 192.0.2.10/31
set security policies from-zone trust to-zone untrust policy p1 match source-address any
set security policies from-zone trust to-zone untrust policy p1 then permit";

    #[test]
    fn junos_set_statements_sit_in_what_they_share_with_their_neighbours() {
        assert_eq!(shape_of(JUNOS_SET.lines()), Shape::SetForm);
        assert_eq!(
            path_at(JUNOS_SET, "set interfaces ge-0/0/1 description \"to core\""),
            "interfaces ge-0/0/1"
        );
        assert_eq!(
            path_at(
                JUNOS_SET,
                "set security policies from-zone trust to-zone untrust policy p1 then permit"
            ),
            "security policies from-zone trust to-zone untrust policy p1"
        );
        assert_eq!(
            path_at(JUNOS_SET, "set system host-name example-rtr"),
            "system"
        );
    }

    const PANOS_SET: &str = "\
set deviceconfig system hostname example-fw
set address web-1 ip-netmask 192.0.2.20/32
set rulebase security rules allow-web from trust
set rulebase security rules allow-web to untrust
set rulebase security rules allow-web action allow
set rulebase security rules deny-all action deny";

    #[test]
    fn panos_set_statements_sit_under_their_rule() {
        assert_eq!(shape_of(PANOS_SET.lines()), Shape::SetForm);
        assert_eq!(
            path_at(
                PANOS_SET,
                "set rulebase security rules allow-web action allow"
            ),
            "rulebase security rules allow-web"
        );
        assert_eq!(
            path_at(
                PANOS_SET,
                "set rulebase security rules deny-all action deny"
            ),
            "rulebase security rules"
        );
        assert_eq!(
            path_at(PANOS_SET, "set address web-1 ip-netmask 192.0.2.20/32"),
            "address"
        );
    }

    const PANOS_XML: &str = "\
<config version=\"10.1.0\">
  <devices>
    <entry name=\"localhost.localdomain\">
      <vsys>
        <entry name=\"vsys1\">
          <rulebase>
            <security>
              <rules>
                <entry name=\"allow-web\">
                  <action>allow</action>
                  <from>
                    <member>trust</member>
                  </from>
                </entry>
              </rules>
            </security>
          </rulebase>
        </entry>
      </vsys>
    </entry>
  </devices>
</config>";

    #[test]
    fn panos_xml_elements_nest_by_entry_name() {
        assert_eq!(shape_of(PANOS_XML.lines()), Shape::Xml);
        assert_eq!(
            path_at(PANOS_XML, "                  <action>allow</action>"),
            "config > devices > localhost.localdomain > vsys > vsys1 > rulebase > security > rules > allow-web"
        );
        assert_eq!(
            path_at(PANOS_XML, "                    <member>trust</member>"),
            "config > devices > localhost.localdomain > vsys > vsys1 > rulebase > security > rules > allow-web > from"
        );
    }

    const FORTIOS: &str = "\
config system global
    set hostname \"EXAMPLE-FW\"
end
config firewall policy
    edit 11
        set name \"lan-out\"
        set action accept
    next
    edit 12
        set name \"guest-out\"
        set srcintf \"guest\"
        set action accept
    next
end
config router static
    edit 1
        set gateway 192.0.2.1
    next
end";

    #[test]
    fn fortios_config_and_edit_nest_until_next_and_end() {
        assert_eq!(shape_of(FORTIOS.lines()), Shape::FortiOs);
        assert_eq!(
            path_at(FORTIOS, "        set srcintf \"guest\""),
            "config firewall policy > edit 12"
        );
        assert_eq!(path_at(FORTIOS, "    edit 12"), "config firewall policy");
        assert_eq!(
            path_at(FORTIOS, "    set hostname \"EXAMPLE-FW\""),
            "config system global"
        );
        assert_eq!(
            path_at(FORTIOS, "        set gateway 192.0.2.1"),
            "config router static > edit 1"
        );
    }

    const COMWARE: &str = "\
 sysname EXAMPLE-SW
#
vlan 20
 name printers
#
interface GigabitEthernet1/0/3
 port link-type access
 port access vlan 20
#
ospf 1 router-id 192.0.2.5
 area 0.0.0.0
  network 192.0.2.0 0.0.0.255
#
return";

    #[test]
    fn comware_hash_lines_end_a_section_and_indentation_nests() {
        assert_eq!(shape_of(COMWARE.lines()), Shape::Indented);
        assert_eq!(
            path_at(COMWARE, " port access vlan 20"),
            "interface GigabitEthernet1/0/3"
        );
        assert_eq!(path_at(COMWARE, " name printers"), "vlan 20");
        assert_eq!(
            path_at(COMWARE, "  network 192.0.2.0 0.0.0.255"),
            "ospf 1 router-id 192.0.2.5 > area 0.0.0.0"
        );
        assert_eq!(path_at(COMWARE, "return"), "");
    }

    fn rendered(h: &Hunk) -> Vec<String> {
        h.lines
            .iter()
            .map(|l| {
                let n = |x: Option<usize>| x.map_or("-".to_string(), |v| v.to_string());
                let mark = match l.kind {
                    LineKind::Same => ' ',
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                };
                format!("{} {} {mark}{}", n(l.old), n(l.new), l.value)
            })
            .collect()
    }

    #[test]
    fn two_ios_configurations_give_hunks_under_their_sections_with_line_numbers() {
        let before = "\
hostname EXAMPLE-SW
!
interface GigabitEthernet1/0/1
 description to desk
 switchport access vlan 10
!
interface GigabitEthernet1/0/2
 description spare
 shutdown
!
interface GigabitEthernet1/0/3
 description to printer
 switchport access vlan 20
 shutdown
!
interface GigabitEthernet1/0/4
 description spare
 shutdown
!
interface GigabitEthernet1/0/5
 description spare
 shutdown
!
router bgp 65000
 bgp log-neighbor-changes
 neighbor 192.0.2.1 remote-as 65001
 !
 address-family ipv4
  network 198.51.100.0 mask 255.255.255.0
  neighbor 192.0.2.1 activate
 exit-address-family
!
end
";
        let after = before
            .replace(
                " switchport access vlan 20\n shutdown\n",
                " switchport access vlan 20\n",
            )
            .replace(
                "  neighbor 192.0.2.1 activate\n",
                "  network 203.0.113.0 mask 255.255.255.0\n  neighbor 192.0.2.1 activate\n",
            );
        let d = config_diff(before, &after, CONTEXT);
        assert_eq!((d.added, d.removed), (1, 1));
        assert_eq!(d.hunks.len(), 2, "{:#?}", d.hunks);

        let h = &d.hunks[0];
        assert_eq!(h.path, vec!["interface GigabitEthernet1/0/3"]);
        assert_eq!(
            rendered(h),
            vec![
                "11 11  interface GigabitEthernet1/0/3",
                "12 12   description to printer",
                "13 13   switchport access vlan 20",
                "14 - - shutdown",
                "15 14  !",
                "16 15  interface GigabitEthernet1/0/4",
                "17 16   description spare",
            ]
        );
        assert_eq!(
            (h.old_start, h.old_lines, h.new_start, h.new_lines),
            (11, 7, 11, 6)
        );
        assert_eq!(h.skipped_before, 10);

        let h = &d.hunks[1];
        assert_eq!(h.path, vec!["router bgp 65000", "address-family ipv4"]);
        assert_eq!(
            rendered(h),
            vec![
                "27 26   !",
                "28 27   address-family ipv4",
                "29 28    network 198.51.100.0 mask 255.255.255.0",
                "- 29 +  network 203.0.113.0 mask 255.255.255.0",
                "30 30    neighbor 192.0.2.1 activate",
                "31 31   exit-address-family",
                "32 32  !",
            ]
        );
        assert_eq!((h.old_start, h.new_start), (27, 26));
        // Between the two: lines 18 to 26 of the old file, unchanged.
        assert_eq!(h.skipped_before, 9);
    }

    #[test]
    fn two_fortios_configurations_give_a_hunk_under_the_policy_edited() {
        let after = FORTIOS.replace(
            "        set srcintf \"guest\"\n",
            "        set srcintf \"guest\"\n        set dstintf \"wan1\"\n",
        );
        let d = config_diff(FORTIOS, &after, CONTEXT);
        assert_eq!(d.hunks.len(), 1);
        let h = &d.hunks[0];
        assert_eq!(h.path.join(" > "), "config firewall policy > edit 12");
        let added: Vec<_> = h
            .lines
            .iter()
            .filter(|l| l.kind == LineKind::Added)
            .collect();
        assert_eq!(added.len(), 1);
        assert_eq!((added[0].old, added[0].new), (None, Some(12)));
        assert_eq!(h.lines[0].value, "    edit 12");
        assert_eq!(h.lines[0].old, Some(9));
    }

    #[test]
    fn changes_in_neighbouring_sections_are_headed_each_by_its_own() {
        let before = "\
interface Gi1/0/1
 description a
interface Gi1/0/2
 description b
";
        let after = "\
interface Gi1/0/1
 description a2
interface Gi1/0/2
 description b2
";
        let d = config_diff(before, after, CONTEXT);
        let heads: Vec<String> = d.hunks.iter().map(|h| h.path.join(" > ")).collect();
        assert_eq!(heads, vec!["interface Gi1/0/1", "interface Gi1/0/2"]);
        // No line is shown twice.
        let shown: usize = d.hunks.iter().map(|h| h.lines.len()).sum();
        assert_eq!(shown, 6);
    }

    #[test]
    fn line_numbers_are_the_files_even_where_a_line_rewritten_on_read_is_left_out() {
        let before = "!Time: Mon Aug 28 09:00:01 2026\nhostname A\ninterface Gi1\n shutdown\n";
        let after = "!Time: Mon Aug 28 11:00:01 2026\nhostname A\ninterface Gi1\n no shutdown\n";
        let d = config_diff(before, after, CONTEXT);
        assert_eq!(d.hunks.len(), 1);
        let removed = d.hunks[0]
            .lines
            .iter()
            .find(|l| l.kind == LineKind::Removed)
            .unwrap();
        assert_eq!(removed.old, Some(4));
        assert_eq!(d.hunks[0].old_start, 2);
    }

    #[test]
    fn identical_configurations_have_no_hunks() {
        let d = config_diff(IOS, IOS, CONTEXT);
        assert!(d.hunks.is_empty());
        assert_eq!((d.added, d.removed), (0, 0));
    }

    #[test]
    fn hunks_are_capped_by_their_changed_lines() {
        let before: String = (0..50).map(|i| format!("vlan {i}\n")).collect();
        let after: String = (0..50).map(|i| format!("vlan {}\n", i + 100)).collect();
        let d = config_diff(&before, &after, CONTEXT);
        let (capped, cut) = cap_hunks(d.hunks, 30);
        assert!(cut);
        let changes: usize = capped
            .iter()
            .flat_map(|h| &h.lines)
            .filter(|l| l.kind != LineKind::Same)
            .count();
        assert_eq!(changes, 30);
    }

    #[test]
    fn hunks_serialise_the_way_the_interface_reads_them() {
        let d = config_diff("a\nb\n", "a\nc\n", CONTEXT);
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["hunks"][0]["oldStart"], 1);
        assert_eq!(v["hunks"][0]["skippedBefore"], 0);
        assert_eq!(v["hunks"][0]["lines"][1]["kind"], "removed");
        assert_eq!(v["hunks"][0]["lines"][1]["new"], serde_json::Value::Null);
        assert_eq!(v["hunks"][0]["lines"][2]["value"], "c");
    }
}
