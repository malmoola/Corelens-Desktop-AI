//! What converting a Visio stencil, an EMF or a WMF produced, kept in the
//! data folder so the next scan of the same icon folder converts only the
//! files that are new or changed. An entry is keyed by the file's path, its size
//! and its modified time, and by the converter's identity: a file that
//! changed, or a converter that did, is converted again. A failure is
//! never kept. The cache is derived data: losing it costs a conversion,
//! nothing more, so anything in it that cannot be read is ignored.
//!
//! Every file the cache writes is named by this module alone: the index,
//! and one entry per stencil named by the SHA-256 of its path in hex. No
//! part of a stencil's name or path is ever part of a path written or read.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The folder in the data folder.
pub const FOLDER: &str = "stencil-cache";
const INDEX: &str = "index.json";
/// The most the entries may hold together on disk; the least recently
/// used go first beyond it. As much artwork as the palette takes at once:
/// a library the palette holds whole is kept whole, so no start converts
/// part of it again for want of room, and the cache is never larger than
/// the largest library the app will hold.
pub const MAX_BYTES: u64 = crate::icons::MAX_LIBRARY_BYTES as u64;
/// The most entries kept: one per converted file, and a file is kept only
/// when it gave at least one drawing, so as many as the palette holds icons.
pub const MAX_ENTRIES: usize = crate::icons::MAX_ICONS;
/// The index's own shape; an index of another shape is started afresh.
const SHAPE: u32 = 1;

/// A stencil file as it is now: its size and its modified time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub size: u64,
    pub modified_ns: u128,
}

