//! The migration assistant: a firewall's policy from a collection run of
//! the open project, translated for another vendor, for the engineer to
//! review, copy and export.
//!
//! The source firewall is read from the run (`corelens_policy::model`),
//! written for the target (Cisco ASA, FortiOS, PAN-OS or Juniper SRX)
//! under the engineer's map of zones to the target's interfaces, or to its
//! zones where its rules name zones (`corelens_policy::emit`), and the text is read back and compared with
//! the source in Corelens's model (`corelens_policy::equiv`). The answer
//! holds the text, what was not translated and why, what the text
//! assumes, and where the two differ, each with the evidence handles of
//! the rows it rests on.
//!
//! Nothing here reaches a device and nothing proposes a change: the text
//! is shown, copied or exported, and says it is untested on a device. The
//! text, the not-translated report (it quotes the source's attribute
//! values as the device wrote them), the assumptions and the comparison
//! are each made safe on their own, so a part that still looks as if it
//! holds a secret is withheld and the others go out.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::State;

use corelens_policy::{compare, emit, Cite, Map, PolicySet, Reading, Target, Vendor};

use crate::cite::AtKind;
use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::mcp::redact;

/// The most zones a map may name.
const MAP_MAX: usize = 64;

/// What the text is, said wherever it is shown or exported.
pub const UNTESTED: &str = "Untested on a device. Corelens has not sent it anywhere and does not: it is for review, to copy or export.";

/// The run a translation was read from.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunSeen {
    pub id: String,
    /// When it began, which is what it is named by.
    pub started_ms: i64,
    /// `live` or `import`.
    pub source: String,
    /// What the times of its cites are.
    pub times: String,
}

/// A firewall of a run that can be translated.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceFirewall {
    pub device: String,
    pub name: String,
    pub vendor: String,
    pub os: Option<String>,
    /// The zones (or interfaces) its rules and NAT name, for the map.
    pub zones: Vec<String>,
    pub rules: usize,
    /// The targets it can be written for: `asa`, `fortios`, `panos`, `srx`.
    pub targets: Vec<String>,
}

/// A translation, as the dialog and the report show it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Migration {
    pub run: RunSeen,
    pub device: String,
    pub name: String,
    pub vendor: String,
    /// `asa`, `fortios`, `panos` or `srx`, and how it is named.
    pub target: String,
    pub target_label: String,
    pub map: BTreeMap<String, String>,
    /// Always [`UNTESTED`].
    pub untested: String,
    /// Always "Equivalent in Corelens's model, not proven on a device."
    pub statement: String,
    /// The translated configuration.
    pub text: String,
    /// Each thing not translated: `subject`, `code`, `reason`, `cites`.
    pub not_mapped: Value,
    /// Each thing the text takes as given: `text`, `cites`.
    pub assumptions: Value,
    /// The comparison in Corelens's model (`corelens_policy::Equivalence`),
    /// every cite as its evidence handle.
    pub equivalence: Value,
    /// One line per part withheld because it still looked as if it held a secret.
    pub withheld: Vec<String>,
    /// The whole of it as Markdown, with a citations section.
    pub markdown: String,
}

/// What a migration is asked for.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Ask {
    #[serde(default)]
    pub run_id: Option<String>,
    pub device: String,
    pub target: String,
    pub map: BTreeMap<String, String>,
}

// ------------------------------------------------------------ the run

fn run_of(
    state: &AppState,
    project_id: &str,
    asked: Option<&str>,
) -> Result<cdb::RunSummary, String> {
    let runs = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        cdb::list_runs(&conn, project_id).map_err(|e| e.to_string())?
    };
    match asked.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => runs
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| format!("{id} is not a collection run of the open project.")),
        None => {
            let newest = crate::collection::newest_run(state, project_id)?.ok_or("The open project has no collection run to translate a firewall from. The engineer collects first (Discover → Collect).")?;
            runs.into_iter()
                .find(|r| r.id == newest)
                .ok_or_else(|| "The newest collection run could not be read.".to_string())
        }
    }
}

fn firewalls(
    state: &AppState,
    run: &str,
) -> Result<(Vec<corelens_topology::DeviceIn>, Vec<PolicySet>), String> {
    let devices = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        cdb::topology_input(&conn, run).map_err(|e| e.to_string())?
    };
    let sets = corelens_policy::read_run(&devices)
        .into_iter()
        .filter(|s| s.vendor != Vendor::Other)
        .collect();
    Ok((devices, sets))
}

/// The zones a set's rules and NAT name, each once, in the order met.
fn zones_of(set: &PolicySet) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut put = |z: &str| {
        let z = z.trim();
        if !z.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(z)) {
            out.push(z.to_string());
        }
    };
    for z in &set.zones {
        put(&z.name);
    }
    for r in &set.rules {
        r.from.zones.iter().chain(&r.to.zones).for_each(|z| put(z));
    }
    for n in &set.nat {
        [&n.real_if, &n.mapped_if]
            .into_iter()
            .flatten()
            .filter(|z| !corelens_path::firewall::is_any(z))
            .for_each(|z| put(z));
    }
    out
}

/// Every target but the source's own vendor.
fn targets_for(vendor: Vendor) -> Vec<Target> {
    match vendor {
        Vendor::Asa => vec![Target::Fortios, Target::Panos, Target::Srx],
        Vendor::Fortios => vec![Target::Asa, Target::Panos, Target::Srx],
        Vendor::Panos => vec![Target::Asa, Target::Fortios, Target::Srx],
        Vendor::Other => Vec::new(),
    }
}

fn target_word(t: Target) -> &'static str {
    t.word()
}

fn source_of(set: &PolicySet) -> SourceFirewall {
    SourceFirewall {
        device: set.device.clone(),
        name: set.name.clone(),
        vendor: set.vendor.label().into(),
        os: set.os.clone(),
        zones: zones_of(set),
        rules: set.rules.len(),
        targets: targets_for(set.vendor)
            .into_iter()
            .map(|t| target_word(t).to_string())
            .collect(),
    }
}

