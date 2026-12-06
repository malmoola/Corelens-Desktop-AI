//! No private key is in the tree: not the private half of the key the
//! application checks licences against, in any of the ways a key is written,
//! and no private key block of our own.
//!
//! The private half of the publisher key is found by what it does rather than
//! how it looks: every 32-byte string written as base64, hex or a list of
//! bytes, and the raw bytes of every file, binary ones too, are taken as an
//! Ed25519 seed, and the public key it makes is compared with the embedded
//! one. Checksums and hashes cannot make that key, so nothing else is caught.

use std::fs;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use corelens_licence::ed25519_dalek::{SigningKey, VerifyingKey};
use corelens_licence::publisher_key;

/// Folders that are build output, installed packages or version control.
const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    ".venv",
    "harness-logs",
    "store-shots",
];

/// Third-party code carried whole. Its own test vectors include throwaway SSH
/// and PKCS#8 keys, which are not ours; the seed check still covers it.
const THIRD_PARTY: &str = "vendor";

/// The first line of the issuing tool's private key file.
const KEY_FILE_HEADER: &str = concat!("corelens-licence-signing-key", " v1");

fn b64_any(s: &str) -> Option<Vec<u8>> {
    [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|e| e.decode(s).ok())
}

fn hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-')
}

/// The runs of one base64 alphabet in `line`, each with the padding after
/// it, so a value written straight after `NAME=` or `key:` is a run of its
/// own whatever characters the name holds.
fn alphabet_runs(line: &str, alphabet: fn(u8) -> bool) -> Vec<&str> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !alphabet(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && alphabet(b[i]) {
            i += 1;
        }
        let mut end = i;
        while end < b.len() && end - i < 2 && b[end] == b'=' {
            end += 1;
        }
        out.push(&line[start..end]);
        i = end;
    }
    out
}

fn is_standard(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'+' || c == b'/'
}

fn is_url_safe(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// How a list of bytes is written one byte at a time.
#[derive(Clone, Copy)]
enum ByteList {
    /// `0x9d, 0x61`, as source code writes an array.
    Prefixed,
    /// `157, 97`, the same array in decimal.
    Decimal,
    /// `9d:61` or `9d 61`, as OpenSSL and hex dumps print bytes.
    Pairs,
}

/// One byte written at `i` the way `form` writes it, and where it ends.
fn byte_at(b: &[u8], i: usize, form: ByteList) -> Option<(u8, usize)> {
    if i > 0 && is_word(b[i - 1]) {
        return None;
    }
    let digits = |from: usize, max: usize, ok: fn(&u8) -> bool| {
        let n = b[from..].iter().take(max + 1).take_while(|c| ok(c)).count();
        (n >= 1 && n <= max).then_some(from + n)
    };
    let (value, mut end) = match form {
        ByteList::Prefixed => {
            if !(b[i..].starts_with(b"0x") || b[i..].starts_with(b"0X")) {
                return None;
            }
            let end = digits(i + 2, 2, u8::is_ascii_hexdigit)?;
            (
                u8::from_str_radix(std::str::from_utf8(&b[i + 2..end]).ok()?, 16).ok()?,
                end,
            )
        }
        ByteList::Decimal => {
            let end = digits(i, 3, u8::is_ascii_digit)?;
            (
                std::str::from_utf8(&b[i..end]).ok()?.parse::<u8>().ok()?,
                end,
            )
        }
        ByteList::Pairs => {
            let end = digits(i, 2, u8::is_ascii_hexdigit)?;
            if end - i != 2 {
                return None;
            }
            (
                u8::from_str_radix(std::str::from_utf8(&b[i..end]).ok()?, 16).ok()?,
                end,
            )
        }
    };
    if !matches!(form, ByteList::Pairs) && b[end..].starts_with(b"u8") {
        end += 2;
    }
    if end < b.len() && is_word(b[end]) {
        return None;
    }
    Some((value, end))
}

/// The lists of bytes written one at a time in `text`, across lines, each with
/// the line it starts on.
fn byte_lists(text: &str, form: ByteList) -> Vec<(usize, Vec<u8>)> {
    let b = text.as_bytes();
    let separator = |c: u8| {
        c.is_ascii_whitespace() || c == b',' || (matches!(form, ByteList::Pairs) && c == b':')
    };
    let mut out = Vec::new();
    let mut run: Vec<u8> = Vec::new();
    let mut run_line = 1;
    let mut line = 1;
    let mut i = 0;
    while i < b.len() {
        if let Some((value, end)) = byte_at(b, i, form) {
            if run.is_empty() {
                run_line = line;
            }
            run.push(value);
            i = end;
            while i < b.len() && separator(b[i]) {
                line += usize::from(b[i] == b'\n');
                i += 1;
            }
            continue;
        }
        if run.len() >= 32 {
            out.push((run_line, std::mem::take(&mut run)));
        }
        run.clear();
        line += usize::from(b[i] == b'\n');
        i += 1;
    }
    if run.len() >= 32 {
        out.push((run_line, run));
    }
    out
}

/// The 32-byte values in `bytes` that could be an Ed25519 seed: all of a
/// 32-byte value, the first half of a 64-byte one (a seed followed by its
/// public key), the OCTET STRING of 32 that PKCS#8 wraps a seed in, and the
/// 64-byte string an OpenSSH key file keeps seed and public key in.
fn candidates(bytes: &[u8]) -> Vec<[u8; 32]> {
    let mut out = Vec::new();
    if bytes.len() == 32 || bytes.len() == 64 {
        out.push(bytes[..32].try_into().unwrap());
    }
    for i in 0..bytes.len() {
        let rest = &bytes[i..];
        if rest.len() >= 34 && rest[0] == 0x04 && rest[1] == 0x20 {
            out.push(rest[2..34].try_into().unwrap());
        }
        if rest.len() >= 68 && rest[..4] == [0, 0, 0, 0x40] {
            out.push(rest[4..36].try_into().unwrap());
        }
    }
    out
}

/// Every possible seed written in the text as base64, hex or a list of
/// bytes, with its line.
fn seeds_in(text: &str) -> Vec<(usize, [u8; 32])> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let hex_runs = alphabet_runs(line, |c| c.is_ascii_hexdigit());
        let tokens = alphabet_runs(line, is_standard)
            .into_iter()
            .chain(alphabet_runs(line, is_url_safe))
            .chain(line.split(|c: char| !is_token_char(c)));
        for token in tokens.filter(|t| t.len() >= 43) {
            if let Some(bytes) = b64_any(token) {
                out.extend(candidates(&bytes).into_iter().map(|c| (n + 1, c)));
            }
        }
        for token in hex_runs.into_iter().filter(|t| t.len() >= 64) {
            if let Some(bytes) = hex(token.trim_end_matches('=')) {
                out.extend(candidates(&bytes).into_iter().map(|c| (n + 1, c)));
            }
        }
    }
    for form in [ByteList::Prefixed, ByteList::Decimal, ByteList::Pairs] {
        for (line, bytes) in byte_lists(text, form) {
            let mut found = candidates(&bytes);
            // A seed inside a longer list, a short one being any 32 in a row.
            if bytes.len() <= 256 {
                found.extend(bytes.windows(32).map(|w| <[u8; 32]>::try_from(w).unwrap()));
            }
            out.extend(found.into_iter().map(|c| (line, c)));
        }
    }
    out
}

