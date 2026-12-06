//! Every `json` and `xml` step of every catalog, read in Rust with no
//! sidecar, gives the rows the sidecar gives for the same reply: the same
//! status, the same decoded rows (and so the same table rows), and the
//! same error, word for word. Each step is
//! read on its simulated networks' replies (scenario replies included)
//! where there are any, and on a set of edge-case replies that every step
//! is read on too, since how a reply is decoded depends only on the parser.
//!
//! Needs the development sidecar (`sidecar/.venv`, see sidecar/README.md)
//! or `CORELENS_SIDECAR_PYTHON`; without either the test says so and
//! passes, because `cargo test` must run on a machine with no Python.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use corelens_catalog::{load_dir, Catalog, Command};
use corelens_collect::reply::{outcome_from_reply, refused, step_of};
use corelens_collect::run::{CommandOutcome, RunOptions};
use corelens_collect::sidecar::{Sidecar, SidecarLocation};
use corelens_collect::tables::{rows_for_step, rows_of};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dev_sidecar() -> Option<SidecarLocation> {
    let templates = repo().join("resources/templates/ntc");
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo().join("sidecar"));
        return Some(SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates,
        });
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    venv.exists().then(|| SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates,
    })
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

/// What a live run keeps of the sidecar's answer to one reply.
async fn through_the_sidecar(
    sidecar: &mut Sidecar,
    catalog: &Catalog,
    c: &Command,
    raw: &str,
) -> CommandOutcome {
    let reply = sidecar
        .parse(&catalog.os, &c.cmd, &c.parser, &c.also, raw)
        .await
        .unwrap_or_else(|e| {
            panic!(
                "{} `{}`: the sidecar did not answer: {e}",
                catalog.os, c.cmd
            )
        });
    reply.into()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_json_and_xml_step_gives_the_sidecar_s_rows() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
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
    // Every catalog's json and xml steps, live checks included; a catalog
    // that loses them all would make this test prove nothing.
    assert!(steps.len() >= 150, "{} json and xml steps", steps.len());
    assert!(
        steps.iter().any(|(_, c)| c.parser == "json")
            && steps.iter().any(|(_, c)| c.parser == "xml")
    );

    let Some(location) = dev_sidecar() else {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    };
    let mut sidecar = Sidecar::spawn(&location)
        .await
        .expect("the sidecar starts from the venv");
    let simulated = simulated_replies();
    let edges = edge_replies();
    let options = RunOptions::default();
    let mut with_own_replies = BTreeSet::new();
    let mut compared = 0usize;
    let mut differences = Vec::new();
    for (catalog, c) in &steps {
        let step = step_of(c);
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
        if !own.is_empty() {
            with_own_replies.insert((catalog.os.clone(), c.id.clone()));
        }
        let replies = own
            .iter()
            .map(|p| (p.display().to_string(), std::fs::read_to_string(p).unwrap()))
            .chain(
                edges
                    .iter()
                    .enumerate()
                    .map(|(i, r)| (format!("edge reply {i}"), r.clone())),
            );
        for (name, raw) in replies {
            compared += 1;
            let rust = outcome_from_reply(&step, &raw, catalog, &options);
            if refused(catalog, &raw) {
                // The sidecar sees the refusal marker before any parser
                // does and answers `unsupported`; so does the Rust read.
                assert_eq!(
                    rust.status, "unsupported",
                    "{} `{}` on {name}",
                    catalog.os, c.cmd
                );
                continue;
            }
            let sidecar_outcome = through_the_sidecar(&mut sidecar, catalog, c, &raw).await;
            if rust.status != sidecar_outcome.status
                || rust.rows != sidecar_outcome.rows
                || rust.raw != sidecar_outcome.raw
                || rust.error != sidecar_outcome.error
            {
                differences.push(format!(
                    "{} `{}` ({}) on {name}: rust {} {:?} {:?} / sidecar {} {:?} {:?}",
                    catalog.os,
                    c.cmd,
                    c.parser,
                    rust.status,
                    rust.rows,
                    rust.error,
                    sidecar_outcome.status,
                    sidecar_outcome.rows,
                    sidecar_outcome.error
                ));
                continue;
            }
            if rust.status == "ok" {
                let ours = rows_for_step(&step, &rows_of(&step.parser, &rust));
                let theirs = rows_for_step(&step, &rows_of(&step.parser, &sidecar_outcome));
                if ours != theirs {
                    differences.push(format!(
                        "{} `{}` on {name}: table rows differ",
                        catalog.os, c.cmd
                    ));
                }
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
    sidecar.quit().await;
    assert!(
        differences.is_empty(),
        "{} of {compared} replies read differently:\n{}",
        differences.len(),
        differences.join("\n")
    );
    eprintln!("{} json and xml steps, {} of them on their own simulated replies, {compared} replies compared", steps.len(), with_own_replies.len());
    // The simulated networks answer NX-OS's JSON and Junos's XML; losing
    // those replies would leave only the edge cases.
    for os in ["cisco_nxos", "juniper_junos"] {
        assert!(
            with_own_replies.iter().any(|(o, _)| o == os),
            "no simulated {os} reply was read"
        );
    }
}

/// The sidecar removes nothing from a structured reply: secrets are
/// scrubbed by the collector from the reply it keeps, after either reader.
/// A reply read in Rust is therefore the sidecar's to the byte, rows and
/// all, and the kept reply scrubbed from it loses the same secret.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_secret_in_a_structured_reply_is_scrubbed_as_after_the_sidecar() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let cases = [
        ("juniper_junos", "show interfaces terse", "<rpc-reply><interface-information><physical-interface><name>ge-0/0/0</name>\n<authentication-key>not-a-real-xml-secret</authentication-key>\n</physical-interface></interface-information></rpc-reply>\n", "not-a-real-xml-secret"),
        ("cisco_nxos", "show interface description", "{\n  \"note\": \"ppp chap password 0 not-a-real-json-secret\",\n  \"TABLE_interface\": {\"ROW_interface\": [{\"interface\": \"Eth1/1\", \"desc\": \"uplink\"}]}\n}\n", "not-a-real-json-secret"),
    ];
    let mut rust_kept = Vec::new();
    for (os, cmd, raw, secret) in cases {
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
        rust_kept.push((catalog, c, raw, rust, kept));
    }
    let Some(location) = dev_sidecar() else {
        eprintln!("skipped the sidecar's half: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    };
    let mut sidecar = Sidecar::spawn(&location)
        .await
        .expect("the sidecar starts from the venv");
    for (catalog, c, raw, rust, kept) in rust_kept {
        let theirs = through_the_sidecar(&mut sidecar, catalog, c, raw).await;
        assert_eq!(
            (&theirs.status, &theirs.rows, &theirs.raw),
            (&rust.status, &rust.rows, &rust.raw),
            "{} `{}`",
            catalog.os,
            c.cmd
        );
        assert_eq!(corelens_collect::scrub::scrub(&theirs.raw), kept);
    }
    sidecar.quit().await;
}