/// The firewalls of a run of the open project that can be translated.
pub(crate) fn sources(
    state: &AppState,
    project_id: &str,
    run_id: Option<&str>,
) -> Result<Vec<SourceFirewall>, String> {
    let run = run_of(state, project_id, run_id)?;
    let (_, sets) = firewalls(state, &run.id)?;
    Ok(sets.iter().map(source_of).collect())
}

/// The engineer's map, held to the source's zones and to names an
/// interface or a zone can have.
fn map_of(
    asked: &BTreeMap<String, String>,
    zones: &[String],
    target: Target,
) -> Result<Map, String> {
    if asked.len() > MAP_MAX {
        return Err(format!("A map names at most {MAP_MAX} zones."));
    }
    let mut pairs = BTreeMap::new();
    for (zone, to) in asked {
        let zone = zone.trim();
        let Some(known) = zones.iter().find(|z| z.eq_ignore_ascii_case(zone)) else {
            return Err(format!(
                "The source's rules name no zone \"{zone}\". Its zones: {}.",
                zones.join(", ")
            ));
        };
        let to = to.trim();
        let ok = !to.is_empty()
            && to.len() <= 48
            && to
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._/:-".contains(c));
        if !ok {
            let what = if target.by_zone() {
                "a zone name"
            } else {
                "an interface name"
            };
            return Err(format!(
                "\"{to}\" is not {what}: up to 48 letters, digits and . _ / : -"
            ));
        }
        // A word the target reads as every zone or interface, or keeps for
        // its own, would widen each rule written for it.
        let lower = to.to_ascii_lowercase();
        if matches!(lower.as_str(), "any" | "all" | "multicast") || lower.starts_with("junos-") {
            let what = if target.by_zone() {
                "a zone"
            } else {
                "an interface"
            };
            return Err(format!("\"{to}\" is a word {} keeps for itself, not {what} of its own; name {what} for {known}.", target.label()));
        }
        pairs.insert(known.clone(), to.to_string());
    }
    Ok(Map { interfaces: pairs })
}

/// The templates a collection reads replies with.
fn engine(
    app: Option<&tauri::AppHandle>,
    templates: Option<&Path>,
) -> std::sync::Arc<corelens_catalog::textfsm::Engine> {
    let dir = templates
        .map(Path::to_path_buf)
        .or_else(|| app.and_then(|a| crate::collection::templates_dir(a).ok()))
        .or_else(|| crate::collection::repo_root().map(|r| r.join("resources/templates/ntc")))
        .unwrap_or_default();
    std::sync::Arc::new(corelens_catalog::textfsm::Engine::new(dir))
}

// ------------------------------------------------------------ cites and safety

/// Each cite in `v` (an object with `h12`) as its evidence handle with the
/// device, the command as sent and the time.
fn handles(v: &mut Value, run: &str, imported_at: Option<i64>) {
    match v {
        Value::Object(o) if o.contains_key("h12") && o.contains_key("table") => {
            match serde_json::from_value::<Cite>(v.clone()) {
                Ok(cite) => {
                    let at = imported_at.or(cite.at);
                    *v = json!({
                        "handle": cite.handle(run),
                        "device": cite.device,
                        "table": cite.table,
                        "command": cite.command.unwrap_or(cite.step),
                        "at": at,
                        "when": at.map(crate::mcp::audit_time),
                    });
                }
                // Not a cite after all: its parts may hold some.
                Err(_) => {
                    if let Value::Object(o) = v {
                        o.values_mut().for_each(|x| handles(x, run, imported_at));
                    }
                }
            }
        }
        Value::Object(o) => o.values_mut().for_each(|x| handles(x, run, imported_at)),
        Value::Array(a) => a.iter_mut().for_each(|x| handles(x, run, imported_at)),
        _ => {}
    }
}

/// A part made safe, or replaced by `empty` and the line saying why.
fn safe(
    part: &mut Value,
    label: &str,
    empty: Value,
    secrets: &redact::Secrets,
    withheld: &mut Vec<String>,
) {
    let mut one = [std::mem::take(part)];
    match crate::whatif::clean(&mut one, label, label, secrets) {
        Some(line) => {
            withheld.push(line);
            *part = empty;
        }
        None => *part = one[0].take(),
    }
}

