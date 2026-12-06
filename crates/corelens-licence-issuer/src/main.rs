//! Issues Corelens licence files, on the publisher's own machine.
//!
//! ```text
//! corelens-licence-issuer keygen --out <private key file>
//! corelens-licence-issuer issue --key <private key file> --request <request code or file>
//!     --customer <name> --seats <n> --expiry YYYY-MM-DD --id <licence id> --out <file.lic>
//!     [--features a,b] [--issued YYYY-MM-DD]
//! ```
//!
//! `keygen` makes an Ed25519 key pair, writes the private key to the one path
//! given (never inside a git working tree, never over an existing file) and
//! prints the public key, which is what the application embeds. `issue` signs
//! a licence with that private key for the one computer whose request code
//! (or request file, saved from Settings → Licence) the customer sent. This
//! tool is not part of the application and no installer carries it.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use corelens_licence::ed25519_dalek::SigningKey;
use corelens_licence::{
    public_key_text, publisher_key, sign, verify_signed, Date, Licence, MachineCode, Request,
    VERSION,
};

/// The first line of a private key file; the second is the 32-byte seed in
/// base64.
const KEY_FILE_HEADER: &str = "corelens-licence-signing-key v1";

const USAGE: &str = "\
Usage:
  corelens-licence-issuer keygen --out <private key file>
  corelens-licence-issuer issue --key <private key file> --request <request code or file>
      --customer <name> --seats <n> --expiry YYYY-MM-DD --id <licence id> --out <file.lic>
      [--features a,b] [--issued YYYY-MM-DD]

A licence works on one computer: the one whose request code is given with
--request, as the customer copied it from Settings → Licence, or the request
file they saved there. Each computer needs its own licence.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args, Date::today()) {
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String], today: Date) -> Result<String, String> {
    match args.first().map(String::as_str) {
        Some("keygen") => keygen(&Flags::parse(&args[1..], &["out"])?),
        Some("issue") => issue(
            &Flags::parse(
                &args[1..],
                &[
                    "key", "request", "customer", "seats", "expiry", "id", "out", "features",
                    "issued",
                ],
            )?,
            today,
        ),
        Some("help" | "--help" | "-h") | None => Ok(USAGE.to_string()),
        Some(other) => Err(format!("Unknown command “{other}”.\n{USAGE}")),
    }
}

/// `--name value` or `--name=value`, each once, from a fixed list.
#[derive(Debug)]
struct Flags(Vec<(String, String)>);

impl Flags {
    fn parse(args: &[String], allowed: &[&str]) -> Result<Flags, String> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let Some(flag) = args[i].strip_prefix("--") else {
                return Err(format!("“{}” is not a --flag.\n{USAGE}", args[i]));
            };
            let (name, value) = match flag.split_once('=') {
                Some((n, v)) => (n.to_string(), v.to_string()),
                None => {
                    i += 1;
                    let v = args
                        .get(i)
                        .ok_or_else(|| format!("--{flag} needs a value."))?;
                    (flag.to_string(), v.clone())
                }
            };
            if !allowed.contains(&name.as_str()) {
                return Err(format!("--{name} is not a flag of this command.\n{USAGE}"));
            }
            if out.iter().any(|(n, _)| *n == name) {
                return Err(format!("--{name} is given twice."));
            }
            out.push((name, value));
            i += 1;
        }
        Ok(Flags(out))
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn required(&self, name: &str) -> Result<&str, String> {
        self.get(name)
            .ok_or_else(|| format!("--{name} is required.\n{USAGE}"))
    }
}

/// The git working tree `path` would be written into, if any. The folder it
/// would be written into is resolved first, symbolic links and `..` alike, so
/// the tree is the one the file would really land in.
fn git_tree_around(path: &Path) -> Option<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    let folder = absolute.parent()?;
    // The nearest folder that exists, resolved, with the rest put back.
    let (existing, rest) = folder.ancestors().find_map(|a| {
        a.canonicalize()
            .ok()
            .map(|real| (real, folder.strip_prefix(a).unwrap_or(Path::new(""))))
    })?;
    let resolved = existing.join(rest);
    resolved
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Creates `path` with `text`, never over an existing file; on Unix it is
/// readable by its owner alone when `private`.
fn write_new(path: &Path, text: &str, private: bool) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => {
            format!("{} already exists; it is not overwritten.", path.display())
        }
        _ => format!("Cannot create {}: {e}", path.display()),
    })?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

