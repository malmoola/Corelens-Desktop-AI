//! `resources/hosts.json` is the list of every host the application can
//! contact. These tests hold it to the source: a host written into the code
//! that the list does not class fails here until it is classed, and an entry
//! naming a host the code no longer mentions fails as stale.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

/// Where host names are looked for: the application's own source, its
/// configuration and the data it ships. Captured device output (`fixtures`)
/// and vendored code are not the application's.
const ROOTS: &[&str] = &[
    "src",
    "src-tauri/src",
    "isolation",
    "sidecar/corelens_sidecar",
    "resources/diagnose",
    "resources/catalog",
];
const SKIPPED_DIRS: &[&str] = &["fixtures", "node_modules", "target", "__pycache__", ".venv"];
const EXTENSIONS: &[&str] = &["rs", "ts", "tsx", "js", "mjs", "py", "json", "yaml", "yml"];
const CLASSES: &[&str] = &["fixed", "runtime", "ignore"];
/// The repository the source is kept in, which the public cannot open.
const PRIVATE_SOURCE: &str = "malmoola/Corelens-Desktop-AI";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace")
        .to_path_buf()
}

fn list() -> Value {
    let text = read(&root().join("resources/hosts.json")).expect("resources/hosts.json");
    serde_json::from_str(&text).expect("resources/hosts.json is JSON")
}

/// A file's text read the same on every system: a Windows checkout may end
/// its lines with CR LF.
fn read(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path).map(|t| t.replace("\r\n", "\n"))
}

/// A path under the workspace as the list writes it: relative, with forward
/// slashes, however the system writes it.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn entries<'a>(list: &'a Value, class: &str) -> &'a [Value] {
    list[class]
        .as_array()
        .unwrap_or_else(|| panic!("hosts.json has no `{class}` list"))
}

fn hosts(entry: &Value) -> Vec<String> {
    entry["hosts"]
        .as_array()
        .expect("every entry has `hosts`")
        .iter()
        .map(|h| h.as_str().expect("a host is a string").to_string())
        .collect()
}

/// A host against one entry of the list: the name itself, `*.domain` for
/// any name under that domain (not the domain itself), or `a.b.c.*` for any
/// address that begins so.
fn matches(pattern: &str, host: &str) -> bool {
    if let Some(domain) = pattern.strip_prefix('*') {
        host.len() > domain.len() && host.ends_with(domain)
    } else if let Some(prefix) = pattern.strip_suffix('*') {
        host.starts_with(prefix)
    } else {
        pattern == host
    }
}

/// The class and the entry that account for a host, the classes tried in
/// order.
fn classify<'a>(list: &'a Value, host: &str) -> Option<(&'static str, &'a Value)> {
    CLASSES.iter().find_map(|&class| {
        entries(list, class)
            .iter()
            .find(|e| hosts(e).iter().any(|p| matches(p, host)))
            .map(|e| (class, e))
    })
}

struct Scanner {
    address: Regex,
    name: Regex,
}

impl Scanner {
    fn new() -> Self {
        Scanner {
            // An address: scheme, any user part (which is not the host), the host.
            address: Regex::new(r#"(?i)\b(?:https?|wss?)://(?:[^\s/@"'`<>\\]*@)?(\[[0-9a-f:.]+\]|[a-z0-9][a-z0-9.-]*)"#).unwrap(),
            // A quoted name ending in a top-level domain the code is likely to
            // write, followed by the end of the string, a path or a port.
            name: Regex::new(
                r#"(?i)["'`]((?:[a-z0-9-]+\.)+(?:com|net|org|io|ai|co|dev|cloud|ca|cn|us|gov|edu|info|biz|local|localhost|test|invalid|example))["'`/:]"#,
            )
            .unwrap(),
        }
    }

    /// Every host a text names, lower-cased, with its line.
    fn scan(&self, text: &str, names_too: bool) -> Vec<(String, usize)> {
        let mut found = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let mut take = |raw: &str| {
                let host = raw
                    .trim_end_matches('.')
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .to_ascii_lowercase();
                if !host.is_empty() {
                    found.push((host, n + 1));
                }
            };
            for c in self.address.captures_iter(line) {
                take(&c[1]);
            }
            if names_too {
                for c in self.name.captures_iter(line) {
                    take(&c[1]);
                }
            }
        }
        found
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_str()) {
                walk(&path, out);
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e))
        {
            out.push(path);
        }
    }
}