/// `source`'s policy written for `target` under the engineer's map, read
/// back and compared, every part made safe.
pub(crate) fn translate(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    templates: Option<&Path>,
    project_id: &str,
    ask: &Ask,
) -> Result<Migration, String> {
    // Read before the database is held: it holds the database itself.
    let secrets = crate::mcp::vault_secrets(state);
    let run = run_of(state, project_id, ask.run_id.as_deref())?;
    let (devices, sets) = firewalls(state, &run.id)?;
    let want = ask.device.trim();
    let Some(set) = sets.iter().find(|s| {
        s.device == want || s.name.eq_ignore_ascii_case(want) || s.device.eq_ignore_ascii_case(want)
    }) else {
        let names: Vec<String> = sets
            .iter()
            .map(|s| format!("{} ({})", s.name, s.vendor.label()))
            .collect();
        return Err(if names.is_empty() {
            format!(
                "The collection run of {} holds no firewall policy to translate.",
                crate::mcp::audit::when(run.started_ms)
            )
        } else {
            format!(
                "The collection run of {} has no firewall \"{want}\". Its firewalls: {}.",
                crate::mcp::audit::when(run.started_ms),
                names.join(", ")
            )
        });
    };
    let Some(target) = Target::of_word(&ask.target) else {
        return Err(format!(
            "The target is asa, fortios, panos or srx, not \"{}\".",
            ask.target.trim()
        ));
    };
    if !targets_for(set.vendor).contains(&target) {
        return Err(format!(
            "{} ({}) is translated to {} only.",
            set.name,
            set.vendor.label(),
            targets_for(set.vendor)
                .iter()
                .map(|t| t.label())
                .collect::<Vec<_>>()
                .join(" or ")
        ));
    }
    let zones = zones_of(set);
    let map = map_of(&ask.map, &zones, target)?;
    let source = devices
        .iter()
        .find(|d| d.device_id == set.device)
        .ok_or("The firewall's rows could not be read.")?;
    let catalogs = crate::asbuilt::catalogs(app)?;
    let os = target.os();
    let catalog = catalogs
        .iter()
        .find(|c| c.os == os)
        .ok_or_else(|| format!("The {os} catalog is not installed."))?;
    let options = corelens_collect::run::RunOptions {
        engine: Some(engine(app, templates)),
        ..Default::default()
    };
    let report = emit(set, target, &map);
    let equivalence = compare(
        source,
        set,
        &report,
        target,
        &map,
        &Reading {
            catalog,
            options: &options,
        },
    );

    let imported_at = (run.source == "import").then_some(run.started_ms);
    let at_kind = if run.source == "import" {
        AtKind::Import
    } else {
        AtKind::Reply
    };
    let mut not_mapped = serde_json::to_value(&report.not_mapped).map_err(|e| e.to_string())?;
    let mut assumptions = serde_json::to_value(&report.assumptions).map_err(|e| e.to_string())?;
    let mut equivalence = serde_json::to_value(&equivalence).map_err(|e| e.to_string())?;
    for v in [&mut not_mapped, &mut assumptions, &mut equivalence] {
        handles(v, &run.id, imported_at);
    }
    let mut withheld = Vec::new();
    let text =
        match redact::gate_sections(&[("the translated configuration", &report.text)], &secrets)
            .pop()
        {
            Some(s) if s.withheld => {
                withheld.push(s.text);
                String::new()
            }
            Some(s) => s.text,
            None => String::new(),
        };
    safe(
        &mut not_mapped,
        "what was not translated",
        json!([]),
        &secrets,
        &mut withheld,
    );
    safe(
        &mut assumptions,
        "what the translation assumes",
        json!([]),
        &secrets,
        &mut withheld,
    );
    safe(
        &mut equivalence,
        "the comparison",
        Value::Null,
        &secrets,
        &mut withheld,
    );
    let mut m = Migration {
        run: RunSeen {
            id: run.id.clone(),
            started_ms: run.started_ms,
            source: run.source.clone(),
            times: crate::timetravel::times_of(at_kind),
        },
        device: set.device.clone(),
        name: set.name.clone(),
        vendor: set.vendor.label().into(),
        target: target_word(target).into(),
        target_label: target.label().into(),
        map: map.interfaces.clone(),
        untested: UNTESTED.into(),
        statement: corelens_policy::equiv::STATEMENT.into(),
        text,
        not_mapped,
        assumptions,
        equivalence,
        withheld,
        markdown: String::new(),
    };
    m.markdown = markdown(&m);
    let whole = serde_json::to_string(&m).map_err(|e| e.to_string())?;
    match redact::gate(&whole, &secrets) {
        Ok(safe) if safe == whole => Ok(m),
        _ => Err("The translation was withheld: after removing passwords, keys and community strings it still looked as if it held one.".into()),
    }
}

// ------------------------------------------------------------ Markdown

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// One line of Markdown: no line breaks, and nothing that opens a table cell or code.
fn md(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .replace('|', "\\|")
        .replace('`', "'")
}

/// The handles of `cites`, noted for the citations section.
fn cited(cites: &[Value], seen: &mut BTreeMap<String, (String, String, String)>) -> String {
    let mut out = Vec::new();
    for c in cites {
        let h = s(c, "handle").to_string();
        if h.is_empty() {
            continue;
        }
        seen.entry(h.clone()).or_insert_with(|| {
            (
                s(c, "device").to_string(),
                s(c, "command").to_string(),
                s(c, "when").to_string(),
            )
        });
        out.push(format!("`{h}`"));
    }
    if out.is_empty() {
        String::new()
    } else {
        format!(" ({})", out.join(", "))
    }
}

fn verdict_of(d: &Value) -> String {
    let rule = s(d, "rule");
    if rule.is_empty() {
        s(d, "verdict").to_string()
    } else {
        format!("{} by {}", s(d, "verdict"), md(rule))
    }
}