fn keygen(flags: &Flags) -> Result<String, String> {
    let out = Path::new(flags.required("out")?);
    if let Some(tree) = git_tree_around(out) {
        return Err(format!(
            "{} is inside the git working tree {}; the private key is kept out of every repository. \
             Choose a folder outside it.",
            out.display(),
            tree.display()
        ));
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| format!("The system gave no randomness: {e}"))?;
    let key = SigningKey::from_bytes(&seed);
    write_new(
        out,
        &format!("{KEY_FILE_HEADER}\n{}\n", B64.encode(seed)),
        true,
    )?;
    Ok(format!(
        "Private key written to {}. Keep it on this machine and in an offline backup: \
         anyone holding it can issue licences, and without it none can be issued for builds that embed this key.\n\
         Public key: {}\n",
        out.display(),
        public_key_text(&key.verifying_key())
    ))
}

fn read_key(path: &Path) -> Result<SigningKey, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("Cannot read the private key {}: {e}", path.display()))?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some(KEY_FILE_HEADER) {
        return Err(format!(
            "{} is not a licence signing key made by keygen.",
            path.display()
        ));
    }
    let seed = lines
        .next()
        .and_then(|l| B64.decode(l).ok())
        .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
        .ok_or_else(|| {
            format!(
                "{} holds no 32-byte key after its first line.",
                path.display()
            )
        })?;
    Ok(SigningKey::from_bytes(&seed))
}

/// The computer a licence is for, and the label its request gave it: from a
/// request code as typed, or from a request file (or a file holding only the
/// code).
fn read_request(given: &str) -> Result<(MachineCode, Option<String>), String> {
    let code_error = match MachineCode::parse(given) {
        Ok(code) => return Ok((code, None)),
        Err(e) => e,
    };
    let path = Path::new(given);
    if !path.is_file() {
        return Err(format!(
            "--request “{given}” is not a request code ({code_error}) nor a request file."
        ));
    }
    let meta = fs::metadata(path)
        .map_err(|e| format!("Cannot read the request {}: {e}", path.display()))?;
    if meta.len() > 16 * 1024 {
        return Err(format!(
            "{} is far larger than a request file.",
            path.display()
        ));
    }
    let text = fs::read_to_string(path)
        .map_err(|e| format!("Cannot read the request {}: {e}", path.display()))?;
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('{')
    {
        let code = MachineCode::parse(text.trim())
            .map_err(|e| format!("{} holds no request code: {e}.", path.display()))?;
        return Ok((code, None));
    }
    let request =
        Request::parse(&text).map_err(|e| format!("{} cannot be used: {e}.", path.display()))?;
    Ok((request.machine()?, request.label))
}

