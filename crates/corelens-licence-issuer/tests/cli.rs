//! The issuing tool as it is run: a key pair made, a licence issued with it,
//! and the licence read back the way the application reads it. Every key is
//! made in a scratch folder at run time and removed with it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use corelens_licence::{parse_public_key, verify, Date, Refusal};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("corelens-issuer-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tool(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_corelens-licence-issuer")).args(args).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn keygen(at: &Path) -> String {
    let out = tool(&["keygen", "--out", at.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out));
    let stdout = String::from_utf8(out.stdout).unwrap();
    stdout
        .lines()
        .find_map(|l| l.strip_prefix("Public key: "))
        .expect("keygen prints the public key")
        .to_string()
}

fn next_year() -> String {
    let today = Date::today();
    Date::from_days_since_epoch(today.days_since_epoch() + 365).unwrap().to_string()
}

#[test]
fn a_key_pair_is_made_and_the_private_half_stays_in_its_file() {
    let s = Scratch::new("keygen");
    let key = s.path("signing.key");
    let public = keygen(&key);
    assert!(parse_public_key(&public).is_ok(), "{public}");
    let written = fs::read_to_string(&key).unwrap();
    let mut lines = written.lines();
    assert_eq!(lines.next(), Some("corelens-licence-signing-key v1"));
    let seed = lines.next().unwrap();
    assert_eq!(seed.len(), 44);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // Run again at the same path: refused, and the key is not replaced.
    let again = tool(&["keygen", "--out", key.to_str().unwrap()]);
    assert!(!again.status.success());
    assert!(text(&again).contains("already exists"), "{}", text(&again));
    assert_eq!(fs::read_to_string(&key).unwrap(), written);

    // A second key pair is a different one.
    assert_ne!(keygen(&s.path("other.key")), public);
}

#[test]
fn a_licence_is_issued_and_reads_back_as_issued() {
    let s = Scratch::new("issue");
    let key = s.path("signing.key");
    let public = parse_public_key(&keygen(&key)).unwrap();
    let licence_path = s.path("example.licence");
    let expiry = next_year();
    let out = tool(&[
        "issue",
        "--key",
        key.to_str().unwrap(),
        "--customer",
        "Example Networks Ltd",
        "--seats",
        "12",
        "--expiry",
        &expiry,
        "--features",
        "collect, ai",
        "--id",
        "LIC-TEST-0042",
        "--out",
        licence_path.to_str().unwrap(),
    ]);
    let said = text(&out);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("Licence LIC-TEST-0042 written"), "{said}");
    // A throwaway key is not the one the application checks against, and the
    // tool says so rather than letting a useless licence go out.
    assert!(said.contains("NOT the key this build of Corelens checks against"), "{said}");

    let file = fs::read_to_string(&licence_path).unwrap();
    let licence = verify(&file, &public, Date::today()).unwrap();
    assert_eq!(licence.customer, "Example Networks Ltd");
    assert_eq!(licence.seats, 12);
    assert_eq!(licence.id, "LIC-TEST-0042");
    assert_eq!(licence.expiry.to_string(), expiry);
    assert_eq!(licence.issued, Date::today());
    assert_eq!(licence.features, ["collect", "ai"]);
    // The licence holds no part of the private key.
    let seed = fs::read_to_string(&key).unwrap().lines().nth(1).unwrap().to_string();
    assert!(!file.contains(&seed) && !said.contains(&seed));

    // The application's own key refuses it.
    assert_eq!(
        verify(&file, &corelens_licence::publisher_key(), Date::today()),
        Err(Refusal::BadSignature)
    );

    // An existing licence file is not overwritten.
    let again = tool(&[
        "issue", "--key", key.to_str().unwrap(), "--customer", "Other", "--seats", "1", "--expiry", &expiry,
        "--id", "LIC-TEST-0043", "--out", licence_path.to_str().unwrap(),
    ]);
    assert!(!again.status.success());
    assert!(text(&again).contains("already exists"), "{}", text(&again));
    assert_eq!(fs::read_to_string(&licence_path).unwrap(), file);
}

#[test]
fn what_would_make_a_bad_licence_is_refused_before_anything_is_written() {
    let s = Scratch::new("refuse");
    let key = s.path("signing.key");
    keygen(&key);
    let out_path = s.path("refused.licence");
    let expiry = next_year();
    let base = |seats: &str, expiry: &str, features: &str, customer: &str| -> Vec<String> {
        [
            "issue", "--key", key.to_str().unwrap(), "--customer", customer, "--seats", seats, "--expiry", expiry,
            "--features", features, "--id", "LIC-TEST-0099", "--out", out_path.to_str().unwrap(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    };
    let cases = [
        (base("0", &expiry, "ai", "Example"), "at least one seat"),
        (base("many", &expiry, "ai", "Example"), "not a whole number"),
        (base("3", "2020-01-01", "ai", "Example"), "already past"),
        (base("3", "2027-02-30", "ai", "Example"), "not a day of the calendar"),
        (base("3", &expiry, "AI", "Example"), "lower-case"),
        (base("3", &expiry, "ai", " "), "customer is empty"),
    ];
    for (args, why) in cases {
        let out = tool(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(!out.status.success(), "{why}");
        assert!(text(&out).contains(why), "{why}: {}", text(&out));
        assert!(!out_path.exists(), "{why}");
    }

    // A file that is not a key made by keygen.
    let not_key = s.path("not.key");
    fs::write(&not_key, "something else\n").unwrap();
    let out = tool(&[
        "issue", "--key", not_key.to_str().unwrap(), "--customer", "Example", "--seats", "1", "--expiry", &expiry,
        "--id", "LIC-TEST-0100", "--out", out_path.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    assert!(text(&out).contains("not a licence signing key"), "{}", text(&out));

    // A required flag left out.
    let out = tool(&["issue", "--key", key.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(text(&out).contains("is required"), "{}", text(&out));
}
