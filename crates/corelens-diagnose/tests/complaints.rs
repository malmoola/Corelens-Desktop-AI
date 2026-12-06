//! Complaints as people write them find the symptom playbook they are about
//! (`fixtures/complaints.yaml`): every simulated fault's own complaint and
//! its paraphrases, complaints of each kind no fault covers, and complaints
//! about nothing on the network, which find none.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use corelens_diagnose::symptoms::CONFIDENT;
use corelens_diagnose::Library;
use serde::Deserialize;

/// How far ahead of the next playbook the right one must be: the runner-up
/// scores at most two thirds of it.
const MARGIN: f64 = 1.5;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    format: u32,
    scenarios: Vec<ScenarioEntry>,
    general: Vec<General>,
    unrelated: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioEntry {
    scenario: String,
    playbook: String,
    paraphrases: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct General {
    complaint: String,
    playbook: String,
}

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture() -> Fixture {
    let text = std::fs::read_to_string(crate_dir().join("fixtures/complaints.yaml")).unwrap();
    let f: Fixture = serde_yaml_ng::from_str(&text).unwrap();
    assert_eq!(f.format, 1);
    f
}

/// Every simulated fault's complaint, by `<network>/<fault>`.
fn simulated_complaints() -> BTreeMap<String, String> {
    let networks = crate_dir().join("../corelens-sim/networks");
    let mut out = BTreeMap::new();
    for net in std::fs::read_dir(&networks)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.join("network.yaml").is_file())
    {
        let Ok(dir) = std::fs::read_dir(net.join("scenarios")) else {
            continue;
        };
        for f in dir
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
        {
            let v: serde_yaml_ng::Value =
                serde_yaml_ng::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
            let symptom = v
                .get("symptom")
                .and_then(|s| s.as_str())
                .unwrap_or_else(|| panic!("{} has no symptom", f.display()));
            out.insert(
                format!(
                    "{}/{}",
                    name(&net),
                    f.file_stem().unwrap().to_string_lossy()
                ),
                symptom.to_string(),
            );
        }
    }
    out
}

fn name(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().to_string()
}

/// Why this complaint does not find `want` first, confident and with the
/// margin, and chosen; none when it does.
fn misread(lib: &Library, complaint: &str, want: &str) -> Option<String> {
    let ranked = lib.symptom_matcher.rank(complaint);
    let Some(top) = ranked.first() else {
        return Some(format!("\"{complaint}\": no playbook, wanted {want}"));
    };
    let next = ranked.get(1).map(|r| r.score).unwrap_or(0.0);
    if top.playbook != want {
        return Some(format!(
            "\"{complaint}\": {} ({:.2}, {:?}) ahead of {want}",
            top.playbook, top.score, top.found
        ));
    }
    if top.score < CONFIDENT {
        return Some(format!(
            "\"{complaint}\": {want} only {:.2}, below {CONFIDENT}",
            top.score
        ));
    }
    if top.score < MARGIN * next {
        return Some(format!(
            "\"{complaint}\": {want} {:.2}, {} {next:.2} close behind",
            top.score, ranked[1].playbook
        ));
    }
    if lib
        .symptom_matcher
        .best(complaint)
        .is_none_or(|b| b.playbook != want)
    {
        return Some(format!(
            "\"{complaint}\": {want} first but not chosen (names the network: {})",
            top.on_topic
        ));
    }
    None
}

#[test]
fn every_simulated_fault_has_its_complaint_s_paraphrases() {
    let f = fixture();
    let sims = simulated_complaints();
    let listed: Vec<&String> = f.scenarios.iter().map(|s| &s.scenario).collect();
    for s in sims.keys() {
        assert!(
            listed.contains(&s),
            "fixtures/complaints.yaml has no paraphrases of {s}'s complaint"
        );
    }
    for s in &f.scenarios {
        assert!(
            sims.contains_key(&s.scenario),
            "fixtures/complaints.yaml lists {}, which no network has",
            s.scenario
        );
        assert!(
            s.paraphrases.len() >= 3,
            "{}: {} paraphrases, at least three wanted",
            s.scenario,
            s.paraphrases.len()
        );
    }
}

