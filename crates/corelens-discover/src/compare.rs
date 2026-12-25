//! Before and after: compare two backup runs.
//!
//! A maintenance window is judged by what the network said before against
//! what it says after. Every device in one backup run shares a stamp, so a run
//! already has an identity — `20260828-101530` — and "before" and "after" are
//! simply two runs. Nothing is stored to pair them; the operator picks.
//!
//! Configurations are compared whole. Show-command captures are compared
//! **command by command**, because the file as a whole always differs (its
//! header carries the stamp) and the question is never "did the file change"
//! but "did the routes change, did the neighbours change".
//!
//! Read-only. Nothing here writes, and a stamp that is not the shape of a stamp
//! is refused before any path is built from it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use crate::backup::{stamp_in, BackupKind};
use crate::capture::DiffLine;
use crate::confdiff::{cap_hunks, config_diff, Hunk, LineKind, CONTEXT};
use crate::showcmd::{sections, Section};

const KINDS: [BackupKind; 3] = [
    BackupKind::Running,
    BackupKind::Startup,
    BackupKind::ShowCommands,
];

/// Most changed lines returned for one part. A window that rewrote a whole
/// routing table is summarised by its counts; the interface does not need ten
/// thousand lines to say so.
const MAX_LINES: usize = 400;

/// One backup run, as the picker lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub stamp: String,
    pub devices: usize,
    pub kinds: Vec<BackupKind>,
    /// The run before this one it is compared with: the newest that took a
    /// capture of the same kind of every one of its devices, or, where none
    /// did, the one that did so of the most. None where no run shares a
    /// device with it. The run taken just before may be of other devices
    /// altogether, or of one of them alone.
    pub previous: Option<String>,
    /// How many of its devices `previous` has a like capture of.
    pub shared: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PartStatus {
    Same,
    Changed,
    OnlyBefore,
    OnlyAfter,
}

/// One command, or one whole configuration, in both runs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartComparison {
    /// The command, or the kind's slug for a configuration.
    pub name: String,
    pub status: PartStatus,
    pub added: usize,
    pub removed: usize,
    /// Only the lines that differ, at most `MAX_LINES`.
    pub lines: Vec<DiffLine>,
    /// The same changes in hunks: numbered, with unchanged lines around
    /// them, under the sections they are in; at most `MAX_LINES` changes.
    pub hunks: Vec<Hunk>,
    pub truncated: bool,
    /// Part of it was too long, with too little in common, to be lined up:
    /// that stretch is given as taken out and put in whole.
    pub approximate: bool,
}

/// One device's capture of one kind, in both runs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceComparison {
    pub device: String,
    pub kind: BackupKind,
    pub before: Option<String>,
    pub after: Option<String>,
    pub parts: Vec<PartComparison>,
    /// Parts that are not the same.
    pub changed: usize,
}

fn kind_of(filename: &str) -> Option<BackupKind> {
    KINDS.into_iter().find(|k| filename.contains(k.slug()))
}

/// A run's stamp, refused unless it is exactly the shape of one — so nothing
/// that reaches a lookup can be `../` or a filename. Shared with the checks.
pub(crate) fn valid_stamp(s: &str) -> Result<(), String> {
    if stamp_in(s) == Some(s) {
        Ok(())
    } else {
        Err(format!("`{s}` is not a backup run"))
    }
}

/// Every device folder under the root, by name.
pub(crate) fn device_dirs(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
        .collect();
    out.sort();
    out
}

/// One capture in a device folder: its stamp, its kind and where it is.
pub(crate) type Capture = (String, BackupKind, PathBuf);

/// Stamp, kind and path of every capture in one device folder.
pub(crate) fn captures_in(dir: &Path) -> Vec<Capture> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "txt"))
        .filter_map(|p| {
            let f = p.file_name()?.to_string_lossy().to_string();
            let stamp = stamp_in(&f)?.to_string();
            let kind = kind_of(&f)?;
            Some((stamp, kind, p))
        })
        .collect()
}

/// Whose capture a file is, among the files of its folder: the address in
/// its name, or nothing when the name carries none. The default file name
/// has the address in it; one made by a pattern without `{address}` does
/// not, unless the address was added to keep it apart from another's.
pub(crate) fn owner_in(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.split(['-', '_'])
        .find(|part| part.parse::<std::net::Ipv4Addr>().is_ok())
        .unwrap_or("")
        .to_string()
}

