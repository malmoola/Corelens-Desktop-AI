//! The model named in what a device or a neighbour says of itself.
//!
//! CDP has a field for the platform and LLDP one for a system description,
//! which is whatever its maker chose to put there: a model and a version, a
//! banner with a copyright in it, the kernel a server runs. A person is
//! shown the model that text names, or nothing: never the maker's name,
//! and never the text. The text is still what a neighbour is classed by.
//!
//! The descriptions in the tests are the shapes the crawler's captures and
//! the vendors' documentation have; names and numbers are invented.

/// Makers' names and plain nouns, which stand before a model and are no
/// part of it.
const NOT_THE_MODEL: &[&str] = &[
    "cisco",
    "aruba",
    "hpe",
    "hp",
    "h3c",
    "anw",
    "juniper",
    "arista",
    "extreme",
    "huawei",
    "ruckus",
    "brocade",
    "dell",
    "emc",
    "fortinet",
    "palo",
    "alto",
    "networks",
    "networking",
    "mikrotik",
    "ubiquiti",
    "ubnt",
    "meraki",
    "viptela",
    "nvidia",
    "mellanox",
    "mlnx",
    "inc.",
    "inc",
    "systems",
    "polycom",
    "yealink",
    "avaya",
    "axis",
    "an",
    "a",
    "the",
    "device",
    "model",
    "switch",
    "router",
    "firewall",
    "stack",
    "unit",
    "slot",
    "series",
];

/// Words of software: a clause that holds one names what runs, not what
/// it runs on.
const SOFTWARE: &[&str] = &[
    "software",
    "version",
    "kernel",
    "release",
    "revision",
    "copyright",
    "firmware",
    "build",
    "built",
    "compiled",
    "rom",
    "bios",
    "linux",
    "gnu/linux",
    "windows",
    "debian",
    "ubuntu",
    "centos",
    "junos",
    "date:",
];

/// Processors, which have a letter and a digit in them as a model has.
const PROCESSORS: &[&str] = &[
    "x86", "x86_64", "amd64", "arm64", "aarch64", "armv7", "i386", "i686",
];

/// The model `text` names, or `None` where it names none.
///
/// A model has a number in it: the rule a version banner is read by. The
/// first clause that says nothing of software and holds such a word gives
/// it, with the words that belong to it: `JL256A 2930F-48G-PoE+-4SFP+` is
/// two such words together, and a bare number needs the word before it,
/// `vEdge 2000`.
///
/// Three systems say it in a place of their own ([`in_its_place`]), and a
/// product code alone needs no number to be one ([`is_a_product_code`]),
/// nor does a MikroTik board's name.
pub fn model_named(text: &str) -> Option<String> {
    if let Some(model) = in_its_place(text) {
        return Some(model);
    }
    let (what, _) = crate::lldp::model_and_version(text);
    let alone = what.trim();
    let board = alone.strip_prefix("MikroTik ").unwrap_or(alone);
    if is_a_product_code(alone) {
        return Some(alone.to_string());
    }
    if board
        .split(' ')
        .next()
        .is_some_and(|w| MIKROTIK_BOARDS.contains(&w))
    {
        return Some(board.to_string());
    }
    let what = without_brackets(&what);
    // What a system says it is running on is the box, wherever it says it.
    let on = what.split_once(" running on ").map(|(_, on)| on);
    on.into_iter()
        .chain(what.split([',', ';', '\n', '\r']))
        .find_map(model_in_clause)
}

/// The first words of MikroTik's boards that have a name and not a number:
/// `hEX PoE lite`, `hAP ac^2`, `cAP XL ac`. A router names its neighbours'
/// boards by them.
const MIKROTIK_BOARDS: &[&str] = &[
    "hEX", "hAP", "cAP", "wAP", "mAP", "LtAP", "SXT", "SXTsq", "LHG", "LDF", "Audience", "Chateau",
    "OmniTIK", "BaseBox", "NetBox", "NetMetal", "DynaDish", "PowerBox", "KNOT", "netPower",
    "netFiber", "FiberBox",
];