fn scanned_files() -> Vec<PathBuf> {
    let root = root();
    let mut files = Vec::new();
    for r in ROOTS {
        assert!(root.join(r).is_dir(), "{r} is gone; the scan would miss it");
        walk(&root.join(r), &mut files);
    }
    for crate_dir in std::fs::read_dir(root.join("crates"))
        .expect("crates/")
        .flatten()
    {
        walk(&crate_dir.path().join("src"), &mut files);
    }
    for f in std::fs::read_dir(root.join("src-tauri"))
        .expect("src-tauri/")
        .flatten()
    {
        let name = f.file_name().to_string_lossy().to_string();
        if name.starts_with("tauri.") && name.ends_with(".json") {
            files.push(f.path());
        }
    }
    files.sort();
    files
}

/// Every host the source names, each with where it was first seen.
fn hosts_in_source(list: &Value) -> BTreeMap<String, Vec<String>> {
    let root = root();
    let not_for_names: Vec<String> = list["namesNotScanned"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|e| e["file"].as_str().expect("a file").replace('\\', "/"))
                .collect()
        })
        .unwrap_or_default();
    let scanner = Scanner::new();
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in scanned_files() {
        let Ok(text) = read(&file) else { continue };
        let rel = relative(&root, &file);
        for (host, line) in scanner.scan(&text, !not_for_names.contains(&rel)) {
            seen.entry(host).or_default().push(format!("{rel}:{line}"));
        }
    }
    seen
}

#[test]
fn every_host_the_source_names_is_classed() {
    let list = list();
    let seen = hosts_in_source(&list);
    assert!(
        seen.contains_key("updates.ritajit.com") && seen.contains_key("api.anthropic.com"),
        "the scan found too little to be scanning: {:?}",
        seen.keys().collect::<Vec<_>>()
    );
    let unclassed: Vec<String> = seen
        .iter()
        .filter(|(h, _)| classify(&list, h).is_none())
        .map(|(h, at)| format!("{h} (at {})", at.join(", ")))
        .collect();
    assert!(
        unclassed.is_empty(),
        "hosts in the source that resources/hosts.json does not class; add each to `fixed`, `runtime` or `ignore` with what it is and when it is contacted:\n  {}",
        unclassed.join("\n  ")
    );
}

#[test]
fn a_new_hard_coded_host_is_caught() {
    let list = list();
    let scanner = Scanner::new();
    for snippet in [
        r#"let url = "https://collector.newvendor.com/v1/events";"#,
        r#"const HOST: &str = "collector.newvendor.com";"#,
        "fetch(`wss://someone@collector.newvendor.com:8443/stream`)",
    ] {
        let found = scanner.scan(snippet, true);
        assert_eq!(
            found,
            vec![("collector.newvendor.com".to_string(), 1)],
            "{snippet}"
        );
        assert!(classify(&list, &found[0].0).is_none(), "{snippet}");
    }
    // A host one class names, and a name that only begins or ends like it.
    assert_eq!(
        classify(&list, "updates.ritajit.com").map(|(c, _)| c),
        Some("fixed")
    );
    assert_eq!(
        classify(&list, "objects.githubusercontent.com").map(|(c, _)| c),
        Some("fixed")
    );
    assert_eq!(
        classify(&list, "myorg-myaccount.snowflakecomputing.com").map(|(c, _)| c),
        Some("runtime")
    );
    assert_eq!(
        classify(&list, "n392.meraki.com").map(|(c, _)| c),
        Some("runtime")
    );
    for elsewhere in [
        "updates.ritajit.com.attacker.net",
        "githubusercontent.com",
        "snowflakecomputing.com",
        "evilmeraki.com",
        "192.0.20.1",
    ] {
        assert!(
            classify(&list, elsewhere).is_none(),
            "{elsewhere} was classed"
        );
    }
}

#[test]
fn no_entry_is_stale() {
    let list = list();
    let seen = hosts_in_source(&list);
    let root = root();
    let mut stale = Vec::new();
    for class in ["fixed", "ignore"] {
        for entry in entries(&list, class) {
            for host in hosts(entry) {
                if !host.contains('*') && !seen.contains_key(&host) {
                    stale.push(format!("{class}: {host}"));
                }
            }
        }
    }
    assert!(stale.is_empty(), "entries naming a host the source no longer mentions; remove them or say where it went:\n  {}", stale.join("\n  "));
    // A fixed host is where the list says it is.
    for entry in entries(&list, "fixed") {
        let files = entry["files"]
            .as_array()
            .expect("a fixed entry names its files");
        assert!(!files.is_empty(), "{entry}");
        for file in files {
            let file = file.as_str().unwrap();
            let text = read(&root.join(file)).unwrap_or_else(|_| panic!("{file} is gone"));
            let text = text.to_ascii_lowercase();
            assert!(
                hosts(entry)
                    .iter()
                    .any(|h| text.contains(h.trim_start_matches("*."))),
                "{file} names none of {:?}",
                hosts(entry)
            );
        }
    }
    for e in list["namesNotScanned"].as_array().expect("namesNotScanned") {
        let file = e["file"].as_str().unwrap();
        assert!(root.join(file).is_file(), "{file} is gone");
        assert!(!e["why"].as_str().unwrap_or("").is_empty(), "{file}: why");
    }
}