/// The devices whose captures one folder holds, each under the name it is
/// shown by, with its captures.
///
/// A folder is named after what a device calls itself, and two devices can
/// call themselves the same: two switches still named `Switch`. Their
/// captures were then one device's to everything that reads the folder,
/// which took whichever of two captures of a run it came to first. Where
/// some run has two captures of one kind by different addresses, the
/// folder is two devices or more, told apart by address; otherwise it is
/// one, as it always was.
pub(crate) fn devices_in(folder: &str, dir: &Path) -> Vec<(String, Vec<Capture>)> {
    let caps = captures_in(dir);
    let owner = |p: &Path| {
        owner_in(
            &p.file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default(),
        )
    };
    let mut seen: HashMap<(&str, &str), String> = HashMap::new();
    let shared = caps.iter().any(|(stamp, kind, path)| {
        let who = owner(path);
        seen.insert((stamp.as_str(), kind.slug()), who.clone())
            .is_some_and(|other| other != who)
    });
    if !shared {
        return vec![(folder.to_string(), caps)];
    }
    let mut by: BTreeMap<String, Vec<Capture>> = BTreeMap::new();
    for cap in caps {
        let who = owner(&cap.2);
        by.entry(if who.is_empty() {
            folder.to_string()
        } else {
            format!("{folder} ({who})")
        })
        .or_default()
        .push(cap);
    }
    by.into_iter().collect()
}

/// [`devices_in`], each with the captures backup runs took: a capture kept
/// from a comparison with the device is one more capture of it, and no part
/// of any run.
pub(crate) fn run_devices_in(folder: &str, dir: &Path) -> Vec<(String, Vec<Capture>)> {
    let kept = crate::capture::kept_from_comparison(dir);
    let mut out = devices_in(folder, dir);
    if kept.is_empty() {
        return out;
    }
    for (_, caps) in &mut out {
        caps.retain(|(_, _, path)| {
            path.file_name()
                .is_none_or(|f| !kept.contains(f.to_string_lossy().as_ref()))
        });
    }
    out.retain(|(_, caps)| !caps.is_empty());
    out
}

/// Every run in the backup folder, newest first.
pub fn list_runs(root: &Path) -> Vec<RunSummary> {
    let mut runs: BTreeMap<String, (BTreeSet<String>, Vec<BackupKind>)> = BTreeMap::new();
    // After → before → the devices with a capture of one kind in both.
    let mut shared: HashMap<String, BTreeMap<String, BTreeSet<String>>> = HashMap::new();
    for (folder, dir) in device_dirs(root) {
        for (device, caps) in run_devices_in(&folder, &dir) {
            for kind in KINDS {
                let stamps: BTreeSet<&String> =
                    caps.iter().filter(|c| c.1 == kind).map(|c| &c.0).collect();
                for after in &stamps {
                    for before in stamps.range::<String, _>(..*after) {
                        shared
                            .entry(after.to_string())
                            .or_default()
                            .entry(before.to_string())
                            .or_default()
                            .insert(device.clone());
                    }
                }
            }
            for (stamp, kind, _) in caps {
                let entry = runs.entry(stamp).or_default();
                entry.0.insert(device.clone());
                if !entry.1.contains(&kind) {
                    entry.1.push(kind);
                }
            }
        }
    }
    runs.into_iter()
        .rev()
        .map(|(stamp, (devices, mut kinds))| {
            kinds.sort_by_key(|k| KINDS.iter().position(|x| x == k));
            // The most devices, and of as many the newest.
            let before = shared
                .remove(&stamp)
                .into_iter()
                .flatten()
                .map(|(before, devices)| (devices.len(), before))
                .max();
            RunSummary {
                shared: before.as_ref().map_or(0, |(n, _)| *n),
                previous: before.map(|(_, stamp)| stamp),
                stamp,
                devices: devices.len(),
                kinds,
            }
        })
        .collect()
}

/// What the lines of a comparison pass through before they are returned:
/// a document made of one masks the secrets in it.
pub type Mask<'a> = &'a dyn Fn(&str) -> String;

