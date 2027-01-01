//! Data written by a released version opens in this one: its vault, its saved
//! logins, its projects, the keys it kept, and its licence. The files under
//! `fixtures/released-2.36.1` were written by that version's own code from
//! invented values.

use corelens_discover::hostkeys::HostKeyVerdict;

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/released-2.36.1")
        .join(name);
    std::fs::read(path).unwrap()
}

/// The released database, opened as the application opens one at its start.
fn opened() -> (tempfile::TempDir, crate::commands::AppState) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.db");
    let mut file = std::fs::File::create(&path).unwrap();
    let packed = fixture("data.db.gz");
    std::io::copy(
        &mut flate2::read::GzDecoder::new(packed.as_slice()),
        &mut file,
    )
    .unwrap();
    drop(file);
    let conn = crate::db::open(&path).unwrap();
    let state = crate::mcp::roundtrip::app_state_as("SW1", false);
    *state.db.lock().unwrap() = conn;
    (dir, state)
}

#[test]
fn a_released_versions_vault_and_logins_open() {
    let (_dir, state) = opened();
    assert!(crate::vault_commands::unlock(&state, "not the passphrase").is_err());
    crate::vault_commands::unlock(&state, "fixture vault passphrase").unwrap();
    for (id, kind) in [("cred-1", "ssh"), ("cred-windows", "windows")] {
        assert_eq!(
            crate::vault_commands::credential_kind(&state, id).unwrap(),
            kind
        );
    }
    let ssh = crate::vault_commands::ssh_credentials(&state, "cred-1").unwrap();
    assert_eq!(ssh.username, "reader");
    assert_eq!(ssh.secrets(), [crate::mcp::fake_device::PASSWORD]);
    crate::vault_commands::windows_credentials(&state, "cred-windows").unwrap();
}

#[test]
fn a_released_versions_project_opens_as_it_was() {
    let (_dir, state) = opened();
    let conn = state.db.lock().unwrap();
    let package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
    let package = serde_json::to_value(&package).unwrap();
    assert_eq!(package["meta"]["name"], "Example project");
    assert_eq!(
        package["document"]["pages"][0]["nodes"][0]["data"]["label"],
        "SW1"
    );
}

/// A certificate and a host key remembered before are still the ones a
/// device is held to: nobody is asked again, and another is still refused.
#[test]
fn what_a_released_version_remembered_of_a_device_still_holds() {
    let (_dir, state) = opened();
    let store = crate::discovery::load_host_keys(&state).unwrap();
    let store = store.lock().unwrap();
    let key = format!("SHA256:{}", "A".repeat(43));
    assert_eq!(store.check("127.0.0.1", 22, &key), HostKeyVerdict::Known);
    assert!(matches!(
        store.check("127.0.0.1", 22, "SHA256:another"),
        HostKeyVerdict::Changed { .. }
    ));
    assert_eq!(
        store.known("tls:fmc.example.net", 443),
        Some("00112233445566778899aabbccddeeff".repeat(2))
    );
}

#[test]
fn a_licence_issued_for_a_released_version_is_read() {
    let key = corelens_licence::ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    let licence = corelens_licence::verify_signed(
        &String::from_utf8(fixture("fixture.licence")).unwrap(),
        &key.verifying_key(),
    )
    .unwrap();
    assert_eq!(licence, crate::licence::tests::licence("2099-01-01"));
}