/// Each fault's complaint and every paraphrase of it find the fault's
/// playbook first, ahead of the next by the margin. The table printed is
/// each complaint's score, the runner-up's, and their ratio.
#[test]
fn each_simulated_complaint_and_its_paraphrases_find_its_playbook() {
    let lib = Library::load().unwrap();
    let f = fixture();
    let sims = simulated_complaints();
    let mut missed = Vec::new();
    for s in &f.scenarios {
        let Some(own) = sims.get(&s.scenario) else {
            continue;
        };
        let ranked = lib.symptom_matcher.rank(own);
        let (top, next) = (ranked.first(), ranked.get(1));
        let ratio = match (top, next) {
            (Some(t), Some(n)) => format!("{:.2}", t.score / n.score),
            _ => "-".into(),
        };
        eprintln!(
            "{:<45} {:<24} {:>6.2}  next {:<24} {:>6.2}  ratio {:>5}  {:?}",
            s.scenario,
            top.map(|r| r.playbook.as_str()).unwrap_or("-"),
            top.map(|r| r.score).unwrap_or(0.0),
            next.map(|r| r.playbook.as_str()).unwrap_or("-"),
            next.map(|r| r.score).unwrap_or(0.0),
            ratio,
            top.map(|r| r.found.clone()).unwrap_or_default(),
        );
        for complaint in std::iter::once(own).chain(&s.paraphrases) {
            missed.extend(
                misread(&lib, complaint, &s.playbook).map(|m| format!("{}: {m}", s.scenario)),
            );
        }
    }
    assert!(
        missed.is_empty(),
        "{} misread:\n{}",
        missed.len(),
        missed.join("\n")
    );
}

#[test]
fn complaints_of_every_other_kind_find_their_playbook() {
    let lib = Library::load().unwrap();
    let missed: Vec<String> = fixture()
        .general
        .iter()
        .filter_map(|g| misread(&lib, &g.complaint, &g.playbook))
        .collect();
    assert!(
        missed.is_empty(),
        "{} misread:\n{}",
        missed.len(),
        missed.join("\n")
    );
}

/// A complaint about nothing on the network finds no playbook, so the run
/// favours no cause for it.
#[test]
fn a_complaint_about_nothing_on_the_network_finds_no_playbook() {
    let lib = Library::load().unwrap();
    let found: Vec<String> = fixture()
        .unrelated
        .iter()
        .filter_map(|c| {
            lib.symptom_for(c).map(|p| {
                format!(
                    "\"{c}\": {} ({:?})",
                    p.id,
                    lib.symptom_matcher.best(c).map(|r| r.found)
                )
            })
        })
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Every playbook's own title, read as a complaint, finds it.
#[test]
fn each_playbook_s_title_finds_it() {
    let lib = Library::load().unwrap();
    let missed: Vec<String> = lib
        .symptoms
        .iter()
        .filter_map(|p| misread(&lib, &p.title, &p.id))
        .collect();
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

/// Every playbook's own words, each read alone as a complaint, rank it
/// first, ahead of the next by the margin, and choose it when they name
/// something on the network. Words that name nothing on it ("users
/// unaffected", "small is fine") only add to a complaint that does.
#[test]
fn each_playbook_s_own_words_find_it() {
    let lib = Library::load().unwrap();
    let mut missed = Vec::new();
    for p in &lib.symptoms {
        for w in &p.words {
            let ranked = lib.symptom_matcher.rank(w);
            let Some(top) = ranked.first() else {
                missed.push(format!("{}: \"{w}\" finds nothing", p.id));
                continue;
            };
            let next = ranked.get(1);
            if top.playbook != p.id || next.is_some_and(|n| top.score < MARGIN * n.score) {
                missed.push(format!(
                    "{}: \"{w}\" ranks {} {:.2} first, then {:?}",
                    p.id,
                    top.playbook,
                    top.score,
                    next.map(|n| (&n.playbook, n.score))
                ));
            } else if top.on_topic && lib.symptom_for(w).is_none_or(|b| b.id != p.id) {
                missed.push(format!(
                    "{}: \"{w}\" names the network but chooses no playbook ({:.2})",
                    p.id, top.score
                ));
            }
        }
    }
    assert!(
        missed.is_empty(),
        "{} words:\n{}",
        missed.len(),
        missed.join("\n")
    );
}