fn issue(flags: &Flags, today: Date) -> Result<String, String> {
    let key = read_key(Path::new(flags.required("key")?))?;
    let (machine, label) = read_request(flags.required("request")?)?;
    let seats_text = flags.required("seats")?;
    let seats: u32 = seats_text
        .parse()
        .map_err(|_| format!("--seats “{seats_text}” is not a whole number."))?;
    let expiry = Date::parse(flags.required("expiry")?).map_err(|e| format!("--expiry: {e}."))?;
    let issued = match flags.get("issued") {
        Some(d) => Date::parse(d).map_err(|e| format!("--issued: {e}."))?,
        None => today,
    };
    if expiry < today {
        return Err(format!(
            "--expiry {expiry} is already past (today is {today})."
        ));
    }
    let features = match flags.get("features") {
        Some(list) => list
            .split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect(),
        None => Vec::new(),
    };
    let licence = Licence {
        version: VERSION,
        id: flags.required("id")?.to_string(),
        customer: flags.required("customer")?.to_string(),
        seats,
        issued,
        expiry,
        features,
        machine: machine.to_string(),
    };
    let out = Path::new(flags.required("out")?);
    if out.extension().and_then(|e| e.to_str()) != Some("lic") {
        return Err(format!(
            "--out {} must end in .lic, the extension Corelens opens a licence by.",
            out.display()
        ));
    }
    let text = sign(&licence, &key).map_err(|e| format!("Not issued: {e}."))?;
    // What was written is read back the way the application will read it.
    let public = key.verifying_key();
    let read_back = verify_signed(&text, &public).map_err(|e| format!("Not issued: {e}"))?;
    assert_eq!(read_back, licence);
    write_new(out, &text, false)?;

    let matches = public == publisher_key();
    Ok(format!(
        "Licence {} written to {}.\n  customer  {}\n  computer  {}{}\n  seats     {}\n  issued    {}\n  expiry    {}\n  features  {}\n\
         Signed by public key {}{}\n",
        licence.id,
        out.display(),
        licence.customer,
        licence.machine,
        label.map(|l| format!(" ({l})")).unwrap_or_default(),
        licence.seats,
        licence.issued,
        licence.expiry,
        if licence.features.is_empty() { "none named (the licence covers the whole app)".to_string() } else { licence.features.join(", ") },
        public_key_text(&public),
        if matches {
            ", the key this build of Corelens checks against."
        } else {
            ". This is NOT the key this build of Corelens checks against: the application will refuse this licence."
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn flags_are_read_once_each_and_only_the_known_ones() {
        let f = Flags::parse(&args(&["--out", "a", "--id=x"]), &["out", "id"]).unwrap();
        assert_eq!(f.get("out"), Some("a"));
        assert_eq!(f.get("id"), Some("x"));
        assert!(Flags::parse(&args(&["--out", "a", "--out", "b"]), &["out"])
            .unwrap_err()
            .contains("twice"));
        assert!(Flags::parse(&args(&["--private", "a"]), &["out"])
            .unwrap_err()
            .contains("not a flag"));
        assert!(Flags::parse(&args(&["--out"]), &["out"])
            .unwrap_err()
            .contains("needs a value"));
        assert!(Flags::parse(&args(&["out"]), &["out"])
            .unwrap_err()
            .contains("not a --flag"));
    }

    #[test]
    fn a_key_is_not_written_into_a_git_working_tree() {
        let tree = Path::new(env!("CARGO_MANIFEST_DIR"));
        // The source tree is a working tree on a developer's machine; where it
        // was copied without .git, make the marker in a scratch folder.
        let scratch =
            std::env::temp_dir().join(format!("corelens-issuer-git-{}", std::process::id()));
        fs::create_dir_all(scratch.join(".git")).unwrap();
        fs::create_dir_all(scratch.join("sub")).unwrap();
        for out in [scratch.join("key"), scratch.join("sub/key")] {
            let r = run(
                &args(&["keygen", "--out", out.to_str().unwrap()]),
                Date::today(),
            )
            .unwrap_err();
            assert!(r.contains("inside the git working tree"), "{r}");
            assert!(!out.exists());
        }
        // A path through a symbolic link into the tree is inside it.
        #[cfg(unix)]
        {
            let link =
                std::env::temp_dir().join(format!("corelens-issuer-link-{}", std::process::id()));
            let _ = fs::remove_file(&link);
            std::os::unix::fs::symlink(scratch.join("sub"), &link).unwrap();
            let out = link.join("key");
            let r = run(
                &args(&["keygen", "--out", out.to_str().unwrap()]),
                Date::today(),
            );
            fs::remove_file(&link).unwrap();
            assert!(
                r.as_ref()
                    .is_err_and(|e| e.contains("inside the git working tree")),
                "{r:?}"
            );
            assert!(!scratch.join("sub/key").exists());
        }
        // A path that climbs out of the tree with .. is outside it.
        let outside =
            std::env::temp_dir().join(format!("corelens-issuer-outside-{}", std::process::id()));
        // Emptied first: a run that died here, in a process with the same id,
        // left its key behind, and a key is never written over.
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        let climbing = scratch
            .join("sub/../..")
            .join(outside.file_name().unwrap())
            .join("key");
        let r = run(
            &args(&["keygen", "--out", climbing.to_str().unwrap()]),
            Date::today(),
        );
        assert!(r.is_ok(), "{r:?}");
        assert!(outside.join("key").is_file());
        fs::remove_dir_all(&outside).unwrap();
        if tree.ancestors().any(|d| d.join(".git").exists()) {
            assert!(git_tree_around(&tree.join("signing.key")).is_some());
        }
        fs::remove_dir_all(&scratch).unwrap();
    }
}