/// Each line of the hunks replaced by the same line of its side's text
/// masked whole, so a rule that knows a secret by the lines around it (a
/// key block, a community in a FortiOS block) still finds it. A side whose
/// masked text no longer has its lines where they were is masked a line at
/// a time instead. The changes themselves were found on the text as filed:
/// a secret that changed is still a changed line, shown masked on both
/// sides.
fn mask_hunks(hunks: &mut [Hunk], before: &str, after: &str, mask: Mask<'_>) {
    let side = |text: &str| -> Option<Vec<String>> {
        let masked = mask(text);
        let lines: Vec<String> = masked.lines().map(str::to_string).collect();
        (lines.len() == text.lines().count()).then_some(lines)
    };
    let (b, a) = (side(before), side(after));
    let pick = |lines: &Option<Vec<String>>, n: Option<usize>| {
        n.and_then(|n| lines.as_ref()?.get(n.checked_sub(1)?).cloned())
    };
    let one = |line: &str| mask(line).trim_end_matches(['\r', '\n']).to_string();
    for h in hunks.iter_mut() {
        for p in &mut h.path {
            *p = one(p);
        }
        for l in &mut h.lines {
            let whole = match l.kind {
                LineKind::Added => pick(&a, l.new),
                LineKind::Same | LineKind::Removed => pick(&b, l.old),
            };
            l.value = whole.unwrap_or_else(|| one(&l.value));
        }
    }
}

fn compare_text(name: String, before: &str, after: &str, mask: Option<Mask<'_>>) -> PartComparison {
    // Order is part of a configuration: two rules swapped is a change, and
    // long texts used to be compared as unordered sets, which missed it.
    // What a device writes anew at every read is not a difference: the time
    // a Nexus puts at the top of its configuration listed every Nexus as
    // changed between any two runs.
    let mut d = config_diff(before, after, CONTEXT);
    if let Some(mask) = mask {
        mask_hunks(&mut d.hunks, before, after, mask);
    }
    let changes: Vec<DiffLine> = d
        .hunks
        .iter()
        .flat_map(|h| &h.lines)
        .filter_map(|l| match l.kind {
            LineKind::Same => None,
            LineKind::Added => Some(DiffLine::Added(l.value.clone())),
            LineKind::Removed => Some(DiffLine::Removed(l.value.clone())),
        })
        .collect();
    let (hunks, _) = cap_hunks(d.hunks, MAX_LINES);
    PartComparison {
        name,
        status: if changes.is_empty() {
            PartStatus::Same
        } else {
            PartStatus::Changed
        },
        added: d.added,
        removed: d.removed,
        truncated: changes.len() > MAX_LINES,
        lines: changes.into_iter().take(MAX_LINES).collect(),
        hunks,
        approximate: d.approximate,
    }
}

fn only(name: String, status: PartStatus) -> PartComparison {
    PartComparison {
        name,
        status,
        added: 0,
        removed: 0,
        lines: Vec::new(),
        hunks: Vec::new(),
        truncated: false,
        approximate: false,
    }
}

fn compare_sections(before: &str, after: &str, mask: Option<Mask<'_>>) -> Vec<PartComparison> {
    let (b, a) = (sections(before), sections(after));
    // A file with no headings was not written by `render`; compare it whole
    // rather than report nothing.
    if b.is_empty() && a.is_empty() {
        return vec![compare_text(
            BackupKind::ShowCommands.slug().to_string(),
            before,
            after,
            mask,
        )];
    }
    let mut names: Vec<&str> = b.iter().map(|s| s.command.as_str()).collect();
    for s in &a {
        if !names.contains(&s.command.as_str()) {
            names.push(&s.command);
        }
    }
    let find = |list: &[Section], name: &str| {
        list.iter()
            .find(|s| s.command == name)
            .map(|s| s.output.clone())
    };
    names
        .into_iter()
        .map(|name| match (find(&b, name), find(&a, name)) {
            (Some(x), Some(y)) => compare_text(name.to_string(), &x, &y, mask),
            (Some(_), None) => only(name.to_string(), PartStatus::OnlyBefore),
            (None, _) => only(name.to_string(), PartStatus::OnlyAfter),
        })
        .collect()
}

/// Every device's captures in two runs, kind by kind, and command by command
/// for show commands. A device in only one run is listed as such rather than
/// left out — a switch that was backed up before a change and not after is
/// exactly what a window review needs to notice.
pub fn compare_runs(
    root: &Path,
    before: &str,
    after: &str,
) -> Result<Vec<DeviceComparison>, String> {
    compare_runs_masked(root, before, after, None)
}