impl Stamp {
    /// The file's stamp; None when it cannot be read or has no modified
    /// time, and such a file is always converted.
    pub fn of(path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        let modified = m.modified().ok()?;
        let modified_ns = modified.duration_since(UNIX_EPOCH).ok()?.as_nanos();
        Some(Stamp {
            size: m.len(),
            modified_ns,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    stamp: Stamp,
    identity: String,
    /// The entry file's size.
    bytes: u64,
    /// When it was last used, in seconds since the epoch.
    used_s: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    shape: u32,
    /// By the hex name of the entry's file.
    entries: HashMap<String, Entry>,
}

/// One scan's use of the cache: opened before its stencils are converted,
/// finished after. Held by one scan at a time.
pub struct Cache {
    dir: PathBuf,
    identity: String,
    index: Index,
    /// The entries this scan used or wrote.
    touched: HashSet<String>,
    changed: bool,
    _one_at_a_time: MutexGuard<'static, ()>,
}

fn name_of(path: &Path) -> String {
    format!("{:x}", Sha256::digest(path.to_string_lossy().as_bytes()))
}

/// A name this module made: 64 hex digits and nothing else.
fn is_ours(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Cache {
    /// The cache in `dir`, for conversions by the converter `identity`.
    pub fn open(dir: &Path, identity: String) -> Cache {
        static ONE: Mutex<()> = Mutex::new(());
        let guard = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut index: Index = std::fs::read(dir.join(INDEX))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .filter(|i: &Index| i.shape == SHAPE)
            .unwrap_or_default();
        index.shape = SHAPE;
        // An index someone edited by hand names no file of its own choosing.
        index.entries.retain(|name, _| is_ours(name));
        Cache {
            dir: dir.to_path_buf(),
            identity,
            index,
            touched: HashSet::new(),
            changed: false,
            _one_at_a_time: guard,
        }
    }

    fn entry_file(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.json"))
    }

    /// What converting `path` produced, if it was converted as it is now
    /// by this converter.
    pub fn get(&mut self, path: &Path, stamp: Stamp) -> Option<Vec<String>> {
        let name = name_of(path);
        let e = self.index.entries.get(&name)?;
        if e.path != path || e.stamp != stamp || e.identity != self.identity {
            return None;
        }
        let svgs: Vec<String> = std::fs::read(self.entry_file(&name))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())?;
        if svgs.is_empty() {
            return None;
        }
        if let Some(e) = self.index.entries.get_mut(&name) {
            e.used_s = now_s();
        }
        self.touched.insert(name);
        self.changed = true;
        Some(svgs)
    }

    /// Keeps what converting `path` produced. Nothing is kept for an empty
    /// result, or one larger than the whole cache may be.
    pub fn put(&mut self, path: &Path, stamp: Stamp, svgs: &[String]) {
        if svgs.is_empty() {
            return;
        }
        let Ok(body) = serde_json::to_vec(svgs) else {
            return;
        };
        if body.len() as u64 > MAX_BYTES {
            self.forget(path);
            return;
        }
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let name = name_of(path);
        let file = self.entry_file(&name);
        let part = self.dir.join(format!("{name}.part"));
        if std::fs::write(&part, &body).is_err() || std::fs::rename(&part, &file).is_err() {
            let _ = std::fs::remove_file(&part);
            self.forget(path);
            return;
        }
        self.index.entries.insert(
            name.clone(),
            Entry {
                path: path.to_path_buf(),
                stamp,
                identity: self.identity.clone(),
                bytes: body.len() as u64,
                used_s: now_s(),
            },
        );
        self.touched.insert(name);
        self.changed = true;
    }

    /// Drops what was kept for `path`: its conversion failed, so the next
    /// scan tries it again.
    pub fn forget(&mut self, path: &Path) {
        let name = name_of(path);
        if self.index.entries.remove(&name).is_some() {
            self.changed = true;
        }
        let _ = std::fs::remove_file(self.entry_file(&name));
    }

    /// Writes the index: entries whose file is gone dropped, then the least
    /// recently used beyond the bounds, and any file in the folder the
    /// index does not name.
    pub fn finish(mut self) {
        let before = self.index.entries.len();
        self.index.entries.retain(|_, e| e.path.is_file());
        let mut by_use: Vec<(String, u64, u64, bool)> = self
            .index
            .entries
            .iter()
            .map(|(n, e)| (n.clone(), e.used_s, e.bytes, self.touched.contains(n)))
            .collect();
        // Newest first, what this scan used before anything else.
        by_use.sort_by(|a, b| b.3.cmp(&a.3).then(b.1.cmp(&a.1)).then(a.0.cmp(&b.0)));
        let (mut total, mut kept) = (0u64, 0usize);
        for (name, _, bytes, _) in by_use {
            if kept < MAX_ENTRIES && total + bytes <= MAX_BYTES {
                total += bytes;
                kept += 1;
            } else {
                self.index.entries.remove(&name);
            }
        }
        if self.index.entries.len() != before {
            self.changed = true;
        }
        if let Ok(files) = std::fs::read_dir(&self.dir) {
            for f in files.flatten() {
                let file_name = f.file_name();
                let Some(file_name) = file_name.to_str() else {
                    continue;
                };
                let stem = file_name
                    .strip_suffix(".json")
                    .or_else(|| file_name.strip_suffix(".part"));
                let Some(stem) = stem.filter(|s| is_ours(s)) else {
                    continue;
                };
                if file_name.ends_with(".part") || !self.index.entries.contains_key(stem) {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        if !self.changed || std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let Ok(body) = serde_json::to_vec(&self.index) else {
            return;
        };
        let part = self.dir.join(format!("{INDEX}.part"));
        if std::fs::write(&part, body).is_err()
            || std::fs::rename(&part, self.dir.join(INDEX)).is_err()
        {
            let _ = std::fs::remove_file(&part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stencil(dir: &Path, name: &str, body: &str) -> (PathBuf, Stamp) {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        let s = Stamp::of(&p).unwrap();
        (p, s)
    }

    fn files_under(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                if e.path().is_dir() {
                    stack.push(e.path());
                } else {
                    out.push(e.path());
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn kept_across_opens_for_the_same_file_and_converter_only() {
        let t = tempfile::tempdir().unwrap();
        let cache_dir = t.path().join("cache");
        let (p, s) = stencil(t.path(), "rack.vss", "one");
        let mut c = Cache::open(&cache_dir, "conv-a".into());
        assert!(c.get(&p, s).is_none());
        c.put(&p, s, &["<svg/>".to_string()]);
        c.finish();
        let mut c = Cache::open(&cache_dir, "conv-a".into());
        assert_eq!(c.get(&p, s), Some(vec!["<svg/>".to_string()]));
        c.finish();
        let mut c = Cache::open(&cache_dir, "conv-b".into());
        assert!(c.get(&p, s).is_none(), "another converter converts again");
        c.finish();
        let mut c = Cache::open(&cache_dir, "conv-a".into());
        let grown = Stamp {
            size: s.size + 1,
            ..s
        };
        assert!(c.get(&p, grown).is_none(), "a changed size");
        let touched = Stamp {
            modified_ns: s.modified_ns + 1,
            ..s
        };
        assert!(c.get(&p, touched).is_none(), "a changed time");
        c.finish();
    }

    #[test]
    fn a_gone_file_s_entry_goes_and_a_forgotten_one_is_not_found() {
        let t = tempfile::tempdir().unwrap();
        let cache_dir = t.path().join("cache");
        let (a, sa) = stencil(t.path(), "a.vss", "a");
        let (b, sb) = stencil(t.path(), "b.vss", "b");
        let mut c = Cache::open(&cache_dir, "x".into());
        c.put(&a, sa, &["<svg>a</svg>".to_string()]);
        c.put(&b, sb, &["<svg>b</svg>".to_string()]);
        c.finish();
        std::fs::remove_file(&a).unwrap();
        Cache::open(&cache_dir, "x".into()).finish();
        let entries = files_under(&cache_dir);
        assert_eq!(entries.len(), 2, "the index and b's entry: {entries:?}");
        let mut c = Cache::open(&cache_dir, "x".into());
        c.forget(&b);
        assert!(c.get(&b, sb).is_none());
        c.finish();
        assert_eq!(files_under(&cache_dir), vec![cache_dir.join(INDEX)]);
    }

    #[test]
    fn no_name_reads_or_writes_outside_the_folder() {
        let t = tempfile::tempdir().unwrap();
        let cache_dir = t.path().join("cache");
        std::fs::create_dir_all(&cache_dir).unwrap();
        let outside = t.path().join("outside.json");
        std::fs::write(&outside, "[\"<svg>planted</svg>\"]").unwrap();
        // Paths full of climbing, separators and the index's own name.
        let names = [
            "../outside.json",
            "..\\..\\outside.json",
            "index.json",
            "a/../../outside",
        ];
        let mut c = Cache::open(&cache_dir, "x".into());
        for n in names {
            let p = t.path().join("lib").join(n);
            let s = Stamp {
                size: 1,
                modified_ns: 1,
            };
            c.put(&p, s, &[format!("<svg>{n}</svg>")]);
            assert_eq!(c.get(&p, s), Some(vec![format!("<svg>{n}</svg>")]));
        }
        drop(c);
        let written = files_under(t.path());
        assert!(
            written
                .iter()
                .all(|f| f.starts_with(&cache_dir) || *f == outside),
            "{written:?}"
        );
        // An index edited to name files of its own choosing is not followed.
        let planted = serde_json::json!({
            "shape": SHAPE,
            "entries": {
                "../outside": { "path": t.path().join("x.vss"), "stamp": { "size": 1, "modified_ns": 1 }, "identity": "x", "bytes": 1, "used_s": 1 }
            }
        });
        std::fs::write(cache_dir.join(INDEX), planted.to_string()).unwrap();
        let mut c = Cache::open(&cache_dir, "x".into());
        assert!(c.index.entries.is_empty());
        assert!(c
            .get(
                &t.path().join("x.vss"),
                Stamp {
                    size: 1,
                    modified_ns: 1
                }
            )
            .is_none());
        c.finish();
        assert_eq!(
            std::fs::read_to_string(&outside).unwrap(),
            "[\"<svg>planted</svg>\"]",
            "left as it was"
        );
    }

    #[test]
    fn bounded_by_size_the_least_recently_used_going_first() {
        let t = tempfile::tempdir().unwrap();
        let cache_dir = t.path().join("cache");
        let mut c = Cache::open(&cache_dir, "x".into());
        let (old, so) = stencil(t.path(), "old.vss", "o");
        c.put(&old, so, &["<svg/>".to_string()]);
        // Made to look long unused, and as large as the bound.
        let n = name_of(&old);
        c.index.entries.get_mut(&n).unwrap().used_s = 1;
        c.index.entries.get_mut(&n).unwrap().bytes = MAX_BYTES;
        c.touched.clear();
        let (new, sn) = stencil(t.path(), "new.vss", "n");
        c.put(&new, sn, &["<svg/>".to_string()]);
        c.finish();
        let mut c = Cache::open(&cache_dir, "x".into());
        assert!(c.get(&old, so).is_none(), "the old one went");
        assert!(c.get(&new, sn).is_some());
        c.finish();
    }
}
