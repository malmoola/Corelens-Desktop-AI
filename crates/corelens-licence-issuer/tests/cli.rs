//! The issuing tool as it is run: a key pair made, a licence issued with it,
//! and the licence read back the way the application reads it. Every key is
//! made in a scratch folder at run time and removed with it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use corelens_licence::{parse_public_key, verify, Date, MachineCode, Refusal, Request};

/// The computer the licences here are issued for: a made-up machine id.
fn computer() -> MachineCode {
    MachineCode::from_os_id("5c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f")
}

/// The same code with one character typed wrongly.
fn mistyped() -> String {
    let code = computer().to_string();
    let first = &code[..1];
    code.replacen(first, if first == "0" { "1" } else { "0" }, 1)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir =
            std::env::temp_dir().join(format!("corelens-issuer-{name}-{}", std::process::id()));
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
    Command::new(env!("CARGO_BIN_EXE_corelens-licence-issuer"))
        .args(args)
        .output()
        .unwrap()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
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
    Date::from_days_since_epoch(today.days_since_epoch() + 365)
        .unwrap()
        .to_string()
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
        assert_eq!(
            fs::metadata(&key).unwrap().permissions().mode() & 0o777,
            0o600
        );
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
    let licence_path = s.path("example.lic");
    let expiry = next_year();
    let code = computer().to_string();
    let out = tool(&[
        "issue",
        "--key",
        key.to_str().unwrap(),
        "--request",
        &code.to_lowercase(),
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
    assert!(
        said.contains("NOT the key this build of Corelens checks against"),
        "{said}"
    );

    assert!(
        said.contains(&format!("computer  {code}\n")),
        "the report names the computer: {said}"
    );
    let file = fs::read_to_string(&licence_path).unwrap();
    let licence = verify(&file, &public, &computer(), Date::today()).unwrap();
    assert_eq!(licence.machine, code);
    // It is for that computer and no other.
    let other = MachineCode::from_os_id("ffeeddccbbaa99887766554433221100");
    assert_eq!(
        verify(&file, &public, &other, Date::today()),
        Err(Refusal::OtherComputer {
            licence: licence.clone()
        })
    );
    assert_eq!(licence.customer, "Example Networks Ltd");
    assert_eq!(licence.seats, 12);
    assert_eq!(licence.id, "LIC-TEST-0042");
    assert_eq!(licence.expiry.to_string(), expiry);
    assert_eq!(licence.issued, Date::today());
    assert_eq!(licence.features, ["collect", "ai"]);
    // The licence holds no part of the private key.
    let seed = fs::read_to_string(&key)
        .unwrap()
        .lines()
        .nth(1)
        .unwrap()
        .to_string();
    assert!(!file.contains(&seed) && !said.contains(&seed));

    // The application's own key refuses it.
    assert_eq!(
        verify(
            &file,
            &corelens_licence::publisher_key(),
            &computer(),
            Date::today()
        ),
        Err(Refusal::BadSignature)
    );

    // An existing licence file is not overwritten.
    let again = tool(&[
        "issue",
        "--key",
        key.to_str().unwrap(),
        "--request",
        &code,
        "--customer",
        "Other",
        "--seats",
        "1",
        "--expiry",
        &expiry,
        "--id",
        "LIC-TEST-0043",
        "--out",
        licence_path.to_str().unwrap(),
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
    let out_path = s.path("refused.lic");
    let expiry = next_year();
    let code = computer().to_string();
    let base = |seats: &str, expiry: &str, features: &str, customer: &str| -> Vec<String> {
        [
            "issue",
            "--key",
            key.to_str().unwrap(),
            "--request",
            &code,
            "--customer",
            customer,
            "--seats",
            seats,
            "--expiry",
            expiry,
            "--features",
            features,
            "--id",
            "LIC-TEST-0099",
            "--out",
            out_path.to_str().unwrap(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    };
    let cases = [
        (base("0", &expiry, "ai", "Example"), "at least one seat"),
        (base("many", &expiry, "ai", "Example"), "not a whole number"),
        (base("3", "2020-01-01", "ai", "Example"), "already past"),
        (
            base("3", "2027-02-30", "ai", "Example"),
            "not a day of the calendar",
        ),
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
        "issue",
        "--key",
        not_key.to_str().unwrap(),
        "--request",
        &code,
        "--customer",
        "Example",
        "--seats",
        "1",
        "--expiry",
        &expiry,
        "--id",
        "LIC-TEST-0100",
        "--out",
        out_path.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    assert!(
        text(&out).contains("not a licence signing key"),
        "{}",
        text(&out)
    );

    // A required flag left out.
    let out = tool(&["issue", "--key", key.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(text(&out).contains("is required"), "{}", text(&out));
}

/// The flags of a licence for `request`, written to `out`.
fn issue_args<'a>(
    key: &'a str,
    request: Option<&'a str>,
    out: &'a str,
    expiry: &'a str,
) -> Vec<&'a str> {
    let mut a = vec!["issue", "--key", key];
    if let Some(r) = request {
        a.extend(["--request", r]);
    }
    a.extend([
        "--customer",
        "Example Networks Ltd",
        "--seats",
        "1",
        "--expiry",
        expiry,
        "--id",
        "LIC-TEST-0200",
        "--out",
        out,
    ]);
    a
}

#[test]
fn no_licence_is_issued_without_a_request_or_with_a_mistyped_one() {
    let s = Scratch::new("request");
    let key = s.path("signing.key");
    keygen(&key);
    let key = key.to_str().unwrap().to_string();
    let out_path = s.path("refused.lic");
    let out = out_path.to_str().unwrap().to_string();
    let expiry = next_year();

    let none = tool(&issue_args(&key, None, &out, &expiry));
    assert!(!none.status.success());
    assert!(
        text(&none).contains("--request is required"),
        "{}",
        text(&none)
    );

    let typo = mistyped();
    let bad = tool(&issue_args(&key, Some(&typo), &out, &expiry));
    assert!(!bad.status.success());
    assert!(text(&bad).contains("mistyped"), "{}", text(&bad));

    let short = tool(&issue_args(&key, Some("ABCDE-12345"), &out, &expiry));
    assert!(!short.status.success());
    assert!(
        text(&short).contains("not a request code"),
        "{}",
        text(&short)
    );

    // A request file whose code was changed by hand.
    let mut request =
        Request::new(computer(), "2.24.0", Date::today(), Some("Ali's laptop")).unwrap();
    request.code = typo;
    let changed = s.path("changed.request");
    fs::write(&changed, request.to_text()).unwrap();
    let r = tool(&issue_args(
        &key,
        Some(changed.to_str().unwrap()),
        &out,
        &expiry,
    ));
    assert!(!r.status.success());
    assert!(text(&r).contains("mistyped"), "{}", text(&r));

    // A licence file is written as .lic.
    let wrong = s.path("refused.json");
    let r = tool(&issue_args(
        &key,
        Some(&computer().to_string()),
        wrong.to_str().unwrap(),
        &expiry,
    ));
    assert!(!r.status.success());
    assert!(text(&r).contains("must end in .lic"), "{}", text(&r));
    assert!(!wrong.exists() && !out_path.exists());
}

#[test]
fn a_request_file_names_the_computer_and_its_label() {
    let s = Scratch::new("request-file");
    let key = s.path("signing.key");
    let public = parse_public_key(&keygen(&key)).unwrap();
    let key = key.to_str().unwrap().to_string();
    let expiry = next_year();

    let request = Request::new(computer(), "2.24.0", Date::today(), Some("Ali's laptop")).unwrap();
    let request_path = s.path("this-computer.corelens-request");
    fs::write(&request_path, request.to_text()).unwrap();
    let out_path = s.path("ali.lic");
    let r = tool(&issue_args(
        &key,
        Some(request_path.to_str().unwrap()),
        out_path.to_str().unwrap(),
        &expiry,
    ));
    let said = text(&r);
    assert!(r.status.success(), "{said}");
    assert!(
        said.contains(&format!("computer  {} (Ali's laptop)", computer())),
        "{said}"
    );
    let licence = verify(
        &fs::read_to_string(&out_path).unwrap(),
        &public,
        &computer(),
        Date::today(),
    )
    .unwrap();
    assert_eq!(licence.machine, computer().to_string());

    // A plain text file holding only the code, as a customer might send it.
    let code_only = s.path("code.txt");
    fs::write(&code_only, format!("{}\n", computer())).unwrap();
    let second = s.path("second.lic");
    let r = tool(&[
        "issue",
        "--key",
        &key,
        "--request",
        code_only.to_str().unwrap(),
        "--customer",
        "Example Networks Ltd",
        "--seats",
        "1",
        "--expiry",
        &expiry,
        "--id",
        "LIC-TEST-0201",
        "--out",
        second.to_str().unwrap(),
    ]);
    assert!(r.status.success(), "{}", text(&r));
    assert!(verify(
        &fs::read_to_string(&second).unwrap(),
        &public,
        &computer(),
        Date::today()
    )
    .is_ok());
}

#[test]
fn the_usage_says_a_licence_is_for_one_computer() {
    let out = tool(&["help"]);
    let said = text(&out);
    assert!(
        said.contains("--request <request code or file>")
            && said.contains("Each computer needs its own licence"),
        "{said}"
    );
}