/// The model where a system's own description always has it: in brackets
/// after ExtremeXOS's name (`ExtremeXOS (X440G2-24p-10G4) version 31.7`),
/// after `MODEL:` in a mobility controller's (`ArubaOS (MODEL: 7030),
/// Version 8.10`), and last in RouterOS's, after the release and its
/// channel (`MikroTik RouterOS 7.14.3 (stable) hEX PoE lite`). A name there
/// is the model whatever it looks like.
fn in_its_place(text: &str) -> Option<String> {
    let bracketed = |after: &str| {
        let (_, rest) = text.split_once(after)?;
        let model = rest.split(')').next()?.trim();
        (!model.is_empty()).then(|| model.to_string())
    };
    if let Some(m) = bracketed("ExtremeXOS (").or_else(|| bracketed("(MODEL:")) {
        return Some(m);
    }
    let rest = text.trim().strip_prefix("MikroTik RouterOS ")?;
    let (_, rest) = rest.split_once(' ')?;
    let rest = rest.trim();
    let board = match rest.strip_prefix('(') {
        Some(channel) => channel.split_once(')')?.1.trim(),
        None => rest,
    };
    (!board.is_empty()).then(|| board.to_string())
}

/// `UAP-AC-Lite`, `UAP-AC-LR`: one word in parts, with nothing beside it,
/// that opens with capitals. The name of a system (`ArubaOS-CX`, `NX-OS`)
/// is none.
fn is_a_product_code(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let first = parts[0];
    parts.len() > 1
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()))
        && !parts
            .iter()
            .any(|p| p.ends_with("OS") || is_one_of(p, SOFTWARE))
        && first.len() > 1
        && first
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// Words for the kind of box, which end a product's name on one line of
/// one platform and are left out on another.
const KIND_OF_BOX: &[&str] = &[
    "chassis", "switch", "router", "routing", "terabit", "ethernet", "series",
];

/// The one form a model a device names is written in, whichever engine read
/// it: the device's own letters, large and small, a note in parentheses
/// left out (`Nexus7000 C7010 (10 Slot) Chassis`) and the words for the
/// kind of box after it left out (`Nexus9000 C93180YC-FX Chassis`,
/// `S6730-H24X6C Routing Switch`, `ASR9K Series`), as they are where a
/// neighbour is shown with the model it names. A name with no number in it
/// is kept whole. `None` where nothing is left.
pub fn written(model: &str) -> Option<String> {
    let bare = model
        .trim_matches(|c: char| matches!(c, '[' | ']' | '"' | '\'') || c.is_whitespace())
        .split(',')
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| matches!(c, '"' | '\''));
    let kept = match bare.split_once(" (") {
        Some(_) => without_brackets(bare),
        None => bare.to_string(),
    };
    let mut words: Vec<&str> = kept.split_whitespace().collect();
    while let Some((last, before)) = words.split_last() {
        let named = before.iter().any(|w| w.chars().any(|c| c.is_ascii_digit()));
        if !named || !is_one_of(last, KIND_OF_BOX) {
            break;
        }
        words.pop();
    }
    (!words.is_empty()).then(|| words.join(" "))
}