/// [`compare_runs`], every line it returns passed through `mask`: what a
/// document of the comparison is made from. What differs is still decided
/// on the captures as they were filed.
pub fn compare_runs_masked(
    root: &Path,
    before: &str,
    after: &str,
    mask: Option<Mask<'_>>,
) -> Result<Vec<DeviceComparison>, String> {
    valid_stamp(before)?;
    valid_stamp(after)?;
    if before == after {
        return Err("pick two different runs to compare".into());
    }
    let read = |p: &Option<PathBuf>| {
        p.as_ref()
            .map(|p| {
                std::fs::read_to_string(p)
                    .map_err(|e| format!("could not read {}: {e}", p.display()))
            })
            .transpose()
    };
    let file_name = |p: &Option<PathBuf>| {
        p.as_ref()
            .and_then(|p| p.file_name())
            .map(|f| f.to_string_lossy().to_string())
    };

    let mut out = Vec::new();
    for (device, caps) in device_dirs(root)
        .into_iter()
        .flat_map(|(folder, dir)| run_devices_in(&folder, &dir))
    {
        for kind in KINDS {
            let find = |stamp: &str| {
                caps.iter()
                    .find(|(s, k, _)| s == stamp && *k == kind)
                    .map(|(_, _, p)| p.clone())
            };
            let (b, a) = (find(before), find(after));
            let parts = match (read(&b)?, read(&a)?) {
                (Some(x), Some(y)) if kind == BackupKind::ShowCommands => {
                    compare_sections(&x, &y, mask)
                }
                (Some(x), Some(y)) => vec![compare_text(kind.slug().to_string(), &x, &y, mask)],
                (Some(_), None) => vec![only(kind.slug().to_string(), PartStatus::OnlyBefore)],
                (None, Some(_)) => vec![only(kind.slug().to_string(), PartStatus::OnlyAfter)],
                (None, None) => continue,
            };
            let changed = parts
                .iter()
                .filter(|p| p.status != PartStatus::Same)
                .count();
            out.push(DeviceComparison {
                device: device.clone(),
                kind,
                before: file_name(&b),
                after: file_name(&a),
                parts,
                changed,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{write_capture, write_show_capture};
    use crate::showcmd::render;

    fn temp_root(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("corelens-compare-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const B: &str = "20260828-090000";
    const A: &str = "20260828-110000";
    const CONFIG: &str = "version 15.2\n!\nhostname SW1\n!\ninterface Gi0/1\n!\nend";

    fn show(root: &Path, device: &str, stamp: &str, parts: &[(&str, &str)]) {
        let secs: Vec<Section> = parts
            .iter()
            .map(|(c, o)| Section {
                command: c.to_string(),
                output: o.to_string(),
                rejected: false,
            })
            .collect();
        write_show_capture(
            root,
            device,
            "192.0.2.1",
            "",
            None,
            stamp,
            &render(device, "192.0.2.1", stamp, &secs),
        )
        .unwrap();
    }

    #[test]
    fn runs_are_listed_newest_first_with_their_devices_and_kinds() {
        let root = temp_root("runs");
        write_capture(&root, "SW1", "", B, BackupKind::Running, CONFIG).unwrap();
        write_capture(&root, "SW2", "", B, BackupKind::Running, CONFIG).unwrap();
        show(&root, "SW1", A, &[("show clock", "10:00")]);
        write_capture(&root, "SW1", "", A, BackupKind::Startup, CONFIG).unwrap();

        let runs = list_runs(&root);
        assert_eq!(runs.len(), 2);
        assert_eq!(
            runs[0],
            RunSummary {
                stamp: A.into(),
                devices: 1,
                kinds: vec![BackupKind::Startup, BackupKind::ShowCommands],
                previous: None,
                shared: 0,
            }
        );
        assert_eq!(runs[1].devices, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The access switches, then the core, then the access switches again:
    /// the run just before the last holds none of its devices, and compared
    /// with it every device was in one run only.
    #[test]
    fn the_run_before_is_the_last_that_took_the_same_of_one_of_its_devices() {
        let root = temp_root("previous");
        let take = |device: &str, stamp: &str, kind| {
            write_capture(&root, device, "", stamp, kind, CONFIG).unwrap();
        };
        take("ACC-1", "20260828-090000", BackupKind::Running);
        take("ACC-2", "20260828-090000", BackupKind::Running);
        take("CORE-1", "20260828-100000", BackupKind::Running);
        take("ACC-2", "20260828-110000", BackupKind::Startup);
        take("ACC-1", "20260828-120000", BackupKind::Running);
        take("ACC-2", "20260828-120000", BackupKind::Running);
        take("ACC-2", "20260828-130000", BackupKind::Running);
        let previous: Vec<(String, Option<String>)> = list_runs(&root)
            .into_iter()
            .map(|r| (r.stamp[9..13].to_string(), r.previous))
            .collect();
        let is = |hour: &str, before: Option<&str>| {
            (
                hour.to_string(),
                before.map(|b| format!("20260828-{b}0000")),
            )
        };
        assert_eq!(
            previous,
            [
                is("1300", Some("12")),
                is("1200", Some("09")),
                is("1100", None),
                is("1000", None),
                is("0900", None),
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A backup of one device taken in between is passed over for the last
    /// that holds them all; with none, the one that holds the most.
    #[test]
    fn the_run_before_is_the_one_that_shares_the_most_devices() {
        let root = temp_root("shares");
        let take = |devices: &[&str], hour: &str| {
            for d in devices {
                let stamp = format!("20260828-{hour}0000");
                write_capture(&root, d, "", &stamp, BackupKind::Running, CONFIG).unwrap();
            }
        };
        take(&["A", "B", "C"], "08");
        take(&["A", "B", "C"], "09");
        take(&["A"], "10");
        take(&["A", "B", "C"], "11");
        take(&["A", "B", "C", "D"], "12");
        let previous: Vec<(Option<String>, usize)> = list_runs(&root)
            .into_iter()
            .map(|r| (r.previous.map(|p| p[9..11].to_string()), r.shared))
            .collect();
        let is = |hour: &str, n| (Some(hour.to_string()), n);
        assert_eq!(
            previous,
            [
                is("11", 3),
                is("09", 3),
                is("09", 1),
                is("08", 3),
                (None, 0)
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A capture kept from a comparison with the device is filed with its
    /// device's backups under the moment the device was asked. Read as a
    /// run, it was a run of one device, listed as the run before the next
    /// backup, and every other device read as only in the after run.
    #[test]
    fn a_capture_kept_from_a_comparison_is_no_run_and_in_no_run() {
        let root = temp_root("kept");
        const KEPT: &str = "20260828-100000";
        write_capture(&root, "SW1", "192.0.2.1", B, BackupKind::Running, CONFIG).unwrap();
        write_capture(&root, "SW2", "192.0.2.2", B, BackupKind::Running, CONFIG).unwrap();
        let reading = crate::capture::Reading {
            name: "SW1".into(),
            address: "192.0.2.1".into(),
            site: String::new(),
            kind: BackupKind::Running,
            commands: vec!["show running-config".into()],
            text: CONFIG.replace("Gi0/1", "Gi0/2"),
            ends_early: false,
            telnet: false,
        };
        let kept = crate::capture::file_reading(&root, None, KEPT, &reading).unwrap();
        write_capture(&root, "SW1", "192.0.2.1", A, BackupKind::Running, CONFIG).unwrap();
        write_capture(&root, "SW2", "192.0.2.2", A, BackupKind::Running, CONFIG).unwrap();

        let stamps: Vec<String> = list_runs(&root).into_iter().map(|r| r.stamp).collect();
        assert_eq!(stamps, [A, B], "the kept capture is not a run");
        // Still one more capture of its device.
        let history = crate::capture::history(&root, "SW1");
        assert_eq!(history.len(), 3, "{history:?}");
        assert!(kept.path.contains(KEPT));
        // Not part of any run: asked for by its stamp, nothing is found.
        let compared = compare_runs(&root, KEPT, A).unwrap();
        assert!(compared.iter().all(|d| d.before.is_none()), "{compared:?}");
        // And the two runs compare as the two runs they are.
        let compared = compare_runs(&root, B, A).unwrap();
        assert_eq!(compared.len(), 2);
        assert!(compared.iter().all(|d| d.changed == 0), "{compared:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn show_commands_are_compared_command_by_command() {
        let root = temp_root("sections");
        show(
            &root,
            "SW1",
            B,
            &[
                ("show clock", "09:00"),
                (
                    "show ip route",
                    "S 0.0.0.0/0 via 192.0.2.254\nC 192.0.2.0/24",
                ),
                ("show cdp neighbors", "SW2 Gi0/1"),
            ],
        );
        show(
            &root,
            "SW1",
            A,
            &[
                ("show clock", "11:00"),
                (
                    "show ip route",
                    "S 0.0.0.0/0 via 192.0.2.254\nC 192.0.2.0/24\nC 198.51.100.0/24",
                ),
                ("show cdp neighbors", "SW2 Gi0/1"),
                ("show vlan brief", "1 default"),
            ],
        );

        let got = compare_runs(&root, B, A).unwrap();
        assert_eq!(got.len(), 1);
        let d = &got[0];
        assert_eq!(
            (d.device.as_str(), d.kind),
            ("SW1", BackupKind::ShowCommands)
        );
        let by = |n: &str| d.parts.iter().find(|p| p.name == n).unwrap();
        assert_eq!(by("show clock").status, PartStatus::Changed);
        let route = by("show ip route");
        assert_eq!(
            (route.status, route.added, route.removed),
            (PartStatus::Changed, 1, 0)
        );
        assert_eq!(
            route.lines,
            vec![DiffLine::Added("C 198.51.100.0/24".into())]
        );
        assert_eq!(by("show cdp neighbors").status, PartStatus::Same);
        assert_eq!(by("show vlan brief").status, PartStatus::OnlyAfter);
        assert_eq!(d.changed, 3);
        // The header's stamp differs between the files and is not a change.
        assert!(d.parts.iter().all(|p| !p.name.starts_with('#')));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn configurations_compare_whole_and_a_device_in_one_run_is_still_listed() {
        let root = temp_root("configs");
        write_capture(&root, "SW1", "", B, BackupKind::Running, CONFIG).unwrap();
        write_capture(
            &root,
            "SW1",
            "",
            A,
            BackupKind::Running,
            &CONFIG.replace("Gi0/1", "Gi0/2"),
        )
        .unwrap();
        write_capture(&root, "SW-GONE", "", B, BackupKind::Running, CONFIG).unwrap();
        write_capture(&root, "SW-NEW", "", A, BackupKind::Running, CONFIG).unwrap();

        let got = compare_runs(&root, B, A).unwrap();
        let find = |n: &str| got.iter().find(|d| d.device == n).unwrap();
        let sw1 = &find("SW1").parts[0];
        assert_eq!(
            (sw1.status, sw1.added, sw1.removed),
            (PartStatus::Changed, 1, 1)
        );
        // The change is also given in a hunk, with unchanged lines around it.
        assert_eq!(sw1.hunks.len(), 1);
        let hunk = &sw1.hunks[0];
        assert!(hunk.lines.iter().any(|l| l.value == "hostname SW1"));
        assert!(hunk
            .lines
            .iter()
            .any(|l| l.value == "interface Gi0/2" && l.old.is_none()));
        assert!(hunk
            .lines
            .iter()
            .any(|l| l.value == "interface Gi0/1" && l.new.is_none()));
        assert_eq!(find("SW-GONE").parts[0].status, PartStatus::OnlyBefore);
        assert_eq!(find("SW-NEW").parts[0].status, PartStatus::OnlyAfter);
        assert_eq!(find("SW-NEW").before, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The line a Nexus writes for the time its configuration was read is
    /// different in every backup. Before and after listed every Nexus as
    /// changed, one line added and one removed.
    #[test]
    fn the_time_a_configuration_was_read_is_not_a_difference_between_two_runs() {
        let root = temp_root("read-time");
        let read_at = |time: &str| {
            format!("!Command: show running-config\n!Time: {time}\n\nversion 10.2(5)\nhostname EXAMPLE-NX\ninterface Ethernet1/1\n")
        };
        write_capture(
            &root,
            "EXAMPLE-NX",
            "",
            B,
            BackupKind::Running,
            &read_at("Sun Oct 25 10:15:30 2026"),
        )
        .unwrap();
        write_capture(
            &root,
            "EXAMPLE-NX",
            "",
            A,
            BackupKind::Running,
            &read_at("Mon Oct 26 10:16:12 2026"),
        )
        .unwrap();
        let got = compare_runs(&root, B, A).unwrap();
        let part = &got.iter().find(|d| d.device == "EXAMPLE-NX").unwrap().parts[0];
        assert_eq!(
            (part.status, part.added, part.removed),
            (PartStatus::Same, 0, 0)
        );
        // A real change beside it is still counted, and only it.
        write_capture(
            &root,
            "OTHER-NX",
            "",
            B,
            BackupKind::Running,
            &read_at("Sun Oct 25 10:15:30 2026"),
        )
        .unwrap();
        write_capture(
            &root,
            "OTHER-NX",
            "",
            A,
            BackupKind::Running,
            &read_at("Mon Oct 26 10:16:12 2026").replace("Ethernet1/1", "Ethernet1/2"),
        )
        .unwrap();
        let got = compare_runs(&root, B, A).unwrap();
        let part = &got.iter().find(|d| d.device == "OTHER-NX").unwrap().parts[0];
        assert_eq!(
            (part.status, part.added, part.removed),
            (PartStatus::Changed, 1, 1)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two devices that call themselves the same share a folder. Each run
    /// has a capture of each, and everything that read the folder took the
    /// first it came to: one device was never compared, and could be
    /// compared with the other.
    #[test]
    fn two_devices_of_one_name_are_compared_each_with_itself() {
        let root = temp_root("namesakes");
        let (one, two) = ("192.0.2.1", "192.0.2.2");
        let other = CONFIG.replace("Gi0/1", "Gi0/9");
        for stamp in [B, A] {
            crate::capture::write_capture_named(
                &root,
                "Switch",
                one,
                "",
                None,
                stamp,
                BackupKind::Running,
                CONFIG,
            )
            .unwrap();
        }
        crate::capture::write_capture_named(
            &root,
            "Switch",
            two,
            "",
            None,
            B,
            BackupKind::Running,
            &other,
        )
        .unwrap();
        crate::capture::write_capture_named(
            &root,
            "Switch",
            two,
            "",
            None,
            A,
            BackupKind::Running,
            &other.replace("version 15.2", "version 15.3"),
        )
        .unwrap();
        // A device alone in its folder is named as it always was.
        write_capture(
            &root,
            "SW-ALONE",
            "192.0.2.3",
            B,
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();
        write_capture(
            &root,
            "SW-ALONE",
            "192.0.2.3",
            A,
            BackupKind::Running,
            CONFIG,
        )
        .unwrap();

        let got = compare_runs(&root, B, A).unwrap();
        let of = |d: &str| {
            got.iter().find(|c| c.device == d).unwrap_or_else(|| {
                panic!(
                    "{d} is compared: {:?}",
                    got.iter().map(|c| &c.device).collect::<Vec<_>>()
                )
            })
        };
        assert_eq!(got.len(), 3);
        assert_eq!(
            of("Switch (192.0.2.1)").changed,
            0,
            "the first is compared with itself, and did not change"
        );
        assert_eq!(
            of("Switch (192.0.2.2)").changed,
            1,
            "and the second with itself, which did"
        );
        assert!(of("Switch (192.0.2.2)")
            .before
            .as_deref()
            .unwrap()
            .contains(two));
        assert_eq!(of("SW-ALONE").changed, 0);
        assert_eq!(
            list_runs(&root)[0].devices,
            3,
            "three devices were backed up, in two folders"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_run_that_is_not_a_stamp_is_refused_before_any_path_is_built() {
        let root = temp_root("refuse");
        for bad in ["../../etc", "20260828-090000/../x", "", "latest"] {
            assert!(compare_runs(&root, bad, A).is_err(), "{bad} accepted");
        }
        assert!(compare_runs(&root, A, A)
            .unwrap_err()
            .contains("two different"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Once compared as sets, to keep the table of every pair of lines out
    /// of memory. It is lined up exactly now, without that table.
    #[test]
    fn an_enormous_output_is_compared_without_exhausting_memory() {
        let before: String = (0..3000).map(|i| format!("route {i}\n")).collect();
        let after = before.replace("route 7\n", "") + "route new\n";
        let part = compare_text("show ip route".into(), &before, &after, None);
        assert!(!part.approximate);
        assert_eq!((part.added, part.removed), (1, 1));
        assert_eq!(
            part.lines,
            vec![
                DiffLine::Removed("route 7".into()),
                DiffLine::Added("route new".into())
            ]
        );
    }

    /// What cannot be lined up says so, and is never the same.
    #[test]
    fn two_long_outputs_with_nothing_in_common_are_changed_and_marked() {
        let before = "a\nb\n".repeat(2000);
        let after = "c\nd\nc\n".repeat(1500);
        let part = compare_text("show log".into(), &before, &after, None);
        assert!(part.approximate);
        assert_eq!(part.status, PartStatus::Changed);
        assert_eq!((part.added, part.removed), (4500, 4000));
    }

    /// In a configuration the order is the change: two rules of an access
    /// list swapped, a `shutdown` moved from one interface to the next. Long
    /// texts were compared as unordered sets, where every line still occurs
    /// as often as before, and the part read as the same.
    #[test]
    fn a_long_configuration_with_two_lines_swapped_is_a_change() {
        let before: String = (0..2100).map(|i| format!("line {i}\n")).collect();
        let after = before.replace("line 10\nline 11\n", "line 11\nline 10\n");
        assert_ne!(before, after);
        let part = compare_text("running-config".into(), &before, &after, None);
        assert_eq!(part.status, PartStatus::Changed);
        assert_eq!((part.added, part.removed), (1, 1));
    }

    /// A mask that knows one secret only by the line before it, as a key
    /// block's body is known by its first line. Invented for the test.
    fn mask_after_key(text: &str) -> String {
        let mut out = Vec::new();
        let mut hide = false;
        for line in text.lines() {
            out.push(if hide {
                "<removed>".to_string()
            } else {
                line.replace("fixture-community-1", "<removed>")
                    .replace("fixture-community-2", "<removed>")
            });
            hide = line.trim() == "key-body-follows";
        }
        out.join("\n")
    }

    /// A document of a comparison is made from masked lines; what changed
    /// is still decided on the captures as filed, and every line keeps its
    /// numbers.
    #[test]
    fn a_masked_comparison_hides_secrets_and_keeps_its_changes_and_numbers() {
        let root = temp_root("masked");
        let config = |community: &str, body: &str| {
            format!("version 15.2\n!\nhostname SW1\n!\nsnmp-server community {community} RO\n!\nkey-body-follows\n{body}\n!\ninterface Gi0/1\n!\nend")
        };
        let (one, two) = (
            config("fixture-community-1", "AAAAfixturebodyone"),
            config("fixture-community-2", "AAAAfixturebodytwo"),
        );
        write_capture(&root, "SW1", "", B, BackupKind::Running, &one).unwrap();
        write_capture(&root, "SW1", "", A, BackupKind::Running, &two).unwrap();
        show(
            &root,
            "SW1",
            B,
            &[(
                "show snmp",
                "community fixture-community-1\nkey-body-follows\nAAAAfixturebodyone",
            )],
        );
        show(
            &root,
            "SW1",
            A,
            &[(
                "show snmp",
                "community fixture-community-2\nkey-body-follows\nAAAAfixturebodytwo",
            )],
        );

        let plain = compare_runs(&root, B, A).unwrap();
        let masked = compare_runs_masked(&root, B, A, Some(&mask_after_key)).unwrap();
        assert_eq!(plain.len(), masked.len());
        let numbers = |h: &Hunk| {
            h.lines
                .iter()
                .map(|l| (l.kind, l.old, l.new))
                .collect::<Vec<_>>()
        };
        for (p, m) in plain.iter().zip(&masked) {
            assert_eq!(p.changed, m.changed);
            for (pp, mp) in p.parts.iter().zip(&m.parts) {
                assert_eq!(
                    (pp.status, pp.added, pp.removed),
                    (mp.status, mp.added, mp.removed)
                );
                assert_eq!(pp.hunks.len(), mp.hunks.len());
                for (ph, mh) in pp.hunks.iter().zip(&mp.hunks) {
                    assert_eq!(numbers(ph), numbers(mh));
                }
            }
        }
        let text = serde_json::to_string(&masked).unwrap();
        assert!(
            !text.contains("fixture-community") && !text.contains("fixturebody"),
            "{text}"
        );
        // The two changes are still there, shown masked on both sides.
        let running = masked
            .iter()
            .find(|d| d.kind == BackupKind::Running)
            .unwrap();
        assert_eq!((running.parts[0].added, running.parts[0].removed), (2, 2));
        assert!(running.parts[0].lines.contains(&DiffLine::Added(
            "snmp-server community <removed> RO".into()
        )));
        let shown = masked
            .iter()
            .find(|d| d.kind == BackupKind::ShowCommands)
            .unwrap();
        assert_eq!(shown.changed, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A mask that moves lines cannot be lined up with the hunks' numbers;
    /// each line is then masked alone, and nothing is shown unmasked.
    #[test]
    fn a_mask_that_moves_lines_is_applied_a_line_at_a_time() {
        let mask = |t: &str| {
            t.replace("fixture-secret", "<removed>")
                .replace("drop-me\n", "")
        };
        let before = "a\ndrop-me\nsecret fixture-secret-1\nb\n";
        let after = "a\ndrop-me\nsecret fixture-secret-2\nb\n";
        let part = compare_text("running-config".into(), before, after, Some(&mask));
        assert_eq!((part.added, part.removed), (1, 1));
        let values: Vec<&str> = part
            .hunks
            .iter()
            .flat_map(|h| &h.lines)
            .map(|l| l.value.as_str())
            .collect();
        assert!(
            values.iter().all(|v| !v.contains("fixture-secret")),
            "{values:?}"
        );
        assert!(values.contains(&"secret <removed>-2"), "{values:?}");
    }

    #[test]
    fn a_huge_change_is_counted_in_full_but_returned_in_part() {
        let after: String = (0..1000).map(|i| format!("line {i}\n")).collect();
        let part = compare_text("show log".into(), "", &after, None);
        assert_eq!(part.added, 1000);
        assert_eq!(part.lines.len(), MAX_LINES);
        assert!(part.truncated);
    }
}
