//! What a chat answer rests on, checked when the turn ends.
//!
//! A fact of a collection run is named by its evidence handle (`ev:…`, see
//! `crate::cite`), and the model is told to cite each fact a tool gave it a
//! handle for by that handle. Only Corelens issues a handle: `get_evidence`
//! when the handle it was given still names a fact, never text a device
//! printed. Once the turn is over, its answer is split into sentences and
//! three things are marked:
//!
//! - **invented**: a handle in the answer that no tool returned in the
//!   conversation the model was sent;
//! - **uncited**: a sentence that names a device, an interface, an address
//!   or a number and cites no handle at all;
//! - **mismatched**: a cited sentence naming a device, an interface, an
//!   address or a number that the rows it cites do not hold, or citing
//!   nothing that still resolves.
//!
//! What the model writes before calling a tool ("I'll look at SW1") is
//! narration, not the answer: it is checked for handles and against what
//! it cites, but not marked for citing nothing.
//!
//! None of this proves a sentence true. It says which statements stand on
//! something a tool returned and which do not. The answer streams to the
//! panel before the check runs, so the marks arrive when the turn ends.
//! Answers an assistant gives over the MCP bridge are not checked here.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cite::{self, Resolved};
use crate::commands::AppState;
use crate::mcp::redact;

/// A cited sentence whose names and numbers the cited rows do not hold.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Mismatch {
    pub sentence: String,
    pub handles: Vec<String>,
    /// The words of the sentence that no cited row holds, as written.
    pub missing: Vec<String>,
}

/// The three marks of one answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Grounding {
    pub invented: Vec<String>,
    pub uncited_sentences: Vec<String>,
    pub mismatched: Vec<Mismatch>,
}

// ---------------------------------------------------------------- handles

/// Characters a handle never holds: the ones around it in prose, Markdown
/// and JSON.
fn stops_a_handle(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\''
                | '`'
                | '['
                | ']'
                | '('
                | ')'
                | '<'
                | '>'
                | '{'
                | '}'
                | ','
                | ';'
                | '|'
                | '*'
                | '\\'
        )
}

fn is_hex(c: char) -> bool {
    c.is_ascii_digit() || ('a'..='f').contains(&c)
}

/// Every evidence handle in `text`, in order, each once: `ev:` at the start
/// of a word, up to its twelve-digit hash. A full stop or a colon after
/// the hash is not part of it.
pub fn handles_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("ev:").map(|i| from + i) {
        from = at + 3;
        if text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            continue;
        }
        let word_end = text[at..]
            .find(stops_a_handle)
            .map_or(text.len(), |i| at + i);
        let word = &text[at..word_end];
        // The handle ends at its hash: the last `/` followed by twelve hex
        // digits and nothing alphanumeric.
        let chars: Vec<(usize, char)> = word.char_indices().collect();
        let mut found = None;
        for (k, &(i, c)) in chars.iter().enumerate().rev() {
            if c != '/' || k + 12 >= chars.len() {
                continue;
            }
            let hash = &chars[k + 1..k + 13];
            if hash.iter().all(|&(_, h)| is_hex(h))
                && chars.get(k + 13).is_none_or(|&(_, n)| !n.is_alphanumeric())
            {
                found = Some(i + 13);
                break;
            }
        }
        if let Some(end) = found {
            let handle = word[..end].to_string();
            if !out.contains(&handle) {
                out.push(handle);
            }
            from = at + end;
        }
    }
    out
}

// -------------------------------------------------------------- sentences

/// An answer cut into sentences: at the end of a line, and after `.`, `!`
/// or `?` followed by a space. A full stop inside a word stays in it, so
/// `10.0.1.2`, `17.9.4a` and `Gi1/0/1.` are kept whole. Fenced code is
/// left out (commands and configuration, not statements), and a piece
/// holding nothing but handles belongs to the sentence before it.
pub fn sentences(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        let line = strip_list_marker(line.trim());
        let mut start = 0;
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        for (k, &(i, c)) in chars.iter().enumerate() {
            let ends = matches!(c, '.' | '!' | '?')
                && chars.get(k + 1).is_some_and(|&(_, n)| n.is_whitespace());
            if ends {
                push_sentence(&mut out, &line[start..=i]);
                start = i + c.len_utf8();
            }
        }
        push_sentence(&mut out, &line[start..]);
    }
    out
}

fn strip_list_marker(line: &str) -> &str {
    for marker in ["- ", "* ", "+ ", "> "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return rest.trim_start();
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits < 4 {
        let rest = &line[digits..];
        if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return r.trim_start();
        }
    }
    line.trim_start_matches('#').trim_start()
}

fn push_sentence(out: &mut Vec<String>, piece: &str) {
    let piece = piece.trim();
    if piece.is_empty() {
        return;
    }
    let mut rest = piece.to_string();
    for h in handles_in(piece) {
        rest = rest.replace(&h, "");
    }
    let only_handles = !handles_in(piece).is_empty() && rest.chars().all(|c| !c.is_alphanumeric());
    match out.last_mut() {
        Some(last) if only_handles => {
            last.push(' ');
            last.push_str(piece);
        }
        _ => out.push(piece.to_string()),
    }
}

