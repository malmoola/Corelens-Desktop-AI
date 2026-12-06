//! Where the sidecar opens an OS through a scrapli platform, it fails a
//! reply on that driver's markers as well as the catalog's; the Rust
//! session engine reads the catalog's alone. So the catalog holds a marker
//! inside each of the driver's (recorded in `sessions.json`), and both
//! engines fail the same replies.

use std::path::PathBuf;

use corelens_catalog::load_dir;
use serde_json::Value;

/// The OSes of this check: each opened by the sidecar through the scrapli
/// platform `sessions.json` records under the same name.
const SCRAPLI_DRIVEN: &[&str] = &["hpe_comware", "huawei_vrp", "ruckus_icx"];

#[test]
fn each_driver_marker_holds_one_of_the_catalog_s() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
    let sessions: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("sessions.json")).unwrap()).unwrap();
    let catalogs = load_dir(&dir).unwrap();
    let mut missing = Vec::new();
    for os in SCRAPLI_DRIVEN {
        let catalog = catalogs.iter().find(|c| c.os == *os).unwrap();
        let ours = &catalog.session.failed_when_contains;
        for m in sessions[*os]["failed_when_contains"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
        {
            if !ours.iter().any(|c| m.contains(c.as_str())) {
                missing.push(format!("{os}: {m:?}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "driver markers no catalog marker covers: {missing:#?}"
    );
}