/// The migration as a Markdown report, every claim with its handles.
pub fn markdown(m: &Migration) -> String {
    let mut seen: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    let mut o = String::new();
    o.push_str(&format!(
        "# Migration: {} ({}) to {}\n\n",
        md(&m.name),
        m.vendor,
        m.target_label
    ));
    o.push_str(&format!("**{}**\n\n", m.untested));
    let how = if m.run.source == "import" {
        "imported from files"
    } else {
        "collected live"
    };
    o.push_str(&format!(
        "From the collection run of {} ({how}); times are {}. Zones mapped: {}.\n\n",
        crate::mcp::audit::when(m.run.started_ms),
        m.run.times,
        m.map
            .iter()
            .map(|(a, b)| format!("{} → {}", md(a), md(b)))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    for w in &m.withheld {
        o.push_str(&format!("> {}\n\n", md(w)));
    }
    o.push_str("## Translated configuration\n\n");
    if m.text.is_empty() {
        o.push_str("Withheld.\n\n");
    } else {
        o.push_str("```\n");
        o.push_str(&m.text);
        if !m.text.ends_with('\n') {
            o.push('\n');
        }
        o.push_str("```\n\n");
    }
    o.push_str("## Not translated\n\n");
    let gaps = m.not_mapped.as_array().map(Vec::as_slice).unwrap_or(&[]);
    if gaps.is_empty() {
        o.push_str("Nothing.\n\n");
    }
    for g in gaps {
        o.push_str(&format!(
            "- **{}** [{}]: {}{}\n",
            md(s(g, "subject")),
            md(s(g, "code")),
            md(s(g, "reason")),
            cited(arr(g, "cites"), &mut seen)
        ));
    }
    o.push_str("\n## Assumptions\n\n");
    for a in m.assumptions.as_array().map(Vec::as_slice).unwrap_or(&[]) {
        o.push_str(&format!(
            "- {}{}\n",
            md(s(a, "text")),
            cited(arr(a, "cites"), &mut seen)
        ));
    }
    o.push_str("\n## Differences in Corelens's model\n\n");
    let e = &m.equivalence;
    if e.is_null() {
        o.push_str("Withheld.\n\n");
    } else {
        let n = |k: &str| e.get(k).and_then(Value::as_u64).unwrap_or(0);
        o.push_str(&format!("{}\n\n", m.statement));
        o.push_str(&format!(
            "{} flow classes compared, at most {}{}: {} decided the same, {} differently, {} not decided on one side or both.\n\n",
            n("compared"),
            n("cap"),
            if e.get("capped").and_then(Value::as_bool).unwrap_or(false) { " (the cap was reached; some rules had classes left)" } else { "" },
            n("equal"),
            arr(e, "differences").len(),
            n("undetermined")
        ));
        for r in arr(e, "byRule") {
            let rule = r
                .get("rule")
                .and_then(Value::as_str)
                .map(md)
                .unwrap_or_else(|| "What no rule matches (the vendor's default)".into());
            o.push_str(&format!(
                "### {rule}{}\n\n",
                cited(arr(r, "cites"), &mut seen)
            ));
            for f in arr(r, "flows") {
                let d = arr(e, "differences")
                    .iter()
                    .find(|d| d.get("flow") == Some(f));
                let (src, tgt) = d
                    .map(|d| (verdict_of(&d["source"]), verdict_of(&d["target"])))
                    .unwrap_or_default();
                let port = f
                    .get("port")
                    .and_then(Value::as_u64)
                    .map(|p| format!("/{p}"))
                    .unwrap_or_default();
                o.push_str(&format!("- protocol {}{port} from {} ({}) to {} ({}): source {src}; translation {tgt}\n", f["protocol"], s(f, "src"), md(s(f, "from")), s(f, "dst"), md(s(f, "to"))));
            }
            o.push('\n');
        }
        let shadowed = arr(e, "shadowed");
        if !shadowed.is_empty() {
            o.push_str("### Source rules that never decide\n\n");
            for x in shadowed {
                o.push_str(&format!(
                    "- **{}** ({}): {}{}\n",
                    md(s(x, "rule")),
                    s(x, "kind"),
                    md(s(x, "reason")),
                    cited(arr(x, "cites"), &mut seen)
                ));
            }
            o.push('\n');
        }
        o.push_str("### NAT, compared on the policy sets\n\n");
        for x in arr(e, "nat") {
            o.push_str(&format!(
                "- **{}** ({}): {}{}\n",
                md(s(x, "subject")),
                s(x, "outcome"),
                md(s(x, "detail")),
                cited(arr(x, "cites"), &mut seen)
            ));
        }
        let not_sampled = arr(e, "notSampled");
        if !not_sampled.is_empty() {
            o.push_str("\n### Rules no class was built for\n\n");
            for x in not_sampled {
                o.push_str(&format!("- {}\n", md(x.as_str().unwrap_or(""))));
            }
        }
        let unread = arr(e, "unread");
        if !unread.is_empty() {
            o.push_str("\n### Lines of the text not read back\n\n");
            for x in unread {
                o.push_str(&format!("- {}\n", md(x.as_str().unwrap_or(""))));
            }
        }
        o.push_str("\n### What the comparison does not cover\n\n");
        for x in arr(e, "limits") {
            o.push_str(&format!("- {}\n", md(x.as_str().unwrap_or(""))));
        }
        o.push('\n');
    }
    o.push_str("## Citations\n\n| Handle | Device | Command | Time |\n|---|---|---|---|\n");
    for (h, (device, command, when)) in &seen {
        o.push_str(&format!(
            "| `{h}` | {} | {} | {} |\n",
            md(device),
            md(command),
            md(when)
        ));
    }
    o
}

// ------------------------------------------------------------ the report tool

/// Writes `text` into `dir` under a name Corelens chooses, never over another.
fn write_file(dir: &Path, run_id: &str, device: &str, text: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("The reports folder could not be made: {e}"))?;
    let safe = |x: &str| {
        x.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>()
    };
    let stamp = crate::mcp::audit::when(crate::db::now_ms())
        .replace([' ', ':'], "-")
        .trim_end_matches("-UTC")
        .to_string();
    for n in 1..1000 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = dir.join(format!(
            "migration-{}-{}-{stamp}{suffix}.md",
            safe(run_id),
            safe(device)
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(text.as_bytes())
                    .map_err(|e| format!("The report could not be written: {e}"))?;
                crate::db::owner_only(&path);
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("The report could not be written: {e}")),
        }
    }
    Err(
        "The reports folder already holds a migration report of this run for every name tried."
            .into(),
    )
}