fn without_brackets(text: &str) -> String {
    let mut depth = 0usize;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '(' | '[' => {
                depth += 1;
                out.push(' ');
            }
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn is_one_of(word: &str, list: &[&str]) -> bool {
    list.iter().any(|w| word.eq_ignore_ascii_case(w))
}

/// `7.14.3`, `v2.0.9-hotfix.7`, `ML.10.18.1002`, `6.1.0-18-amd64`: a
/// release, which has a dot between two of its numbers or two dots.
fn is_a_release(word: &str) -> bool {
    let parts: Vec<&str> = word.split('.').collect();
    let digit = |p: &&str| p.starts_with(|c: char| c.is_ascii_digit());
    parts.len() > 2
        || (parts.len() == 2 && digit(&parts[1]) && {
            let head = parts[0].trim_start_matches(['v', 'V']);
            !head.is_empty() && head.chars().all(|c| c.is_ascii_digit())
        })
}

/// A word that is a model or a part of one: it has a digit, is no release,
/// address, date or processor, and is not a count of ports (`24-Port`).
fn is_model_word(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_digit())
        // `H3C` is a maker.
        && !is_one_of(word, NOT_THE_MODEL)
        && !word.contains([':', '#', '@', '='])
        && !is_a_release(word)
        && !is_one_of(word, PROCESSORS)
        && !word.to_ascii_lowercase().contains("-port")
        // `10/100`, `10/100/1000`: speeds.
        && !(word.contains('/')
            && word.chars().all(|c| c.is_ascii_digit() || c == '/'))
}

fn model_in_clause(clause: &str) -> Option<String> {
    let words: Vec<&str> = clause
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'')))
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| is_one_of(w, SOFTWARE)) {
        return None;
    }
    let first = words.iter().position(|w| is_model_word(w))?;
    let end = words[first..]
        .iter()
        .position(|w| !is_model_word(w))
        .map_or(words.len(), |n| first + n);
    // A word that starts with its number is the end of a name: `vEdge
    // 2000`, `EdgeRouter 4`, `IP Phone 8845`, `FortiGate 100F`.
    let mut start = first;
    if words[first].starts_with(|c: char| c.is_ascii_digit()) {
        while start > 0 && !is_one_of(words[start - 1], NOT_THE_MODEL) {
            start -= 1;
        }
        // Alone, a short number says nothing: `Switch 2`.
        if start == first && words[first].len() < 3 {
            return None;
        }
    }
    Some(words[start..end].join(" "))
}

#[cfg(test)]
mod tests {
    use super::{model_named, written};

    #[test]
    fn a_model_is_written_one_way_in_the_device_s_own_letters() {
        for (said, model) in [
            ("ex2300-48p", "ex2300-48p"),
            ("Nexus9000 C93180YC-FX Chassis", "Nexus9000 C93180YC-FX"),
            ("Nexus7000 C7010 (10 Slot) Chassis", "Nexus7000 C7010"),
            ("S6730-H24X6C Routing Switch", "S6730-H24X6C"),
            ("S7706 Terabit Routing Switch", "S7706"),
            ("5940 48XGT 6QSFP+ Switch", "5940 48XGT 6QSFP+"),
            ("ASR9K Series", "ASR9K"),
            (
                "JL662A 6300M 24SR5 CL6 PoE 4SFP56 Swch",
                "JL662A 6300M 24SR5 CL6 PoE 4SFP56 Swch",
            ),
            // The name of a box that has no number is its whole name.
            ("Simulated router", "Simulated router"),
            ("['C9300-48P', 'C9300-48P']", "C9300-48P"),
        ] {
            assert_eq!(written(said).as_deref(), Some(model), "{said}");
        }
        for nothing in ["", "  ", "[]"] {
            assert_eq!(written(nothing), None);
        }
    }

