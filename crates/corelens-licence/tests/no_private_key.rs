//! No private key is in the tree: not the private half of the key the
//! application checks licences against, in any of the ways a key is written,
//! and no private key block of our own.
//!
//! The private half of the publisher key is found by what it does rather than
//! how it looks: every 32-byte string written as base64 or hex is taken as an
//! Ed25519 seed, and the public key it makes is compared with the embedded
//! one. Checksums and hashes cannot make that key, so nothing else is caught.

use std::fs;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use corelens_licence::ed25519_dalek::{SigningKey, VerifyingKey};
use corelens_licence::publisher_key;

/// Folders that are build output, installed packages or version control.
const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "dist", ".venv", "harness-logs", "store-shots"];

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
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-')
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

/// Every possible seed written in the text as base64 or hex, with its line.
fn seeds_in(text: &str) -> Vec<(usize, [u8; 32])> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        for token in line.split(|c: char| !is_token_char(c)).filter(|t| t.len() >= 43) {
            if let Some(bytes) = hex(token).or_else(|| b64_any(token)) {
                out.extend(candidates(&bytes).into_iter().map(|c| (n + 1, c)));
            }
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
        let Some(end_of_marker) = after.find("-----") else { break };
        let label = &after[..end_of_marker];
        let body_start = start + 11 + end_of_marker + 5;
        let body_and_rest = &rest[body_start..];
        let body_end = body_and_rest.find("-----END ").unwrap_or(body_and_rest.len());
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
            let next = lines[i + 1..].iter().find(|l| !l.trim().is_empty()).copied().unwrap_or("");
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
            let real = body.is_some_and(|b| b.starts_with(b"openssh-key-v1\0") || is_one_der_sequence(&b));
            if real {
                out.push(format!("line {line}: a {label} block"));
            }
        }
        out.extend(key_files_in(text).into_iter().map(|line| format!("line {line}: a licence signing key file")));
    }
    out
}

fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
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
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    assert!(root.join("Cargo.toml").is_file() && root.join("crates").is_dir(), "{}", root.display());
    let mut files = Vec::new();
    walk(&root, &mut files);
    let public = publisher_key();
    let mut problems = Vec::new();
    let mut scanned = 0;
    for path in &files {
        let Ok(bytes) = fs::read(path) else { continue };
        if bytes.len() > 16 << 20 || bytes[..bytes.len().min(8192)].contains(&0) {
            continue;
        }
        scanned += 1;
        let rel = path.strip_prefix(&root).unwrap();
        let third_party = rel.starts_with(THIRD_PARTY);
        for f in findings(&String::from_utf8_lossy(&bytes), &public, third_party) {
            problems.push(format!("{}: {f}", rel.display()));
        }
    }
    // The walk reached the tree, not an empty folder.
    assert!(scanned > 1000, "only {scanned} files read under {}", root.display());
    assert!(files.iter().any(|p| p.ends_with("crates/corelens-licence/src/key.rs")));
    assert!(problems.is_empty(), "private key material in the tree:\n{}", problems.join("\n"));
}

#[test]
fn the_search_finds_a_key_however_it_is_written() {
    let key = throwaway_key();
    let public = key.verifying_key();
    let seed = key.to_bytes();
    let hex_seed: String = seed.iter().map(|b| format!("{b:02x}")).collect();
    let mut pkcs8 = vec![0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
    pkcs8.extend_from_slice(&seed);
    let pem = format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", STANDARD.encode(&pkcs8));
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
    for text in &written {
        let found = findings(text, &public, false);
        assert!(found.iter().any(|f| f.contains("private half")), "{text}: {found:?}");
    }
    // A key block and a key file of some other key are caught too.
    let other = throwaway_key().verifying_key();
    assert_eq!(findings(&pem, &other, false), vec!["line 1: a PRIVATE KEY block".to_string()]);
    let file = format!("{KEY_FILE_HEADER}\n{}\n", STANDARD.encode(seed));
    assert_eq!(findings(&file, &other, false), vec!["line 1: a licence signing key file".to_string()]);
    let openssh = format!(
        "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----",
        STANDARD.encode(b"openssh-key-v1\0\0\0\0\x04none\0\0\0\x04none")
    );
    assert_eq!(findings(&openssh, &other, false), vec!["line 1: a OPENSSH PRIVATE KEY block".to_string()]);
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
