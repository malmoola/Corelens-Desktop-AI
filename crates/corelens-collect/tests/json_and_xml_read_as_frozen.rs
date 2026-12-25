//! Every `json` and `xml` step of every catalog reads a reply as the
//! Python reader read it: the same status, the same decoded rows (and so
//! the same table rows), and the same error, word for word. Each step is
//! read on its simulated networks' replies (scenario replies included)
//! where there are any, and on a set of edge-case replies that every step
//! is read on too, since how a reply is decoded depends only on the parser.
//!
//! The Python reader shipped until version 2.31.0 and is gone. What it
//! answered for each of these replies was written down while it still ran
//! (`tests/frozen/json-and-xml.jsonl`: per parser and reply, the status,
//! the error, and how many rows with a digest of them), and that is what
//! the Rust reader is held to. A reply added since has no answer there:
//! it is read and its outcome checked for shape only, and the test says
//! how many such there were. An edge-case reply must have one, and every
//! answer written down must still be met by a reply, so the file cannot
//! go stale in silence.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use corelens_catalog::{load_dir, Catalog, Command};
use corelens_collect::reply::{outcome_from_reply, refused, step_of};
use corelens_collect::run::{CommandOutcome, RunOptions};
use corelens_collect::tables::{rows_for_step, rows_of};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A command as a reply file is named: lowercase letters, digits and dots,
/// anything else one hyphen.
fn slug(command: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in command.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '.' {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

fn structured_suffix(catalog: &Catalog) -> String {
    catalog
        .session
        .rest
        .get("structured")
        .and_then(|s| s.get("suffix"))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string()
}

fn txt_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            txt_files(&p, out);
        } else if p.extension().and_then(|x| x.to_str()) == Some("txt") {
            out.push(p);
        }
    }
}

/// Every simulated reply, as (catalog os, reply slug) → files. A file
/// belongs to the device whose folder holds it, in the network itself or
/// under one of its scenarios.
fn simulated_replies() -> BTreeMap<(String, String), Vec<PathBuf>> {
    let mut out: BTreeMap<(String, String), Vec<PathBuf>> = BTreeMap::new();
    let networks = repo().join("crates/corelens-sim/networks");
    for net in std::fs::read_dir(&networks)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("network.yaml").exists())
    {
        let spec: serde_yaml_ng::Value =
            serde_yaml_ng::from_str(&std::fs::read_to_string(net.join("network.yaml")).unwrap())
                .unwrap();
        let mut os_of: BTreeMap<String, String> = BTreeMap::new();
        for d in spec["devices"].as_sequence().unwrap() {
            let name = d["name"].as_str().unwrap();
            let dir = d
                .get("dir")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| name.to_lowercase());
            let platform = d["platform"].as_str().unwrap();
            let os = if platform == "junos" {
                "juniper_junos"
            } else {
                platform
            };
            os_of.insert(dir.to_lowercase(), os.to_string());
        }
        let mut files = Vec::new();
        txt_files(&net, &mut files);
        for f in files {
            let Some(os) = f
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| os_of.get(&n.to_string_lossy().to_lowercase()))
            else {
                continue;
            };
            let stem = f.file_stem().unwrap().to_string_lossy().to_string();
            let stem = match stem.split_once('-') {
                Some((n, rest)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => {
                    rest.to_string()
                }
                _ => stem,
            };
            out.entry((os.clone(), slug(&stem))).or_default().push(f);
        }
    }
    out
}