/// `write_report` of kind `migration`: the translation written as
/// Markdown into the open project's reports folder, under a name Corelens
/// chooses, and a summary of it.
pub(crate) fn report_tool(
    host: &crate::mcp::Host<'_>,
    project: &str,
    args: &Value,
) -> Result<String, String> {
    let obj = args
        .as_object()
        .ok_or("write_report takes an object of arguments.")?;
    if let Some(k) = obj
        .keys()
        .find(|k| !matches!(k.as_str(), "kind" | "run" | "firewall" | "to" | "map"))
    {
        return Err(format!("write_report of kind migration takes run, firewall, to and map only, not {k}. Corelens chooses where the report goes (the open project's reports folder) and its name."));
    }
    let word = |k: &str| match obj.get(k) {
        Some(Value::String(v)) if !v.trim().is_empty() => Ok(Some(v.trim().to_string())),
        None | Some(Value::Null) if k == "run" => Ok(None),
        _ => Err(format!(
            "write_report's {k} is text{}.",
            if k == "run" {
                "; leave it out for the newest run"
            } else {
                ""
            }
        )),
    };
    let run_id = word("run")?;
    let device = word("firewall")?.unwrap_or_default();
    let target = word("to")?.unwrap_or_default();
    let map: BTreeMap<String, String> = match obj.get("map") {
        Some(Value::Object(m)) => m.iter().map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())).ok_or_else(|| format!("The map gives each zone an interface or zone name as text, not {v}."))).collect::<Result<_, _>>()?,
        _ => return Err("write_report of kind migration needs map: each source zone to the target interface it becomes, or the target zone for panos and srx.".into()),
    };
    let m = translate(
        host.state,
        host.app.as_ref(),
        host.templates.as_deref(),
        project,
        &Ask {
            run_id,
            device,
            target,
            map,
        },
    )?;
    let path = write_file(
        &crate::asbuilt::reports_dir(project),
        &m.run.id,
        &m.device,
        &m.markdown,
    )?;
    let e = &m.equivalence;
    let n = |k: &str| e.get(k).and_then(Value::as_u64).unwrap_or(0);
    let count = |v: &Value| v.as_array().map(Vec::len).unwrap_or(0);
    Ok(format!(
        "Wrote the translation of {} ({}) to {} from collection run {} to {}.\n\
         {}\n\
         Not translated: {}. Assumptions: {}. {} Flow classes compared: {} of at most {}{}; decided differently: {}; not decided: {}. Source rules that never decide: {}. Parts withheld because they still looked as if they held a secret: {}.\n\
         {} Every item names its evidence handles; the report's Citations section gives each one's command and time.",
        m.name,
        m.vendor,
        m.target_label,
        m.run.id,
        path.display(),
        m.untested,
        count(&m.not_mapped),
        count(&m.assumptions),
        m.statement,
        n("compared"),
        n("cap"),
        if e.get("capped").and_then(Value::as_bool).unwrap_or(false) { " (cap reached)" } else { "" },
        e.get("differences").map(count).unwrap_or(0),
        n("undetermined"),
        e.get("shadowed").map(count).unwrap_or(0),
        m.withheld.len(),
        if e.is_null() { "The comparison was withheld." } else { "" },
    ))
}

// ------------------------------------------------------------ commands

/// The firewalls of a run of the open project that can be translated.
#[tauri::command(async)]
pub fn migrate_sources(
    state: State<'_, AppState>,
    project_id: String,
    run_id: Option<String>,
) -> Result<Vec<SourceFirewall>, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    sources(&state, &project_id, run_id.as_deref())
}