// ----------------------------------------------------------------- tokens

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Device,
    Address,
    Interface,
    Number,
}

/// Interface names' prefixes, long and short, as the platforms print them.
const INTERFACE_PREFIXES: &[&str] = &[
    "gigabitethernet",
    "gi",
    "gig",
    "ge",
    "tengigabitethernet",
    "tengige",
    "te",
    "xe",
    "fastethernet",
    "fa",
    "ethernet",
    "eth",
    "et",
    "port-channel",
    "portchannel",
    "po",
    "vlan",
    "vl",
    "loopback",
    "lo",
    "mgmt",
    "management",
    "tunnel",
    "tu",
    "twentyfivegige",
    "twe",
    "fortygigabitethernet",
    "fo",
    "hundredgige",
    "hu",
    "ae",
    "bundle-ether",
    "be",
    "serial",
    "se",
    "nve",
    "irb",
    "port",
    "lag",
    "trk",
    "wan",
    "lan",
    "internal",
    "dmz",
    "ha",
    "bond",
    "eno",
    "ens",
    "enp",
    "wlan",
    "br",
    "ethernet-",
];

/// A word with the punctuation around it taken off, and Markdown's marks.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '`' | '*'
                    | '|'
                    | '['
                    | ']'
                    | '('
                    | ')'
                    | '{'
                    | '}'
                    | '"'
                    | '<'
                    | '>'
                    | '='
                    | ';'
                    | '~'
            )
    })
    .map(|w| {
        w.trim_end_matches(['.', ',', ';', ':', '!', '?', '\''])
            .trim_start_matches(['\'', ','])
    })
    .filter(|w| !w.is_empty())
}

fn mac(w: &str) -> Option<String> {
    let hex: String = w
        .chars()
        .filter(|c| !matches!(c, '.' | ':' | '-'))
        .collect();
    let seps = w.len() - hex.len();
    (hex.len() == 12 && seps >= 2 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

/// An address as written, its prefix length kept: `10.0.0.0/24` is not
/// `10.0.0.0/25`. A MAC address reads as its twelve hex digits.
fn address(w: &str) -> Option<String> {
    let (ip, len) = w.split_once('/').unwrap_or((w, ""));
    if ip.parse::<std::net::Ipv4Addr>().is_ok()
        || (ip.contains(':') && ip.parse::<std::net::Ipv6Addr>().is_ok())
    {
        let ip = ip.to_ascii_lowercase();
        return Some(match len.parse::<u8>() {
            Ok(n) => format!("{ip}/{n}"),
            Err(_) => ip,
        });
    }
    mac(w)
}

/// A prefix length from a mask as a row holds it: `24` or `255.255.255.0`.
fn prefix_length(mask: &str) -> Option<u32> {
    let mask = mask.trim().trim_start_matches('/');
    if let Ok(n) = mask.parse::<u32>() {
        return (n <= 128).then_some(n);
    }
    let m = u32::from(mask.parse::<std::net::Ipv4Addr>().ok()?);
    (m.leading_ones() + m.trailing_zeros() == 32).then_some(m.leading_ones())
}

/// The keys a row keeps a prefix length or mask under.
const MASK_KEYS: &[&str] = &["mask", "prefix_length", "prefixlen", "masklen", "netmask"];

/// `GigabitEthernet1/0/1` and `Gi1/0/1` both read `gi1/0/1`: the prefix's
/// first two letters and the numbers.
fn interface(w: &str) -> Option<String> {
    let split = w.find(|c: char| c.is_ascii_digit())?;
    let (prefix, numbers) = w.split_at(split);
    let p = prefix.to_ascii_lowercase();
    if p.is_empty()
        || !p.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
        || !numbers
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '/' | '.' | ':'))
    {
        return None;
    }
    let known = INTERFACE_PREFIXES.contains(&p.as_str())
        || INTERFACE_PREFIXES.contains(&p.trim_end_matches('-'));
    if !known && !numbers.contains('/') {
        return None;
    }
    let short: String = p.chars().filter(|c| *c != '-').take(2).collect();
    Some(format!("{short}{numbers}"))
}

const UNITS: &[&str] = &[
    "%", "ms", "s", "sec", "secs", "kbps", "mbps", "gbps", "kb", "mb", "gb", "kb/s", "mb/s",
    "gb/s", "b", "bytes", "x", "k", "m", "g",
];

/// A number as written, or its digits when what follows them is a unit:
/// `1,000`, `1000` and `1000Mb/s` all read `1000`; `17.9.4a` stays itself.
fn number(w: &str) -> Option<String> {
    let w = w.strip_prefix(['+', '-']).unwrap_or(w);
    if !w.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let digits = w
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(w.len());
    let (n, rest) = w.split_at(digits);
    let n = n.trim_end_matches(['.', ',']).replace(',', "");
    if rest.is_empty() || UNITS.contains(&rest.to_ascii_lowercase().as_str()) {
        Some(n)
    } else {
        Some(w.to_ascii_lowercase())
    }
}