/// Replies every json and xml step is read on: nothing, blank lines,
/// whitespace JSON does not allow, every kind of JSON value, numbers at
/// their edges, a list that is not all objects, broken JSON, text that is
/// not JSON, a byte-order mark, XML in a few shapes, and the JSON Python
/// reads that cannot be carried back as JSON (NaN and Infinity, numbers
/// past a double, unpaired surrogate escapes, nesting past the limit).
fn edge_replies() -> Vec<String> {
    [
        "",
        "  \n",
        "\r\n\t \r\n",
        "\u{1c}\u{1d}\u{1e}\u{1f}",
        "\u{1f}\n",
        "\u{a0}\u{2003}\n",
        "\u{85}",
        // Every character Python's `str.strip` removes.
        "\t\n\u{b}\u{c}\r\u{1c}\u{1d}\u{1e}\u{1f} \u{85}\u{a0}\u{1680}\u{2000}\u{2001}\u{2002}\u{2003}\u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}",
        "\u{200b}\u{180e}",
        "\u{feff}{}",
        "\u{1c}{\"a\": 1}\u{1f}",
        "{\"a\": 1}\u{a0}",
        "{}",
        "[]",
        "  [ ]  ",
        "[{}]",
        "[{\"a\": 1}, {\"b\": [1, 2, {\"c\": null}]}]",
        "[{\"a\": 1}, 2]",
        "[1, 2, 3]",
        "[[{\"a\": 1}]]",
        "\"just text\"",
        "42",
        "-0",
        "[-0, 0, -0.0, 0.0, -0e1, -0E+2, 10, -10]",
        "{\"n\": -0, \"m\": [-0], \"s\": \"-0\", \"e\": \"a\\\"-0\"}",
        "[1-0]",
        "[1,-0,\n-0\t,-01]",
        "{\"a\":-0,\"b\":1e-0,\"c\":2E-01,\"d\":[-0]}",
        "-0 -0",
        "\"-0\"-0",
        "1.5e3",
        "true",
        "false",
        "null",
        "{\"a\": {\"b\": null, \"c\": [true, false]}}",
        "{\"a\": 1, \"a\": 2}",
        "{\"b\": 1, \"a\": 2, \"c\": {\"z\": 0, \"y\": 1}}",
        "{\"k\": \"caf\\u00e9 \\ud83d\\ude00 \\n\\t\\\"\\\\\\/\"}",
        "{\"k\": \"café ✓ 漢字\"}",
        "{\"big\": 123456789012345678901234567890, \"neg\": -123456789012345678901234567890}",
        "{\"u\": 18446744073709551615, \"i\": -9223372036854775808, \"over\": 18446744073709551616}",
        "{\"f\": 0.1, \"g\": 1E2, \"h\": 2.5e-3, \"i\": 1.7976931348623157e308, \"j\": 5e-324}",
        "{\"a\": 1} trailing",
        "{\"a\": 1}{\"b\": 2}",
        "{\"a\":",
        "{'a': 1}",
        "{\"a\": 1,}",
        "[1, 2,]",
        "{\"t\": \"tab\there\"}",
        "01",
        "+1",
        ".5",
        "% Invalid command at '^' marker.",
        "show interface brief\n{\"x\": 1}",
        "\r\n{\"TABLE_interface\": {\"ROW_interface\": [{\"interface\": \"Eth1/1\", \"state\": \"up\"}]}}\r\n",
        "<rpc-reply><interface-information><physical-interface><name>ge-0/0/0</name></physical-interface></interface-information></rpc-reply>",
        "<?xml version=\"1.0\"?>\n<a>&amp;&lt;</a>\n",
        "<a><b>unclosed</a>",
        "not markup at all\n",
        // What Python's json module reads and the collector cannot carry:
        // both readers answer `parse_error`.
        "NaN",
        "Infinity",
        "-Infinity",
        "[{\"a\":1},{\"b\":Infinity}]",
        "{\"x\": NaN}",
        "{\"x\": 1e400}",
        "-1e400",
        "[1.8e308]",
        "{\"s\": \"\\ud800\"}",
        "{\"\\udc00\": 1}",
        "[\"a\\ud83d\"]",
        "[1.7976931348623157e308, 5e-324, 1e-400]",
    ]
    .iter()
    .map(|s| s.to_string())
    .chain([
        "1".repeat(300),
        "1".repeat(400),
        format!("-{}", "1".repeat(5000)),
        // Nesting at the limit both readers share, and past it.
        nested(100),
        format!("[{{\"a\": {}}}]", nested(98)),
        nested(101),
        format!("[{{\"a\":1}},{{\"b\": {}}}]", nested(99)),
        format!("{{\"x\": {}}}", nested(100)),
        format!("{{\"x\": {}}}", nested(129)),
        nested(127),
        nested(128),
        nested(200),
        nested(5000),
    ])
    .collect()
}

fn nested(depth: usize) -> String {
    format!("{}{}", "[".repeat(depth), "]".repeat(depth))
}

fn json_or_xml(c: &Command) -> bool {
    c.parser == "json" || c.parser == "xml"
}

/// The first eight bytes of a text's SHA-256, in hex: enough to tell one
/// reply, or one set of rows, from another.
fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A value as one text, the same for any two values that compare equal:
/// an object's keys in order, and a zero written one way whatever its sign.
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        Value::Number(n) if n.is_f64() && n.as_f64() == Some(0.0) => out.push_str("0.0"),
        other => out.push_str(&other.to_string()),
    }
}

/// What a reader made of one reply, as it is written down: the status, the
/// error, how many rows, and a digest of them (none for no rows).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Answer {
    status: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    rows: usize,
    #[serde(default)]
    digest: String,
}

impl Answer {
    fn of(outcome: &CommandOutcome) -> Answer {
        let mut text = String::new();
        for row in &outcome.rows {
            canonical(row, &mut text);
            text.push('\n');
        }
        Answer {
            status: outcome.status.clone(),
            error: outcome.error.clone(),
            rows: outcome.rows.len(),
            digest: if outcome.rows.is_empty() {
                String::new()
            } else {
                digest(&text)
            },
        }
    }
}