    #[test]
    fn a_description_is_its_model_without_its_maker_or_its_text() {
        for (text, model) in [
            ("C9300-48P", "C9300-48P"),
            ("cisco C9120AXI-B", "C9120AXI-B"),
            ("Cisco IP Phone 8845", "IP Phone 8845"),
            ("N9K-C93180YC-FX", "N9K-C93180YC-FX"),
            ("FortiSwitch-124F v7.4.3,build0830,240305 (GA)", "FortiSwitch-124F"),
            ("Invented Networks, Inc. ex2300-48p Ethernet Switch, kernel JUNOS 21.4R3-S5.4, Build date: 2023-09-12 03:21:47 UTC Copyright (c) 1996-2023 Invented Networks, Inc.", "ex2300-48p"),
            ("Aruba JL256A 2930F-48G-PoE+-4SFP+ Switch, revision WC.16.11.0021, ROM WC.16.01.0010 (/ws/build/code)", "JL256A 2930F-48G-PoE+-4SFP+"),
            ("SG300-28 28-Port Gigabit Managed Switch", "SG300-28"),
            ("Viptela vEdge 1000, version 20.6.4", "vEdge 1000"),
            ("Viptela vEdge 2000 20.6.4", "vEdge 2000"),
            ("Cisco AireOS Software, AIR-CT3504-K9, Version 8.10.185.0", "AIR-CT3504-K9"),
            ("Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), Version 15.2(7)E4, RELEASE SOFTWARE (fc2)", "C2960CX"),
            ("HPE ANW JL727A  ML.10.18.1002", "JL727A"),
            ("ArubaOS-CX GL_10.09.1010, Aruba 6300M 48G", "6300M 48G"),
            ("HPE 5940 48XGT 6QSFP+ Switch", "5940 48XGT 6QSFP+"),
            ("Meraki MR36 Cloud Managed AP", "MR36"),
            ("Cumulus Linux version 5.5.0 running on Mellanox MSN2010", "MSN2010"),
            ("Arista Networks EOS version 4.30.4M running on an Arista Networks DCS-7050SX3-48YC8", "DCS-7050SX3-48YC8"),
            ("UBNT-USL8L", "UBNT-USL8L"),
            ("Ubiquiti EdgeRouter 4 v2.0.9", "EdgeRouter 4"),
            // In brackets, where these two systems always write it.
            ("ExtremeXOS (X440G2-24p-10G4) version 31.7.1.4 31.7.1.4 by release-manager on Tue Apr 4 08:12:11 EDT 2023", "X440G2-24p-10G4"),
            ("ArubaOS (MODEL: 7030), Version 8.10.0.10", "7030"),
            // A product code with no number, and a board by its own name.
            ("UAP-AC-Lite", "UAP-AC-Lite"),
            ("UAP-AC-Lite, 6.5.28.14491", "UAP-AC-Lite"),
            ("UAP-AC-LR", "UAP-AC-LR"),
            ("MikroTik RouterOS 7.14.3 (stable) hEX PoE lite", "hEX PoE lite"),
            ("MikroTik RouterOS 7.14.3 (stable) hAP ac^2", "hAP ac^2"),
            ("hEX PoE lite", "hEX PoE lite"),
            ("hAP ac^2", "hAP ac^2"),
            ("MikroTik RouterOS 6.48.6 (long-term) RBcAPGi-5acD2nD", "RBcAPGi-5acD2nD"),
        ] {
            assert_eq!(model_named(text).as_deref(), Some(model), "{text}");
            // Read again, a model is still itself.
            assert_eq!(model_named(model).as_deref(), Some(model), "{model}");
        }
    }

    #[test]
    fn a_description_that_names_no_model_gives_none() {
        for text in [
            "",
            "Cisco",
            "HPE",
            "MikroTik",
            "Cumulus Linux",
            "Cumulus Linux version 4.4.0 running on Simulated x86",
            "HPE Comware Platform Software, Software Version 7.1.070, Release 6710",
            "Cisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_LITE_IOSXE)",
            "Debian GNU/Linux 12 (bookworm) Linux 6.1.0-18-amd64 #1 SMP PREEMPT_DYNAMIC Debian 6.1.76-1 x86_64",
            "SONiC Software Version: SONiC.202311 (simulated)",
            "VyOS 1.4.0",
            "24-Port 10/100 PoE Managed Switch",
            "Smart managed switch, LLDP only",
            "Switch 2",
            "MikroTik RouterOS 7.14.3 (stable)",
            "ArubaOS-CX",
            "NX-OS",
            "Cisco IOS-XE",
        ] {
            assert_eq!(model_named(text), None, "{text}");
        }
    }
}
