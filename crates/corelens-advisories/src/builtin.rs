//! The built-in list: the dataset Diagnose carries, matched offline. The
//! matching is Diagnose's own (`corelens_diagnose::advisories`), so a
//! device's verdict is the same here and in a diagnosis.

use corelens_diagnose::advisories as data;
use corelens_diagnose::Library;

use crate::{normalise_severity, Advisory, Identified, SourceId};

/// The built-in advisories affecting a platform at a version.
pub fn affecting(id: &Identified) -> Vec<Advisory> {
    let Some(platform) = id.platform.builtin else {
        return Vec::new();
    };
    from_dataset(&Library::embedded().advisories, platform, &id.version)
}

/// [`affecting`] over a given dataset.
pub fn from_dataset(set: &data::Dataset, platform: &str, version: &str) -> Vec<Advisory> {
    data::affecting(set, platform, version)
        .into_iter()
        .map(|(a, r)| Advisory {
            id: a.id.clone(),
            cves: a.cves.clone(),
            title: a.title.clone(),
            severity: normalise_severity(&a.severity),
            cvss: a.cvss,
            affected: Some(match (&r.from, &r.to) {
                (Some(f), Some(t)) => format!("{f} to {t}"),
                (Some(f), None) => format!("from {f}"),
                _ => format!("train {}", r.train),
            }),
            fixed: r.fixed.iter().cloned().collect(),
            exploited: false,
            source: SourceId::Builtin,
            url: a.url.clone(),
            condition: a.condition.clone(),
        })
        .collect()
}