/// One line of `tests/frozen/json-and-xml.jsonl`: the Python reader's
/// answer to one reply under one parser.
#[derive(Debug, Clone, Deserialize)]
struct Frozen {
    parser: String,
    /// Where the reply is from: its file, or its place among the edge cases.
    reply: String,
    /// The digest of the reply's text, which is what finds the line.
    raw: String,
    #[serde(flatten)]
    answer: Answer,
    /// The rows themselves where they are few, to read beside a difference.
    /// Never compared: the digest is.
    #[serde(default)]
    shown: Option<Vec<Value>>,
}

fn frozen_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/frozen/json-and-xml.jsonl")
}

/// The answers written down, by parser and the digest of the reply.
fn frozen() -> BTreeMap<(String, String), Frozen> {
    let text = std::fs::read_to_string(frozen_file()).expect("tests/frozen/json-and-xml.jsonl");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Frozen = serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"));
            ((f.parser.clone(), f.raw.clone()), f)
        })
        .collect()
}

/// A reply file as the frozen answers name it: its path in the repository.
fn named(path: &Path) -> String {
    path.strip_prefix(repo())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// One reply a step is read on.
struct ReplyRead {
    name: String,
    raw: String,
    /// One of the edge cases, which every step is read on.
    edge: bool,
}

/// The replies `c` is read on: its own simulated replies, the reply with a
/// secret that answers it if there is one, then every edge case.
fn replies_for(
    catalog: &Catalog,
    c: &Command,
    simulated: &BTreeMap<(String, String), Vec<PathBuf>>,
    edges: &[String],
) -> (Vec<ReplyRead>, bool) {
    let suffix = structured_suffix(catalog);
    let mut own: Vec<PathBuf> = Vec::new();
    for s in BTreeSet::from([slug(&format!("{}{}", c.cmd, suffix)), slug(&c.cmd)]) {
        own.extend(
            simulated
                .get(&(catalog.os.clone(), s))
                .cloned()
                .unwrap_or_default(),
        );
    }
    let has_own = !own.is_empty();
    let replies = own
        .iter()
        .map(|p| ReplyRead {
            name: named(p),
            raw: std::fs::read_to_string(p).unwrap(),
            edge: false,
        })
        .chain(
            WITH_A_SECRET
                .iter()
                .filter(|(os, cmd, _, _)| *os == catalog.os && *cmd == c.cmd)
                .map(|(os, cmd, raw, _)| ReplyRead {
                    name: format!("{os} `{cmd}` with a secret"),
                    raw: raw.to_string(),
                    edge: false,
                }),
        )
        .chain(edges.iter().enumerate().map(|(i, r)| ReplyRead {
            name: format!("edge reply {i}"),
            raw: r.clone(),
            edge: true,
        }))
        .collect();
    (replies, has_own)
}

/// Every catalog's json and xml steps, live checks included.
fn structured_steps(catalogs: &[Catalog]) -> Vec<(&Catalog, &Command)> {
    let steps: Vec<(&Catalog, &Command)> = catalogs
        .iter()
        .flat_map(|cat| {
            cat.commands
                .iter()
                .chain(&cat.live_path)
                .filter(|c| json_or_xml(c))
                .map(move |c| (cat, c))
        })
        .collect();
    // A catalog that loses them all would make this test prove nothing.
    assert!(steps.len() >= 141, "{} json and xml steps", steps.len());
    assert!(
        steps.iter().any(|(_, c)| c.parser == "json")
            && steps.iter().any(|(_, c)| c.parser == "xml")
    );
    steps
}

#[test]
fn every_json_and_xml_step_gives_the_rows_the_python_reader_gave() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let steps = structured_steps(&catalogs);
    let frozen = frozen();
    let simulated = simulated_replies();
    let edges = edge_replies();
    // Both parsers on every edge case, at the least.
    assert!(
        frozen.len() >= 2 * edges.len(),
        "only {} answers written down",
        frozen.len()
    );
    let options = RunOptions::default();
    let mut with_own_replies = BTreeSet::new();
    let mut met = BTreeSet::new();
    let mut no_answer = BTreeSet::new();
    let (mut read, mut compared) = (0usize, 0usize);
    let mut differences = Vec::new();
    for (catalog, c) in &steps {
        let step = step_of(c);
        let (replies, has_own) = replies_for(catalog, c, &simulated, &edges);
        if has_own {
            with_own_replies.insert((catalog.os.clone(), c.id.clone()));
        }
        for ReplyRead { name, raw, edge } in replies {
            read += 1;
            let key = (c.parser.clone(), digest(&raw));
            let answer = frozen.get(&key);
            if answer.is_some() {
                met.insert(key);
            }
            let rust = outcome_from_reply(&step, &raw, catalog, &options);
            if refused(catalog, &raw) {
                // A reply holding one of the session's refusal markers is
                // `unsupported` before any parser sees it.
                assert_eq!(
                    rust.status, "unsupported",
                    "{} `{}` on {name}",
                    catalog.os, c.cmd
                );
                continue;
            }
            let here = format!("{} `{}` ({}) on {name}", catalog.os, c.cmd, c.parser);
            if rust.raw != raw {
                differences.push(format!("{here}: the reply was changed before it was read"));
                continue;
            }
            match answer {
                Some(f) => {
                    compared += 1;
                    let ours = Answer::of(&rust);
                    if ours != f.answer {
                        differences.push(format!(
                            "{here}: now {ours:?} / written down {:?}{}",
                            f.answer,
                            f.shown
                                .as_ref()
                                .map(|rows| format!(
                                    " (rows now {:?} / written down {rows:?})",
                                    rust.rows
                                ))
                                .unwrap_or_default()
                        ));
                        continue;
                    }
                }
                None if edge => {
                    differences.push(format!("{here}: no answer is written down for it"));
                    continue;
                }
                None => {
                    no_answer.insert(name.clone());
                }
            }
            if rust.status == "ok" {
                // What the tables are built from is these rows.
                let _ = rows_for_step(&step, &rows_of(&step.parser, &rust));
            } else {
                assert!(
                    rust.error
                        .as_deref()
                        .is_some_and(|e| e.starts_with(&format!("{}: ", c.parser))),
                    "{} `{}` on {name}: {:?}",
                    catalog.os,
                    c.cmd,
                    rust.error
                );
            }
        }
    }
    assert!(
        differences.is_empty(),
        "{} of {read} replies read differently:\n{}",
        differences.len(),
        differences.join("\n")
    );
    let unmet: Vec<String> = frozen
        .iter()
        .filter(|(key, _)| !met.contains(*key))
        .map(|(_, f)| format!("{} ({})", f.reply, f.parser))
        .collect();
    assert!(
        unmet.is_empty(),
        "answers written down for replies no step is read on any more (a reply changed on purpose loses its line in tests/frozen/json-and-xml.jsonl):\n{}",
        unmet.join("\n")
    );
    eprintln!(
        "{} json and xml steps, {} of them on their own simulated replies, {read} replies read, {compared} held to the answer written down, {} replies with none",
        steps.len(),
        with_own_replies.len(),
        no_answer.len()
    );
    // The simulated networks answer NX-OS's JSON and Junos's XML; losing
    // those replies would leave only the edge cases.
    for os in ["cisco_nxos", "juniper_junos"] {
        assert!(
            with_own_replies.iter().any(|(o, _)| o == os),
            "no simulated {os} reply was read"
        );
    }
}