/// A firewall of a run of the open project translated for another vendor,
/// for the engineer to review, copy and export. Nothing is sent anywhere.
#[tauri::command(async)]
pub fn migrate_translate(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    run_id: Option<String>,
    device: String,
    target: String,
    map: BTreeMap<String, String>,
) -> Result<Migration, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    translate(
        &state,
        Some(&app),
        None,
        &project_id,
        &Ask {
            run_id,
            device,
            target,
            map,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_collect::run::{DeviceRun, RunOptions};
    use std::sync::Arc;

    const T: u64 = 1_767_225_600_000;

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    /// A simulated network collected from its replies, each device by its
    /// platform's catalog.
    fn collected(network: &str) -> Vec<DeviceRun> {
        let net =
            corelens_sim::Network::load(repo().join("crates/corelens-sim/networks").join(network))
                .unwrap();
        let catalogs = corelens_catalog::load_dir(&repo().join("resources/catalog")).unwrap();
        let options = RunOptions {
            engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
                repo().join("resources/templates/ntc"),
            ))),
            ..Default::default()
        };
        net.devices
            .iter()
            .enumerate()
            .filter_map(|(i, d)| {
                use corelens_sim::platform::Platform::*;
                let os = match d.spec.platform {
                    CiscoAsa | CiscoFtd => "cisco_asa",
                    Fortios => "fortios",
                    Panos => "panos",
                    _ => return None,
                };
                let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
                let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
                Some(corelens_collect::reply::device_run_from_replies(
                    catalog,
                    &d.spec.address,
                    &format!("{}#", d.spec.name),
                    reply,
                    &options,
                    T + i as u64 * 1000,
                ))
            })
            .collect()
    }

    fn with_run(network: &str) -> (AppState, String) {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let run = {
            let conn = state.db.lock().unwrap();
            crate::collection::write_offline_run(&conn, "p1", &collected(network)).unwrap()
        };
        (state, run)
    }

    fn asa_map() -> BTreeMap<String, String> {
        [
            ("outside", "port1"),
            ("inside", "port2"),
            ("dmz", "port3"),
            ("management", "mgmt"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
    }

    fn host(state: &AppState) -> crate::mcp::Host<'_> {
        static EMIT: fn(&crate::mcp::Activity) = |_| {};
        static EMIT_CHANGE: fn(&crate::mcp::changes::Change) = |_| {};
        crate::mcp::Host {
            state,
            templates: None,
            ssh_port: 22,
            emit: &EMIT,
            changes: None,
            emit_change: &EMIT_CHANGE,
            source: crate::mcp::Source::Mcp {
                client: Some("test".into()),
            },
            app: None,
        }
    }

    fn fw_of(state: &AppState) -> SourceFirewall {
        let found = sources(state, "p1", None).unwrap();
        found.into_iter().find(|f| f.vendor == "Cisco ASA").unwrap()
    }

    /// The site's ASA as FortiOS, as the dialog asks for it: the text says
    /// what it is, every item cites rows of the run by handles that resolve
    /// to those rows, and the comparison says what it is.
    #[test]
    fn a_translation_cites_the_run_s_rows_and_says_it_is_untested() {
        let (state, run) = with_run("site-asa");
        let fw = fw_of(&state);
        assert_eq!(
            (fw.name.as_str(), fw.targets.clone()),
            (
                "FW-1",
                vec![
                    "fortios".to_string(),
                    "panos".to_string(),
                    "srx".to_string()
                ]
            )
        );
        assert_eq!(fw.zones, vec!["outside", "inside", "dmz", "management"]);
        let m = translate(
            &state,
            None,
            None,
            "p1",
            &Ask {
                run_id: None,
                device: fw.device.clone(),
                target: "fortios".into(),
                map: asa_map(),
            },
        )
        .unwrap();
        assert_eq!(m.run.id, run);
        assert!(
            m.text
                .contains("# Untested on a device. Corelens has not sent it anywhere.")
                && m.text.contains("config firewall policy"),
            "{}",
            m.text
        );
        assert!(m.withheld.is_empty(), "{:?}", m.withheld);
        assert_eq!(
            m.equivalence["statement"],
            "Equivalent in Corelens's model, not proven on a device."
        );
        assert!(m.equivalence["compared"].as_u64().unwrap() <= 400 && m.equivalence["cap"] == 400);
        // A not-translated item's cite is a handle that names its row.
        let gap = m
            .not_mapped
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["code"] == "not_applied")
            .unwrap();
        let handle = gap["cites"][0]["handle"].as_str().unwrap();
        assert!(
            handle.starts_with(&format!("ev:{run}/{}/", fw.device))
                && handle.contains("/fw_policy/"),
            "{handle}"
        );
        assert_eq!(
            gap["cites"][0]["command"],
            "show running-config access-list"
        );
        let conn = state.db.lock().unwrap();
        match crate::cite::resolve(&conn, "p1", handle).unwrap() {
            crate::cite::Resolved::Found { row, .. } => assert_eq!(row["name"], "VPN-HQ", "{row}"),
            other => panic!("{other:?}"),
        }
        drop(conn);
        // The Markdown names the run by when it began, not by its id.
        let (began, _) =
            crate::collection_db::run_began_and_ended(&state.db.lock().unwrap(), &run).unwrap();
        assert!(
            m.markdown.contains(&format!(
                "From the collection run of {} (",
                crate::mcp::audit::when(began)
            )) && !m.markdown.contains(&format!("collection run {run}")),
            "{}",
            m.markdown
        );
        // It carries the same, with its citations.
        assert!(
            m.markdown.contains(UNTESTED)
                && m.markdown.contains("## Citations")
                && m.markdown.contains(&format!("| `{handle}` |")),
            "{}",
            m.markdown
        );
        assert!(m
            .markdown
            .contains("Equivalent in Corelens's model, not proven on a device."));
    }

    fn zone_map() -> BTreeMap<String, String> {
        [
            ("outside", "untrust"),
            ("inside", "trust"),
            ("dmz", "dmz"),
            ("management", "mgmt"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
    }

    /// The site's ASA for PAN-OS and for an SRX, as the dialog's target
    /// picker asks for them: each text says it is untested on a device and
    /// written from documentation, each item cites the run's rows, the
    /// comparison finds no difference in the classes it compared, and the
    /// SRX's static NAT is read back.
    #[test]
    fn the_asa_for_panos_and_srx_is_said_untested_and_compared() {
        let (state, run) = with_run("site-asa");
        for (word, label, docs) in [
            ("panos", "PAN-OS", "Palo Alto Networks'"),
            ("srx", "Juniper SRX", "Juniper's"),
        ] {
            let m = translate(
                &state,
                None,
                None,
                "p1",
                &Ask {
                    run_id: None,
                    device: "FW-1".into(),
                    target: word.into(),
                    map: zone_map(),
                },
            )
            .unwrap();
            assert_eq!((m.target.as_str(), m.target_label.as_str()), (word, label));
            assert!(
                m.text
                    .contains("# Untested on a device. Corelens has not sent it anywhere.")
                    && m.text
                        .contains(&format!("# Written from {docs} documentation")),
                "{}",
                m.text
            );
            assert!(m.withheld.is_empty(), "{:?}", m.withheld);
            assert_eq!(
                m.equivalence["differences"],
                json!([]),
                "{word}: {:#}",
                m.equivalence["differences"]
            );
            assert_eq!(m.equivalence["unread"], json!([]), "{word}");
            let gap = m
                .not_mapped
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["code"] == "not_applied")
                .unwrap();
            assert!(
                gap["cites"][0]["handle"]
                    .as_str()
                    .unwrap()
                    .starts_with(&format!("ev:{run}/")),
                "{gap}"
            );
            let web = m.equivalence["nat"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["subject"] == "NAT section 2 rule 1")
                .unwrap();
            assert_eq!(
                web["outcome"],
                if word == "srx" {
                    "carried"
                } else {
                    "not_carried"
                },
                "{web}"
            );
            assert!(
                m.markdown
                    .starts_with(&format!("# Migration: FW-1 (Cisco ASA) to {label}"))
                    && m.markdown.contains(UNTESTED),
                "{}",
                m.markdown
            );
        }
    }

    /// What is refused, and with what: a firewall the run lacks (with its
    /// firewalls), the vendor it already is, a zone its rules do not name
    /// (with its zones), an interface name that is no name, too big a map.
    #[test]
    fn what_cannot_be_translated_is_refused_with_what_could_be() {
        let (state, _) = with_run("site-asa");
        let ask = |device: &str, target: &str, map: BTreeMap<String, String>| {
            translate(
                &state,
                None,
                None,
                "p1",
                &Ask {
                    run_id: None,
                    device: device.into(),
                    target: target.into(),
                    map,
                },
            )
        };
        let e = ask("FW-9", "fortios", asa_map()).unwrap_err();
        assert!(
            e.contains("no firewall \"FW-9\"") && e.contains("FW-1 (Cisco ASA)"),
            "{e}"
        );
        assert!(ask("FW-1", "asa", asa_map())
            .unwrap_err()
            .contains("translated to FortiOS or PAN-OS or Juniper SRX only"));
        let e = ask("FW-1", "checkpoint", asa_map()).unwrap_err();
        assert!(
            e.contains("asa, fortios, panos or srx") && e.contains("\"checkpoint\""),
            "{e}"
        );
        let e = ask(
            "FW-1",
            "fortios",
            [("lan".to_string(), "port2".to_string())].into(),
        )
        .unwrap_err();
        assert!(
            e.contains("no zone \"lan\"") && e.contains("outside, inside, dmz, management"),
            "{e}"
        );
        assert!(ask(
            "FW-1",
            "fortios",
            [(
                "inside".to_string(),
                "port2\" set action accept".to_string()
            )]
            .into()
        )
        .unwrap_err()
        .contains("not an interface name"));
        // A zone-based target's map gives zones, held to the same names.
        assert!(ask(
            "FW-1",
            "srx",
            [("inside".to_string(), "trust; set system".to_string())].into()
        )
        .unwrap_err()
        .contains("not a zone name"));
        let big: BTreeMap<String, String> = (0..65)
            .map(|i| (format!("z{i}"), "port1".to_string()))
            .collect();
        assert!(ask("FW-1", "fortios", big)
            .unwrap_err()
            .contains("at most 64"));
        let e = translate(
            &state,
            None,
            None,
            "p1",
            &Ask {
                run_id: Some("col-elsewhere".into()),
                device: "FW-1".into(),
                target: "fortios".into(),
                map: asa_map(),
            },
        )
        .unwrap_err();
        assert!(
            e.contains("not a collection run of the open project"),
            "{e}"
        );
    }

    /// A target zone or interface named by a word the target reads as every
    /// zone or keeps for its own is refused, from the dialog or the tool
    /// alike: `from any` would match every zone's traffic.
    #[test]
    fn a_reserved_word_is_no_zone_or_interface() {
        let (state, _) = with_run("site-asa");
        let ask = |target: &str, to: &str| {
            translate(
                &state,
                None,
                None,
                "p1",
                &Ask {
                    run_id: None,
                    device: "FW-1".into(),
                    target: target.into(),
                    map: [
                        ("inside".to_string(), to.to_string()),
                        ("outside".to_string(), "untrust".to_string()),
                    ]
                    .into(),
                },
            )
        };
        for (target, word) in [
            ("panos", "any"),
            ("panos", "ANY"),
            ("panos", "multicast"),
            ("srx", "any"),
            ("srx", "junos-host"),
            ("fortios", "any"),
            ("fortios", "all"),
        ] {
            let e = ask(target, word).unwrap_err();
            assert!(
                e.contains(&format!("\"{word}\""))
                    && e.contains("keeps for itself")
                    && e.contains("inside"),
                "{target} {word}: {e}"
            );
        }
        assert!(ask("panos", "trust").is_ok());
    }

    /// The tool, as an assistant calls it: the report is written into the
    /// project's reports folder under a name Corelens chose, the answer
    /// says where, what it holds and the cap, and no argument names a path.
    #[tokio::test]
    async fn write_report_of_a_migration_writes_into_the_reports_folder_and_takes_no_path() {
        let (state, run) = with_run("site-asa");
        let host = host(&state);
        let args =
            json!({ "kind": "migration", "firewall": "FW-1", "to": "fortios", "map": asa_map() });
        let out = crate::mcp::execute(&host, "write_report", args.clone()).await;
        // A zone-based target through the tool: written, and said to be untested.
        let srx = crate::mcp::execute(
            &host,
            "write_report",
            json!({ "kind": "migration", "firewall": "FW-1", "to": "srx", "map": zone_map() }),
        )
        .await;
        assert!(
            !srx.is_error
                && srx.text.contains("to Juniper SRX from collection run")
                && srx.text.contains(UNTESTED),
            "{}",
            srx.text
        );
        let srx_path = PathBuf::from(
            srx.text
                .split(&format!("run {run} to "))
                .nth(1)
                .unwrap()
                .split(".\n")
                .next()
                .unwrap(),
        );
        assert!(std::fs::read_to_string(&srx_path)
            .unwrap()
            .contains("set security policies default-policy deny-all"));
        let _ = std::fs::remove_file(&srx_path);
        assert!(!out.is_error, "{}", out.text);
        let dir = crate::asbuilt::reports_dir("p1");
        let path = PathBuf::from(
            out.text
                .split(&format!("run {run} to "))
                .nth(1)
                .unwrap()
                .split(".\n")
                .next()
                .unwrap(),
        );
        assert_eq!(path.parent(), Some(dir.as_path()), "{}", out.text);
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with(&format!("migration-{run}-")) && name.ends_with(".md"),
            "{name}"
        );
        let md = std::fs::read_to_string(&path).unwrap();
        assert!(
            md.starts_with("# Migration: FW-1 (Cisco ASA) to FortiOS")
                && md.contains(UNTESTED)
                && md.contains("## Citations"),
            "{md}"
        );
        // The cap and the statement are said in the answer too.
        assert!(
            out.text.contains("of at most 400")
                && out.text.contains("not proven on a device")
                && out.text.contains(UNTESTED),
            "{}",
            out.text
        );

        for bad in [
            json!({ "kind": "migration", "firewall": "FW-1", "to": "fortios", "map": asa_map(), "path": "/tmp/elsewhere.md" }),
            json!({ "kind": "migration", "firewall": "FW-1", "to": "fortios", "map": asa_map(), "file": "x.md" }),
            json!({ "kind": "migration", "firewall": "FW-1", "to": "fortios" }),
            json!({ "kind": "migration", "firewall": "FW-1", "to": "fortios", "map": { "inside": 2 } }),
            json!({ "kind": "migration", "to": "fortios", "map": asa_map() }),
            json!({ "kind": "migration", "firewall": "FW-1", "to": "fortios", "map": asa_map(), "run": "col-other" }),
        ] {
            let refused = crate::mcp::execute(&host, "write_report", bad.clone()).await;
            assert!(refused.is_error, "{bad}: {}", refused.text);
        }
        let written = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(&format!("migration-{run}-"))
            })
            .count();
        assert_eq!(written, 1, "only the one report was written");
        let schema = (corelens_mcp::tools::find("write_report").unwrap().schema)();
        assert_eq!(
            schema["properties"]["kind"]["enum"],
            json!(["asbuilt", "incident", "migration"])
        );
        assert_eq!(
            schema["properties"]["to"]["enum"],
            json!(["asa", "fortios", "panos", "srx"])
        );
        assert!(
            schema["properties"].get("path").is_none()
                && schema["properties"].get("file").is_none()
        );
        assert_eq!(schema["additionalProperties"], false);
        let _ = std::fs::remove_file(&path);
    }

    /// A rule's free-text attribute, quoted by the not-translated report: a
    /// vault secret in it is taken out and the rest goes out; a value too
    /// short to be taken out that still looks like a hashed secret
    /// withholds that report alone, never the text or the comparison, and
    /// neither reaches the written file.
    #[tokio::test]
    async fn the_not_translated_report_is_made_safe_on_its_own() {
        for (value, withheld) in [
            (format!("lab {}", crate::mcp::fake_device::PASSWORD), false),
            ("note $9$ab".to_string(), true),
        ] {
            let (state, run) = with_run("site-asa");
            let fw = fw_of(&state);
            {
                let conn = state.db.lock().unwrap();
                let row = json!({"name": "inside_access_in", "line": "20", "action": "permit", "source": "10.50.10.0/24", "destination": "198.51.100.7", "service": "tcp/22", "custom_note": value});
                cdb::write_row(
                    &conn,
                    &run,
                    &fw.device,
                    cdb::Source {
                        step_id: "show_running_config_access_list",
                        seq: 90,
                        ran_at: Some(T as i64),
                    },
                    &corelens_collect::tables::normalise("fw_policy", &row),
                )
                .unwrap();
            }
            let m = translate(
                &state,
                None,
                None,
                "p1",
                &Ask {
                    run_id: None,
                    device: "FW-1".into(),
                    target: "fortios".into(),
                    map: asa_map(),
                },
            )
            .unwrap();
            let all = serde_json::to_string(&m).unwrap();
            assert!(
                !all.contains(crate::mcp::fake_device::PASSWORD) && !all.contains("$9$ab"),
                "{all}"
            );
            assert!(
                m.text.contains("config firewall policy"),
                "the text goes out"
            );
            assert!(!m.equivalence.is_null(), "the comparison goes out");
            if withheld {
                assert_eq!(
                    m.withheld,
                    vec![
                        "withheld: what was not translated held something that looks like a secret"
                            .to_string()
                    ]
                );
                assert_eq!(m.not_mapped, json!([]));
                assert!(
                    m.markdown.contains("> withheld: what was not translated"),
                    "{}",
                    m.markdown
                );
            } else {
                assert!(m.withheld.is_empty(), "{:?}", m.withheld);
                let gap = m
                    .not_mapped
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|g| g["code"] == "attribute")
                    .unwrap_or_else(|| panic!("{:#}", m.not_mapped));
                assert!(
                    gap["reason"].as_str().unwrap().contains("custom-note lab "),
                    "{gap}"
                );
            }
            let host = host(&state);
            let out = crate::mcp::execute(&host, "write_report", json!({ "kind": "migration", "firewall": "FW-1", "to": "fortios", "map": asa_map() })).await;
            assert!(!out.is_error, "{}", out.text);
            let path = PathBuf::from(
                out.text
                    .split(&format!("run {run} to "))
                    .nth(1)
                    .unwrap()
                    .split(".\n")
                    .next()
                    .unwrap(),
            );
            let md = std::fs::read_to_string(&path).unwrap();
            assert!(
                !md.contains(crate::mcp::fake_device::PASSWORD) && !md.contains("$9$ab"),
                "{md}"
            );
            assert!(
                out.text
                    .contains(&format!("held a secret: {}", usize::from(withheld))),
                "{}",
                out.text
            );
            let _ = std::fs::remove_file(&path);
        }
    }

    /// Reading what a run holds, never refused for the licence, and asking
    /// no device: no path from here to a session or a change.
    #[test]
    fn it_asks_no_device_and_proposes_nothing() {
        let src = include_str!("migrate.rs");
        let body = src.split("#[cfg(test)]").next().unwrap();
        for never in [
            "ssh_send",
            "run_show",
            "propose_config_change",
            "changes::",
            "diagnose::",
            "licence::",
        ] {
            assert!(!body.contains(never), "{never}");
        }
    }

    /// A cite becomes the handle its own type gives, whatever its table and
    /// with or without a line in the command log.
    #[test]
    fn a_cite_s_handle_is_the_one_its_type_gives() {
        let cite = Cite {
            device: "fw-1".into(),
            table: "fw_nat".into(),
            step: "show_nat".into(),
            command: None,
            seq: None,
            at: Some(T as i64),
            h12: "0123456789ab".into(),
        };
        let mut v = json!({ "outer": [{ "cites": [serde_json::to_value(&cite).unwrap()] }] });
        handles(&mut v, "run-7", None);
        let got = &v["outer"][0]["cites"][0];
        assert_eq!(got["handle"], json!(cite.handle("run-7")));
        assert_eq!(
            (got["command"].as_str(), got["at"].as_i64()),
            (Some("show_nat"), Some(T as i64))
        );
    }
}