#[test]
fn the_list_explains_itself() {
    let list = list();
    let about = list["about"].as_str().expect("about");
    assert!(
        about.contains("described, not enumerated"),
        "the list says that hosts built at run time are described, not listed"
    );
    let mut all = BTreeMap::new();
    for class in CLASSES {
        for entry in entries(&list, class) {
            let said: &[&str] = if *class == "ignore" {
                &["why"]
            } else {
                &["what", "when"]
            };
            for key in said {
                assert!(
                    entry[*key].as_str().is_some_and(|s| !s.trim().is_empty()),
                    "{class} entry {entry} has no `{key}`"
                );
            }
            let hosts = hosts(entry);
            assert!(
                !hosts.is_empty() || *class == "runtime",
                "{class} entry {entry} names no host"
            );
            for host in hosts {
                assert_eq!(
                    host,
                    host.to_ascii_lowercase(),
                    "{host}: names are compared in lower case"
                );
                assert!(
                    host.matches('*').count() <= 1
                        && (!host.contains('*') || host.starts_with("*.") || host.ends_with(".*")),
                    "{host}: `*.domain` or `a.b.*` only"
                );
                assert!(
                    all.insert(host.clone(), *class).is_none(),
                    "{host} is listed twice"
                );
            }
        }
    }
    let text = read(&root().join("resources/hosts.json")).unwrap();
    assert!(
        !text.contains(PRIVATE_SOURCE),
        "the list names the private repository"
    );
}

/// A Windows checkout may end lines with CR LF and writes paths with
/// backslashes: the scan finds the same hosts on the same lines, and names
/// the same file, as on any other system.
#[test]
fn a_cr_lf_checkout_is_scanned_the_same() {
    let lf = "const A: &str = \"https://collector.newvendor.com/v1\";\nlet b = 1;\nlet c = \"other.example.org\";\n";
    let crlf = lf.replace('\n', "\r\n");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("crlf.rs");
    std::fs::write(&file, &crlf).unwrap();
    let read_back = read(&file).unwrap();
    assert_eq!(read_back, lf);
    let scanner = Scanner::new();
    let want = vec![
        ("collector.newvendor.com".to_string(), 1),
        ("other.example.org".to_string(), 3),
    ];
    assert_eq!(scanner.scan(&read_back, true), want);
    assert_eq!(scanner.scan(&crlf, true), want);
    let root = Path::new("/workspace");
    assert_eq!(
        relative(root, &root.join(r"src-tauri\src\updater.rs")),
        "src-tauri/src/updater.rs"
    );
    assert_eq!(
        relative(root, &root.join("src-tauri/src/updater.rs")),
        "src-tauri/src/updater.rs"
    );
}

/// The syslog server a project's ledger is forwarded to is a host the
/// person names, not one written into the application: it is described
/// among the hosts built at run time, by the file that contacts it.
#[test]
fn the_syslog_server_is_a_host_the_person_names() {
    let list = list();
    let entry = entries(&list, "runtime")
        .iter()
        .find(|e| e["what"].as_str().is_some_and(|w| w.contains("syslog")))
        .expect("a runtime entry describes the syslog server ledger records are forwarded to");
    assert!(
        hosts(entry).is_empty(),
        "the person names it; no host is listed: {entry}"
    );
    assert!(
        entry["when"].as_str().unwrap().contains("off by default"),
        "{entry}"
    );
    let files = entry["files"]
        .as_array()
        .expect("the entry names the file that contacts it");
    for f in files {
        let text = read(&root().join(f.as_str().unwrap())).expect("the file is there");
        assert!(
            text.contains("RFC 5424") && text.contains("Off by default"),
            "{f}"
        );
    }
    assert!(
        entries(&list, "fixed")
            .iter()
            .all(|e| !e["what"].as_str().unwrap_or("").contains("syslog")),
        "no syslog server is written into the application"
    );
}