/// The two replies that hold a secret, with the step each answers.
const WITH_A_SECRET: [(&str, &str, &str, &str); 2] = [
    ("juniper_junos", "show interfaces terse", "<rpc-reply><interface-information><physical-interface><name>ge-0/0/0</name>\n<authentication-key>not-a-real-xml-secret</authentication-key>\n</physical-interface></interface-information></rpc-reply>\n", "not-a-real-xml-secret"),
    ("cisco_nxos", "show interface description", "{\n  \"note\": \"ppp chap password 0 not-a-real-json-secret\",\n  \"TABLE_interface\": {\"ROW_interface\": [{\"interface\": \"Eth1/1\", \"desc\": \"uplink\"}]}\n}\n", "not-a-real-json-secret"),
];

/// Nothing is taken out of a structured reply before it is read: secrets
/// are scrubbed by the collector from the reply it keeps. A reply read in
/// Rust is therefore the reply to the byte, its rows are the ones the
/// Python reader gave for it, and the kept reply scrubbed from it loses
/// the secret.
#[test]
fn a_secret_in_a_structured_reply_is_scrubbed_after_it_is_read() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let frozen = frozen();
    for (os, cmd, raw, secret) in WITH_A_SECRET {
        let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
        let c = catalog.commands.iter().find(|c| c.cmd == cmd).unwrap();
        let rust = outcome_from_reply(&step_of(c), raw, catalog, &RunOptions::default());
        assert_eq!(rust.status, "ok", "{:?}", rust.error);
        assert_eq!(
            rust.raw, raw,
            "nothing is taken out before the reply is read"
        );
        let kept = corelens_collect::scrub::scrub(&rust.raw);
        assert!(!kept.contains(secret), "{kept}");
        let written = frozen
            .get(&(c.parser.clone(), digest(raw)))
            .unwrap_or_else(|| panic!("{os} `{cmd}`: no answer is written down for it"));
        assert_eq!(Answer::of(&rust), written.answer, "{os} `{cmd}`");
    }
}