/// What a word names, and the form it is compared in.
fn classify(w: &str, devices: &HashSet<String>) -> Option<(Kind, String)> {
    let lower = w.to_ascii_lowercase();
    if devices.contains(&lower) {
        return Some((Kind::Device, lower));
    }
    if let Some(a) = address(w) {
        return Some((Kind::Address, a));
    }
    if let Some(i) = interface(w) {
        return Some((Kind::Interface, i));
    }
    number(w).map(|n| (Kind::Number, n))
}

/// Every form a row's values can be compared in.
fn row_forms(v: &Value, out: &mut HashSet<String>) {
    match v {
        Value::String(s) => {
            out.insert(s.to_ascii_lowercase());
            for w in words(s).chain(s.split(',').map(str::trim)) {
                out.insert(w.to_ascii_lowercase());
                // An address with its length also stands for the bare address.
                if let Some((ip, _)) = address(w).as_deref().and_then(|a| a.split_once('/')) {
                    out.insert(ip.to_string());
                }
                for f in [address(w), interface(w), number(w)].into_iter().flatten() {
                    out.insert(f);
                }
            }
        }
        Value::Number(n) => {
            out.insert(n.to_string());
        }
        Value::Array(a) => a.iter().for_each(|x| row_forms(x, out)),
        Value::Object(m) => {
            m.values().for_each(|x| row_forms(x, out));
            // A prefix kept apart from its mask reads as written with both.
            let len = MASK_KEYS
                .iter()
                .find_map(|k| m.get(*k))
                .and_then(|v| match v {
                    Value::String(s) => prefix_length(s),
                    Value::Number(n) => n
                        .as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .filter(|n| *n <= 128),
                    _ => None,
                });
            if let Some(len) = len {
                for v in m.values().filter_map(Value::as_str) {
                    if let Some(a) = address(v.trim())
                        .filter(|a| !a.contains('/') && (a.contains('.') || a.contains(':')))
                    {
                        out.insert(format!("{a}/{len}"));
                    }
                }
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------------------ check

/// The marks of `answer`. `returned` holds the handles the turn's tools
/// returned; `devices` the names a device of the project goes by;
/// `rows` gives the forms of what a returned handle names, `None` where it
/// names nothing any more.
pub fn check(
    answer: &str,
    returned: &[String],
    devices: &[String],
    rows: &dyn Fn(&str) -> Option<HashSet<String>>,
) -> Grounding {
    let returned: HashSet<&str> = returned.iter().map(String::as_str).collect();
    // A name of one word is looked up word by word; a name of several is
    // matched as a run of words, the longest first.
    let mut known: HashSet<String> = HashSet::new();
    let mut phrases: Vec<Vec<String>> = Vec::new();
    for d in devices {
        let ws: Vec<String> = words(d).map(str::to_ascii_lowercase).collect();
        match ws.len() {
            0 => {}
            1 => {
                known.extend(ws);
            }
            _ => phrases.push(ws),
        }
    }
    phrases.sort_by_key(|p| std::cmp::Reverse(p.len()));
    phrases.dedup();
    for h in &returned {
        if let Ok(cite::Handle::Row { device, .. }) = cite::parse(h) {
            known.insert(device.to_ascii_lowercase());
        }
    }
    let mut g = Grounding::default();
    for h in handles_in(answer) {
        if !returned.contains(h.as_str()) && !g.invented.contains(&h) {
            g.invented.push(h);
        }
    }
    for sentence in sentences(answer) {
        let handles = handles_in(&sentence);
        let mut bare = sentence.clone();
        for h in &handles {
            bare = bare.replace(h.as_str(), " ");
        }
        let ws: Vec<&str> = words(&bare).collect();
        let mut tokens: Vec<(String, Kind, String)> = Vec::new();
        let mut i = 0;
        'word: while i < ws.len() {
            for p in &phrases {
                if ws
                    .get(i..i + p.len())
                    .is_some_and(|run| run.iter().zip(p).all(|(w, n)| w.eq_ignore_ascii_case(n)))
                {
                    tokens.push((ws[i..i + p.len()].join(" "), Kind::Device, p.join(" ")));
                    i += p.len();
                    continue 'word;
                }
            }
            if let Some((k, f)) = classify(ws[i], &known) {
                tokens.push((ws[i].to_string(), k, f));
            }
            i += 1;
        }
        if tokens.is_empty() {
            continue;
        }
        if handles.is_empty() {
            g.uncited_sentences.push(sentence);
            continue;
        }
        // Where nothing cited resolves, no row holds any of it.
        let cited: Vec<HashSet<String>> = handles
            .iter()
            .filter(|h| returned.contains(h.as_str()))
            .filter_map(|h| rows(h))
            .collect();
        let mut missing: Vec<String> = Vec::new();
        for (w, kind, form) in &tokens {
            // A count of the rows cited is held by citing them.
            let counted =
                *kind == Kind::Number && !cited.is_empty() && *form == cited.len().to_string();
            let held = counted
                || cited
                    .iter()
                    .any(|r| r.contains(form) || r.contains(&w.to_ascii_lowercase()));
            if !held && !missing.iter().any(|m| m == w) {
                missing.push(w.to_string());
            }
        }
        if !missing.is_empty() {
            g.mismatched.push(Mismatch {
                sentence,
                handles,
                missing,
            });
        }
    }
    g
}

/// The marks of a turn: `answer` is what the model wrote last, `narration`
/// what it wrote before calling tools. Narration is checked for handles no
/// tool returned and against the rows it cites, not for citing nothing.
pub fn check_turn(
    answer: &str,
    narration: &str,
    returned: &[String],
    devices: &[String],
    rows: &dyn Fn(&str) -> Option<HashSet<String>>,
) -> Grounding {
    let mut g = check(narration, returned, devices, rows);
    let a = check(answer, returned, devices, rows);
    for h in a.invented {
        if !g.invented.contains(&h) {
            g.invented.push(h);
        }
    }
    g.uncited_sentences = a.uncited_sentences;
    g.mismatched.extend(a.mismatched);
    g
}

/// The handles a tool's successful result issues. Only `get_evidence`
/// issues one, alone on its first line, and only when the handle it was
/// given still names a fact; a handle anywhere else in a result, such as in
/// what a device printed, is text, not evidence Corelens gave.
pub fn issued_handles(tool: &str, text: &str) -> Vec<String> {
    if tool != "get_evidence" {
        return Vec::new();
    }
    let first = text.lines().next().unwrap_or("").trim();
    let found = handles_in(first);
    if found.len() == 1 && found[0] == first {
        found
    } else {
        Vec::new()
    }
}

/// What `get_evidence` says of a handle that no longer names a fact. The
/// handle is not alone on the first line, so it is not issued.
fn changed_text(handle: &str) -> String {
    format!("The evidence changed since it was cited: nothing in that run says what {handle} named any more. Do not state it; read the run again for what it says now.")
}

/// The forms of everything a resolved handle names: the row, the device
/// it came from by its run id, address and prompt's hostname, the project
/// devices at that address, and for a derived link the rows it rests on.
pub fn resolved_forms(
    conn: &rusqlite::Connection,
    project: &str,
    handle: &str,
    project_devices: &[crate::mcp::project::Device],
) -> Option<HashSet<String>> {
    let Ok(Resolved::Found {
        cite,
        row,
        derived_from,
        ..
    }) = cite::resolve(conn, project, handle)
    else {
        return None;
    };
    let mut forms = HashSet::new();
    row_forms(&row, &mut forms);
    for d in &derived_from {
        row_forms(d, &mut forms);
    }
    forms.insert(cite.device.to_ascii_lowercase());
    let run_devices = crate::collection_db::list_devices(conn, &cite.run).unwrap_or_default();
    let named: Vec<&str> = match &row {
        Value::Object(m) if m.contains_key("a_dev") => ["a_dev", "b_dev"]
            .iter()
            .filter_map(|k| m.get(*k).and_then(Value::as_str))
            .collect(),
        _ => vec![cite.device.as_str()],
    };
    for d in run_devices
        .iter()
        .filter(|d| named.contains(&d.device_id.as_str()))
    {
        let hostname = crate::mcp::project::hostname_from_prompt(&d.prompt);
        for name in [d.host.as_str(), hostname.as_str()] {
            if !name.is_empty() {
                forms.insert(name.to_ascii_lowercase());
            }
        }
        for p in project_devices {
            let at_address = p.addresses().iter().any(|(_, a)| a == &d.host);
            let by_name = !hostname.is_empty()
                && (p.label().eq_ignore_ascii_case(&hostname)
                    || p.field("hostname").eq_ignore_ascii_case(&hostname));
            if at_address || by_name {
                forms.insert(
                    words(p.label())
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_ascii_lowercase(),
                );
                let h = p.field("hostname");
                if !h.is_empty() {
                    forms.insert(h.to_ascii_lowercase());
                }
            }
        }
    }
    Some(forms)
}

/// The forms of a fact given as text under its handle: its words, and the
/// device a row's handle names.
pub fn text_forms(handle: &str, text: &str) -> HashSet<String> {
    let mut forms = HashSet::new();
    row_forms(&Value::String(text.to_string()), &mut forms);
    if let Ok(cite::Handle::Row { device, .. }) = cite::parse(handle) {
        forms.insert(device.to_ascii_lowercase());
    }
    forms
}

/// The label a shape has when it is dropped from the palette, one per
/// kind of shape. A shape that still has it has not been given a name, and
/// most are ordinary words ("Firewall", "Router", "Server").
const DEFAULT_LABELS: &[&str] = &[
    "Generic device",
    "Firewall",
    "Router",
    "Core switch",
    "Distribution switch",
    "Access switch",
    "L3 switch",
    "L2 switch",
    "Wireless controller",
    "Wireless AP",
    "IP phone",
    "Blade chassis",
    "Load balancer",
    "Web application firewall",
    "Server",
    "Virtual machine",
    "VM host",
    "Storage",
    "Endpoint / client",
    "Printer",
    "Camera / IoT",
    "ISP / Internet",
    "Private cloud",
    "Data centre / site",
    "VPN / tunnel",
    "MPLS cloud",
    "Rack",
    "Patch panel",
    "PDU",
    "UPS",
    "Application / service",
    "Database",
    "Custom image",
    "Rectangle",
    "Rounded rectangle",
    "Circle",
    "Diamond",
    "Cloud",
    "Section",
    "Callout",
    "Text",
];

/// The names the open project's devices go by: a label the device was
/// given, and its hostname.
pub fn device_names(devices: &[crate::mcp::project::Device]) -> Vec<String> {
    devices
        .iter()
        .flat_map(|d| {
            let label = d.label().trim();
            let named = !DEFAULT_LABELS.iter().any(|l| l.eq_ignore_ascii_case(label));
            [
                if named {
                    label.to_string()
                } else {
                    String::new()
                },
                d.field("hostname").trim().to_string(),
            ]
        })
        .filter(|n| !n.is_empty())
        .collect()
}

// ----------------------------------------------------------- get_evidence

/// `get_evidence`: what one handle names, where it came from and when, and
/// the reply it was read from while that is kept. The reply is made safe
/// on its own, so a secret in it withholds the reply and not the cite.
pub fn evidence_tool(state: &AppState, project: &str, arguments: &Value) -> Result<String, String> {
    let handle = arguments
        .get("handle")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .ok_or("get_evidence: give the handle, as a tool returned it (ev:…).")?;
    let resolved = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        cite::resolve(&conn, project, handle)?
    };
    let (cite, row, raw, derived_from) = match resolved {
        Resolved::Changed { handle } => return Ok(changed_text(&handle)),
        Resolved::Found {
            cite,
            row,
            raw,
            derived_from,
        } => (cite, row, raw, derived_from),
    };
    // The handle alone on the first line is what issues it (`issued_handles`).
    let mut out = vec![cite.handle.clone()];
    out.push(origin_line(&cite, &row));
    let when = |at: Option<i64>| match (at, cite.at_kind) {
        (Some(ms), cite::AtKind::Import) => format!(
            "when the files were imported, {}",
            crate::mcp::audit::when(ms)
        ),
        (Some(ms), cite::AtKind::Reply) => format!(
            "{} by Corelens's clock when the reply arrived",
            crate::mcp::audit::when(ms)
        ),
        (None, _) => "no time recorded".to_string(),
    };
    match (&cite.command, cite.table.as_str()) {
        (Some(cmd), _) => out.push(format!(
            "Command: {cmd}{} · {}",
            cite.seq
                .map(|s| format!(" (command log line {s})"))
                .unwrap_or_default(),
            when(cite.at)
        )),
        (None, "link" | "l3") => {
            if derived_from.is_empty() {
                out.push("Derived by Corelens; it records no rows of its own (a layer-3 adjacency rests on the subnet both ends share and the protocols that confirm it).".into());
            } else {
                out.push("Derived by Corelens from:".into());
                for e in &derived_from {
                    let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("");
                    let cmd = if s("cmd").is_empty() {
                        s("command")
                    } else {
                        s("cmd")
                    };
                    out.push(format!(
                        "- {} · {cmd} · {}",
                        s("device"),
                        when(e.get("at").and_then(Value::as_i64))
                    ));
                }
            }
        }
        (None, _) => out.push("No command log line stands behind this row.".into()),
    }
    // Each value of the row through the gate on its own: the rules that know
    // a secret by its keyword begin at the start of a line, which a value
    // inside one line of JSON never is.
    let secrets = crate::mcp::vault_secrets(state);
    let row = crate::mcp::ledger::gated(row, &secrets);
    out.push(format!(
        "Row: {}",
        serde_json::to_string(&row).unwrap_or_default()
    ));
    match raw {
        cite::RawReply::Kept { text } => {
            let section =
                redact::gate_sections(&[("the raw reply", text.as_str())], &secrets).remove(0);
            let room =
                EVIDENCE_CHARS.saturating_sub(out.iter().map(|l| l.len() + 1).sum::<usize>());
            out.push(raw_excerpt(&section.text, &row, room));
        }
        cite::RawReply::NotKept { kept_runs } => out.push(format!(
            "Raw reply not kept: only the newest {kept_runs} runs keep theirs."
        )),
        cite::RawReply::None => {}
    }
    Ok(out.join("\n"))
}

/// Where a cited row is from: its run, device and table. The way out is
/// said to be one, so that nobody reading the evidence takes a default
/// route's next hop for a cable or for a neighbour.
pub(crate) fn origin_line(cite: &cite::Cite, row: &Value) -> String {
    let source = if cite.run_source == "import" {
        "imported from files"
    } else {
        "collected live"
    };
    let what = if cite::is_way_out(row) {
        " (the way out: where this device's default route leaves the network; not a cable, and its far end is not a neighbour)"
    } else {
        ""
    };
    format!(
        "Run {} ({source}) · device {} · table {}{what}",
        cite.run, cite.device, cite.table
    )
}

/// What the evidence tool's answer may run to: a tool result less the room
/// its cap's note needs. The tool takes only the handle, so it cannot be
/// asked for another part of a reply; the part it shows is the row's own.
const EVIDENCE_CHARS: usize = corelens_mcp::tools::MAX_RESULT_CHARS * 5 / 6;

/// The raw reply as the evidence tool shows it: whole when it fits in
/// `room`, otherwise the lines around where the row's values appear, with
/// which lines those are of how many.
fn raw_excerpt(reply: &str, row: &Value, room: usize) -> String {
    if reply.len() + "Raw reply:\n".len() <= room {
        return format!("Raw reply:\n{reply}");
    }
    let lines: Vec<&str> = reply.lines().collect();
    let mut values = Vec::new();
    row_strings(row, &mut values);
    values.sort();
    values.dedup();
    // A value on few lines says more of where the row is than one on many.
    let on = |v: &str, l: &str| {
        l.match_indices(v).any(|(i, _)| {
            let before = l[..i].chars().next_back();
            let after = l[i + v.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric())
                && !after.is_some_and(|c| c.is_alphanumeric() || c == '/')
        })
    };
    let weights: Vec<(&str, f64)> = values
        .iter()
        .filter_map(|v| {
            let n = lines.iter().filter(|l| on(v, l)).count();
            (n > 0).then(|| (v.as_str(), 1.0 / n as f64))
        })
        .collect();
    let score = |l: &str| {
        weights
            .iter()
            .filter(|(v, _)| on(v, l))
            .map(|(_, w)| w)
            .sum::<f64>()
    };
    let anchor = (0..lines.len()).fold(None::<(usize, f64)>, |best, i| {
        let s = score(lines[i]);
        if s > 0.0 && best.is_none_or(|(_, b)| s > b) {
            Some((i, s))
        } else {
            best
        }
    });
    let anchor = anchor.map_or(0, |(i, _)| i);
    // A quarter of the room to the lines before the anchor, where a
    // record's first line may be (the best-matched line can be one of its
    // later ones), then onward while there is room; what room the end of
    // the reply leaves goes to the lines before.
    let room = room.saturating_sub(120);
    let (mut from, mut to, mut used) = (anchor, anchor, 0);
    let take = |i: usize, used: &mut usize, room: usize| {
        let n = lines[i].len() + 1;
        (*used + n <= room).then(|| *used += n).is_some()
    };
    while from > 0 && take(from - 1, &mut used, room / 4) {
        from -= 1;
    }
    while to < lines.len() && take(to, &mut used, room) {
        to += 1;
    }
    while from > 0 && to == lines.len() && take(from - 1, &mut used, room) {
        from -= 1;
    }
    let what = if weights.is_empty() {
        "from its start"
    } else {
        "around where this row's values appear"
    };
    format!(
        "Raw reply, lines {}-{} of {} ({what}; the whole reply is longer than a tool result):\n{}",
        from + 1,
        to,
        lines.len(),
        lines[from..to].join("\n")
    )
}

/// The row's string values of three characters or more, not those Corelens
/// adds itself (under a key that begins with `_`).
fn row_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) if s.trim().len() > 2 => out.push(s.trim().to_string()),
        Value::Array(a) => a.iter().for_each(|v| row_strings(v, out)),
        Value::Object(m) => m
            .iter()
            .filter(|(k, _)| !k.starts_with('_'))
            .for_each(|(_, v)| row_strings(v, out)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_splitter_keeps_addresses_versions_and_interfaces_whole() {
        let table: &[(&str, &[&str])] = &[
            (
                "The gateway is 10.0.1.2. It answers.",
                &["The gateway is 10.0.1.2.", "It answers."],
            ),
            (
                "SW1 runs 17.9.4a. It was reloaded.",
                &["SW1 runs 17.9.4a.", "It was reloaded."],
            ),
            (
                "The uplink is Gi1/0/1. It is up.",
                &["The uplink is Gi1/0/1.", "It is up."],
            ),
            ("Down on Gi1/0/1.", &["Down on Gi1/0/1."]),
            (
                "Is it up? Yes! Gi1/0/1 is up.",
                &["Is it up?", "Yes!", "Gi1/0/1 is up."],
            ),
            (
                "- first 10.0.1.2\n- second\n\n2. third",
                &["first 10.0.1.2", "second", "third"],
            ),
            (
                "Gi1/0/1 is down. [ev:col-1/dev-a/3/arp/0123456789ab]",
                &["Gi1/0/1 is down. [ev:col-1/dev-a/3/arp/0123456789ab]"],
            ),
            (
                "Run this:\n```\ninterface Gi1/0/1\n shutdown\n```\nThen look.",
                &["Run this:", "Then look."],
            ),
        ];
        for (text, want) in table {
            assert_eq!(
                sentences(text),
                want.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                "{text:?}"
            );
        }
        for (w, kind, form) in [
            ("10.0.1.2", Kind::Address, "10.0.1.2"),
            ("17.9.4a", Kind::Number, "17.9.4a"),
            ("Gi1/0/1", Kind::Interface, "gi1/0/1"),
            ("GigabitEthernet1/0/1", Kind::Interface, "gi1/0/1"),
            ("0200.0000.0050", Kind::Address, "020000000050"),
            ("1,000", Kind::Number, "1000"),
            ("100ms", Kind::Number, "100"),
        ] {
            assert_eq!(
                classify(w, &HashSet::new()),
                Some((kind, form.to_string())),
                "{w}"
            );
        }
        assert_eq!(words("on Gi1/0/1.").collect::<Vec<_>>(), ["on", "Gi1/0/1"]);
        for not_one in ["IPv4", "L3", "the", "OSPF"] {
            assert_eq!(classify(not_one, &HashSet::new()), None, "{not_one}");
        }
    }

    #[test]
    fn handles_are_found_in_prose_markdown_and_json() {
        let row = "ev:col-1/dev-a/3/arp/0123456789ab";
        let link = "ev:col-1/link/SW-A:Gi1/0/1~SW-B:Gi1/0/2/abcdefabcdef";
        let text = format!("It is learned there ({row}). The link [{link}]: up.\n{{\"handle\":\"{row}\"}} `{link}` prev:x/0123456789ab ev:col-1/dev-a/3/arp/0123456789abcd");
        assert_eq!(handles_in(&text), [row, link]);
        assert_eq!(handles_in(&format!("{row}.")), [row]);
        assert!(handles_in("no handles, not even ev:col-1/x").is_empty());
    }

    fn forms(values: Value) -> HashSet<String> {
        let mut f = HashSet::new();
        row_forms(&values, &mut f);
        f
    }

    #[test]
    fn one_answer_gets_each_mark_once() {
        let good = "ev:col-1/SW1/3/arp/0123456789ab";
        let invented = "ev:col-1/SW1/3/arp/ffffffffffff";
        let returned = vec![good.to_string()];
        let rows = |h: &str| {
            (h == good).then(|| forms(serde_json::json!({ "_device": "SW1", "address": "192.0.2.50", "interface": "Vlan10", "_cmd": "show ip arp" })))
        };
        let answer = format!(
            "SW1 learned 192.0.2.50 on Vlan10 [{good}].\nThe entry was learned on Gi1/0/9 [{good}].\nThe spare port is listed too [{invented}].\nThe gateway answers at 192.0.2.1.\nThat is all."
        );
        let g = check(&answer, &returned, &["SW1".into()], &rows);
        assert_eq!(g.invented, [invented]);
        assert_eq!(g.uncited_sentences, ["The gateway answers at 192.0.2.1."]);
        assert_eq!(g.mismatched.len(), 1, "{g:?}");
        assert_eq!(g.mismatched[0].missing, ["Gi1/0/9"]);
        assert_eq!(g.mismatched[0].handles, [good]);
    }

    #[test]
    fn interfaces_compare_however_they_are_abbreviated() {
        let good = "ev:col-1/SW1/2/interface/0123456789ab";
        let rows = |_: &str| {
            Some(forms(
                serde_json::json!({ "_device": "SW1", "interface": "GigabitEthernet1/0/1", "speed": "1000Mb/s", "mac": "02:00:00:00:00:50" }),
            ))
        };
        let g = check(
            &format!("Gi1/0/1 on SW1 runs at 1000 Mb/s, MAC 0200.0000.0050 [{good}]."),
            &[good.to_string()],
            &["SW1".into()],
            &rows,
        );
        assert_eq!(g, Grounding::default());
    }

    #[test]
    fn a_prefix_is_compared_with_its_length_and_a_count_with_the_rows_cited() {
        let route = "ev:col-1/R1/4/route/0123456789ab";
        let rows = |_: &str| {
            Some(forms(
                serde_json::json!({ "_device": "R1", "prefix": "10.0.0.0", "mask": "24", "next_hop": "192.0.2.1" }),
            ))
        };
        let r = vec![route.to_string()];
        let g = check(
            &format!("R1 routes 10.0.0.0/25 to 192.0.2.1 [{route}]."),
            &r,
            &["R1".into()],
            &rows,
        );
        assert_eq!(g.mismatched.len(), 1, "{g:?}");
        assert_eq!(g.mismatched[0].missing, ["10.0.0.0/25"]);
        for fine in [
            format!("R1 routes 10.0.0.0/24 to 192.0.2.1 [{route}]."),
            format!("R1 routes 10.0.0.0 to 192.0.2.1 [{route}]."),
        ] {
            assert_eq!(
                check(&fine, &r, &["R1".into()], &rows),
                Grounding::default(),
                "{fine}"
            );
        }
        let dotted = |_: &str| {
            Some(forms(
                serde_json::json!({ "prefix": "10.0.0.0", "mask": "255.255.255.0" }),
            ))
        };
        assert_eq!(
            check(
                &format!("R1 has 10.0.0.0/24 [{route}]."),
                &r,
                &["R1".into()],
                &dotted
            )
            .mismatched
            .len(),
            1,
            "R1 is not in that row"
        );
        assert_eq!(
            check(&format!("It has 10.0.0.0/24 [{route}]."), &r, &[], &dotted),
            Grounding::default()
        );

        let (a, b) = (
            "ev:col-1/SW1/3/arp/0123456789ab",
            "ev:col-1/SW1/3/arp/abcdef012345",
        );
        let two = vec![a.to_string(), b.to_string()];
        let arp = |h: &str| {
            Some(forms(
                serde_json::json!({ "_device": "SW1", "address": if h == a { "192.0.2.50" } else { "192.0.2.51" } }),
            ))
        };
        assert_eq!(
            check(
                &format!("SW1 has 2 ARP entries [{a}] [{b}]."),
                &two,
                &["SW1".into()],
                &arp
            ),
            Grounding::default()
        );
        assert_eq!(
            check(
                &format!("SW1 has 3 ARP entries [{a}] [{b}]."),
                &two,
                &["SW1".into()],
                &arp
            )
            .mismatched[0]
                .missing,
            ["3"]
        );
    }

    #[test]
    fn a_shape_s_default_label_is_not_a_device_name_and_a_name_of_several_words_is() {
        let doc = serde_json::json!({ "pages": [{ "id": "p1", "name": "One", "nodes": [
            { "id": "n1", "type": "device", "data": { "label": "Firewall", "deviceType": "firewall" } },
            { "id": "n2", "type": "device", "data": { "label": "Router", "deviceType": "router" } },
            { "id": "n3", "type": "device", "data": { "label": "Core switch", "deviceType": "core-switch" } },
            { "id": "n4", "type": "device", "data": { "label": "Core A", "deviceType": "core-switch" } },
            { "id": "n5", "type": "device", "data": { "label": "Edge switch 1", "deviceType": "access-switch" } }
        ] }] });
        let names = device_names(&crate::mcp::project::devices(&doc));
        assert_eq!(names, ["Core A", "Edge switch 1"]);
        let none = |_: &str| None;
        let g = check("Traffic leaves through the firewall. The router drops it. The core switch is fine. Core A drops it.", &[], &names, &none);
        assert_eq!(g.uncited_sentences, ["Core A drops it."]);
        let h = "ev:col-1/dev-e1/2/interface/0123456789ab";
        let rows = |_: &str| {
            Some(
                forms(serde_json::json!({ "interface": "Gi1/0/1" }))
                    .into_iter()
                    .chain(["edge switch 1".to_string()])
                    .collect(),
            )
        };
        assert_eq!(
            check(
                &format!("Edge switch 1 has Gi1/0/1 up [{h}]."),
                &[h.to_string()],
                &names,
                &rows
            ),
            Grounding::default()
        );
    }

    #[test]
    fn the_default_labels_are_the_palette_s() {
        let icons = include_str!("../../../src/components/icons.tsx");
        let start = icons
            .find("export const DEVICE_LABEL")
            .expect("DEVICE_LABEL");
        let body = &icons[start..start + icons[start..].find("};").expect("its end")];
        let labels: Vec<&str> = body
            .lines()
            .filter_map(|l| l.trim().strip_suffix("',"))
            .filter_map(|l| l.rsplit_once(": '").map(|(_, v)| v))
            .collect();
        assert!(labels.len() > 30, "{labels:?}");
        for l in &labels {
            assert!(
                DEFAULT_LABELS.contains(l),
                "{l} is a default label in icons.tsx"
            );
        }
        assert_eq!(labels.len(), DEFAULT_LABELS.len());
    }

    #[test]
    fn get_evidence_issues_the_handle_it_found_and_nothing_else_does() {
        let h = "ev:col-1/dev-a/3/arp/0123456789ab";
        assert_eq!(issued_handles("get_evidence", &format!("{h}\nRun col-1 (collected live) · device dev-a · table arp\nRaw reply:\nev:col-1/dev-a/3/arp/aaaaaaaaaaaa")), [h]);
        assert!(issued_handles("get_evidence", &changed_text(h)).is_empty());
        assert!(issued_handles("run_show_command", &format!("{h}\nGi1/0/1 up")).is_empty());
    }
}