/// Whether `bytes` is exactly one DER SEQUENCE, as a PKCS#1, PKCS#8 or SEC1
/// private key is; a made-up body that begins like one is not.
fn is_one_der_sequence(bytes: &[u8]) -> bool {
    if bytes.len() < 2 || bytes[0] != 0x30 {
        return false;
    }
    let (len, head) = match bytes[1] {
        l if l < 0x80 => (usize::from(l), 2),
        0x81 if bytes.len() > 2 => (usize::from(bytes[2]), 3),
        0x82 if bytes.len() > 3 => ((usize::from(bytes[2]) << 8) | usize::from(bytes[3]), 4),
        _ => return false,
    };
    head + len == bytes.len()
}

/// Private key blocks with the body each decodes to, where it does.
fn key_blocks_in(text: &str) -> Vec<(usize, String, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut offset = 0;
    while let Some(start) = rest.find("-----BEGIN ") {
        let after = &rest[start + 11..];
        let Some(end_of_marker) = after.find("-----") else {
            break;
        };
        let label = &after[..end_of_marker];
        let body_start = start + 11 + end_of_marker + 5;
        let body_and_rest = &rest[body_start..];
        let body_end = body_and_rest
            .find("-----END ")
            .unwrap_or(body_and_rest.len());
        if label.ends_with("PRIVATE KEY") {
            let body: String = body_and_rest[..body_end]
                .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
                .filter(|run| run.len() >= 16)
                .collect();
            let line = text[..offset + start].lines().count() + 1;
            out.push((line, label.to_string(), b64_any(&body)));
        }
        offset += body_start + body_end;
        rest = &rest[body_start + body_end..];
    }
    out
}

/// The issuing tool's key file, header and seed, pasted anywhere.
fn key_files_in(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(pos) = line.find(KEY_FILE_HEADER) {
            let same_line = &line[pos + KEY_FILE_HEADER.len()..];
            let next = lines[i + 1..]
                .iter()
                .find(|l| !l.trim().is_empty())
                .copied()
                .unwrap_or("");
            let has_seed = [same_line, next].iter().any(|t| {
                t.split(|c: char| !is_token_char(c))
                    .any(|tok| b64_any(tok).is_some_and(|b| b.len() == 32))
            });
            if has_seed {
                out.push(i + 1);
            }
        }
    }
    out
}

/// What in `text` is private key material, `public` being the key whose
/// private half must not appear.
fn findings(text: &str, public: &VerifyingKey, third_party: bool) -> Vec<String> {
    let blocks = key_blocks_in(text);
    let mut seeds = seeds_in(text);
    for (line, _, body) in &blocks {
        if let Some(body) = body {
            seeds.extend(candidates(body).into_iter().map(|c| (*line, c)));
        }
    }
    let mut out: Vec<String> = seeds
        .into_iter()
        .filter(|(_, seed)| SigningKey::from_bytes(seed).verifying_key() == *public)
        .map(|(line, _)| format!("line {line}: the private half of the licence key"))
        .collect();
    out.dedup();
    if !third_party {
        // A block is a key when its body is one: an OpenSSH key, or a DER
        // structure of exactly its length. Fixtures that borrow the markers
        // around a made-up body are not keys.
        for (line, label, body) in blocks {
            let real =
                body.is_some_and(|b| b.starts_with(b"openssh-key-v1\0") || is_one_der_sequence(&b));
            if real {
                out.push(format!("line {line}: a {label} block"));
            }
        }
        out.extend(
            key_files_in(text)
                .into_iter()
                .map(|line| format!("line {line}: a licence signing key file")),
        );
    }
    out
}

/// What in a file's bytes is private key material. The bytes themselves are
/// searched as a raw seed, a seed and its public key, or a DER key; a binary
/// file's text, which holds no key block of ours, only for the seed.
fn file_findings(bytes: &[u8], public: &VerifyingKey, third_party: bool) -> Vec<String> {
    let binary = bytes[..bytes.len().min(8192)].contains(&0);
    let mut out = findings(
        &String::from_utf8_lossy(bytes),
        public,
        third_party || binary,
    );
    if candidates(bytes)
        .iter()
        .any(|seed| SigningKey::from_bytes(seed).verifying_key() == *public)
    {
        out.push("the file's bytes: the private half of the licence key".to_string());
    }
    out
}

fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            let name = entry.file_name();
            if !SKIP_DIRS.iter().any(|s| name == *s) {
                walk(&path, files);
            }
        } else if kind.is_file() {
            files.push(path);
        }
        // Symbolic links are not followed: they point outside the tree.
    }
}

fn throwaway_key() -> SigningKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("the system has randomness");
    SigningKey::from_bytes(&seed)
}

#[test]
fn the_tree_holds_no_private_key() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    assert!(
        root.join("Cargo.toml").is_file() && root.join("crates").is_dir(),
        "{}",
        root.display()
    );
    let mut files = Vec::new();
    walk(&root, &mut files);
    let public = publisher_key();
    let mut problems = Vec::new();
    let mut scanned = 0;
    for path in &files {
        let Ok(bytes) = fs::read(path) else { continue };
        if bytes.len() > 16 << 20 {
            continue;
        }
        scanned += 1;
        let rel = path.strip_prefix(&root).unwrap();
        let third_party = rel.starts_with(THIRD_PARTY);
        for f in file_findings(&bytes, &public, third_party) {
            problems.push(format!("{}: {f}", rel.display()));
        }
    }
    // The walk reached the tree, not an empty folder.
    assert!(
        scanned > 1000,
        "only {scanned} files read under {}",
        root.display()
    );
    assert!(files
        .iter()
        .any(|p| p.ends_with("crates/corelens-licence/src/key.rs")));
    assert!(
        problems.is_empty(),
        "private key material in the tree:\n{}",
        problems.join("\n")
    );
}

#[test]
fn the_search_finds_a_key_however_it_is_written() {
    let key = throwaway_key();
    let public = key.verifying_key();
    let seed = key.to_bytes();
    let hex_seed: String = seed.iter().map(|b| format!("{b:02x}")).collect();
    let mut pkcs8 = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    pkcs8.extend_from_slice(&seed);
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        STANDARD.encode(&pkcs8)
    );
    let mut seed_and_public = seed.to_vec();
    seed_and_public.extend_from_slice(public.as_bytes());

    let written = [
        format!("const SEED: &str = \"{}\";", STANDARD.encode(seed)),
        format!("seed = {}", URL_SAFE_NO_PAD.encode(seed)),
        format!("let k = hex!(\"{hex_seed}\");"),
        format!("let k = \"{}\";", hex_seed.to_uppercase()),
        format!("secret: {}", STANDARD.encode(&seed_and_public)),
        pem.clone(),
        format!("{KEY_FILE_HEADER}\n{}\n", STANDARD.encode(seed)),
    ];
    let prefixed: Vec<String> = seed.iter().map(|b| format!("0x{b:02x}")).collect();
    let decimal: Vec<String> = seed.iter().map(|b| b.to_string()).collect();
    let colons: Vec<String> = seed.iter().map(|b| format!("{b:02x}")).collect();
    let written = written.into_iter().chain([
        // Assignments with no spaces, as .env files, shell and INI write them.
        format!("LICENCE_SIGNING_SEED={}", STANDARD.encode(seed)),
        format!("export CORELENS-SEED={}", URL_SAFE.encode(seed)),
        format!("key={}", URL_SAFE_NO_PAD.encode(seed)),
        format!("seed_hex=0x{hex_seed}"),
        // Byte arrays as source code writes them, on one line or several.
        format!("const SEED: [u8; 32] = [{}];", prefixed.join(", ")),
        format!(
            "const SEED: [u8; 32] = [\n    {},\n    {},\n];",
            prefixed[..16].join(", "),
            prefixed[16..].join(", ")
        ),
        format!("let seed = [{}];", decimal.join(",")),
        format!("seed = bytes([{}u8])", decimal.join("u8, ")),
        // What `openssl pkey -text -noout` prints, wrapped over lines.
        format!(
            "ED25519 Private-Key:\npriv:\n    {}:\n    {}:\n    {}\npub:\n    00:11\n",
            colons[..15].join(":"),
            colons[15..30].join(":"),
            colons[30..].join(":")
        ),
    ]);
    for text in written {
        let found = findings(&text, &public, false);
        assert!(
            found.iter().any(|f| f.contains("private half")),
            "{text}: {found:?}"
        );
    }
    // Binary files: the raw seed (with a NUL in it), a seed and its public
    // key, and a PKCS#8 DER file, which always holds a NUL.
    let mut with_nul = seed;
    with_nul[3] = 0;
    let nul_public = SigningKey::from_bytes(&with_nul).verifying_key();
    assert!(!file_findings(&with_nul, &nul_public, false).is_empty());
    assert!(!file_findings(&seed, &public, false).is_empty());
    assert!(!file_findings(&seed_and_public, &public, false).is_empty());
    assert!(!file_findings(&pkcs8, &public, false).is_empty());
    assert!(!file_findings(&pkcs8, &public, true).is_empty());
    // A key block and a key file of some other key are caught too.
    let other = throwaway_key().verifying_key();
    assert_eq!(
        findings(&pem, &other, false),
        vec!["line 1: a PRIVATE KEY block".to_string()]
    );
    let file = format!("{KEY_FILE_HEADER}\n{}\n", STANDARD.encode(seed));
    assert_eq!(
        findings(&file, &other, false),
        vec!["line 1: a licence signing key file".to_string()]
    );
    let openssh = format!(
        "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----",
        STANDARD.encode(b"openssh-key-v1\0\0\0\0\x04none\0\0\0\x04none")
    );
    assert_eq!(
        findings(&openssh, &other, false),
        vec!["line 1: a OPENSSH PRIVATE KEY block".to_string()]
    );
    // Third-party code is held only to the seed check.
    assert!(findings(&pem, &other, true).is_empty());
    assert!(!findings(&pem, &public, true).is_empty());
}

#[test]
fn the_search_leaves_alone_what_is_not_a_key() {
    let public = throwaway_key().verifying_key();
    let not_keys = [
        // A checksum, as Cargo.lock writes them.
        "checksum = \"6ebaa1a2bf1290ab3bfe5a7b771d050ebffab2711c19a81691c683a5144a25de\"",
        // An integrity hash, as package-lock.json writes them.
        "\"integrity\": \"sha512-Z0Ni7Kg5VqvAprIKxyq2s2hDWzUr7CJ8hCH1JdK4Ue2s+B2uK5RkHl3nqwhNeK+t1QIG3ZgmAQ8hqh0JkRxOaw==\"",
        // Redaction fixtures that borrow the markers with a made-up body.
        "-----BEGIN RSA PRIVATE KEY-----\nMIIEfixturefixturefixturefixturefixture\nfixturefixturefixturefixturefixture==\n-----END RSA PRIVATE KEY-----",
        "\"-----BEGIN ENCRYPTED PRIVATE KEY-----\\r\\n\",\n\"FIXTUREFAKEKEYBODYFIXTUREFAKEKEYBODYFIXTUREFAKEKEYBODYFIXTUREAAAA\\r\\n\",\n\"-----END ENCRYPTED PRIVATE KEY-----\"",
        "-----BEGIN OPENSSH PRIVATE KEY-----\nfixture-not-a-real-key\n-----END OPENSSH PRIVATE KEY-----",
        // The public key itself, and the key file's header with no seed.
        corelens_licence::PUBLISHER_KEY,
        "const HEADER: &str = \"corelens-licence-signing-key v1\";",
    ];
    for text in not_keys {
        assert!(findings(text, &public, false).is_empty(), "{text}");
    }
}
