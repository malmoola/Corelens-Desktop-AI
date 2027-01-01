//! The readers of files and of devices' replies, given damaged input for as
//! long as is asked.
//!
//! Each test takes real samples and damages them: bytes changed, pieces cut,
//! repeated or swapped between samples, numbers out of range, control and
//! wide characters put in. A reader may refuse what it is given; it may not
//! panic, and it may not take long over it.
//!
//! An ordinary test run tries a fixed few hundred inputs, the same each
//! time. To look for longer:
//!
//! ```text
//! CORELENS_FUZZ_SECONDS=600 cargo test -p corelens-desktop-ai file_fuzz
//! ```
//!
//! What a reader failed on is written to `CORELENS_FUZZ_OUT`, or the
//! temporary folder.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// An input that takes longer than this is a failure, and one still running
/// after ten times as long ends the run.
const SLOW: Duration = Duration::from_secs(6);

struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below.max(1) as u64) as usize
    }
}

const ODD: &[&str] = &[
    "",
    "\0",
    "\n",
    "\r",
    "\n\n\n",
    "\t",
    "\u{1b}[2J",
    "\u{8}\u{8}",
    "\u{feff}",
    "\u{202e}",
    "\u{e9}",
    "\u{4e2d}",
    "\u{1f600}",
    "-1",
    "0",
    "4294967296",
    "18446744073709551616",
    "99999999999999999999999999",
    "1e999",
    "NaN",
    "::",
    "0.0.0.0/0",
    "255.255.255.255",
    "192.0.2.1/99",
    "ffff.ffff.ffff",
    "/",
    "-",
    ",",
    "|",
    "%",
    ":",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    "<",
    ">",
    "&#x0;",
    "&amp;",
    "\"",
    "'",
    "                                                                                ",
    "1-4094",
    "4094-1",
    "0-99999999",
];

fn damaged(dice: &mut Dice, all: &[Vec<u8>]) -> Vec<u8> {
    let mut b = all[dice.roll(all.len())].clone();
    for _ in 0..=dice.roll(6) {
        let at = dice.roll(b.len() + 1);
        let to = (at + dice.roll(40) + 1).min(b.len());
        match dice.roll(8) {
            0 if !b.is_empty() => {
                let i = at.min(b.len() - 1);
                b[i] = dice.roll(256) as u8;
            }
            1 => drop(b.drain(at..to)),
            2 | 3 => {
                let odd = ODD[dice.roll(ODD.len())].bytes();
                b.splice(at..if dice.roll(2) == 0 { at } else { to }, odd)
                    .for_each(drop);
            }
            4 => {
                let piece = b[at..to].to_vec();
                for _ in 0..=dice.roll(4) {
                    b.splice(at..at, piece.iter().copied()).for_each(drop);
                }
            }
            5 => {
                let other = &all[dice.roll(all.len())];
                let from = dice.roll(other.len() + 1);
                b.truncate(at);
                b.extend_from_slice(&other[from..]);
            }
            6 => b.truncate(at),
            _ => {
                let mut lines: Vec<&[u8]> = b.split(|c| *c == b'\n').collect();
                let (x, y) = (dice.roll(lines.len()), dice.roll(lines.len()));
                lines.swap(x, y);
                b = lines.join(&b'\n');
            }
        }
        b.truncate(256 * 1024);
    }
    b
}

fn out_dir() -> PathBuf {
    std::env::var_os("CORELENS_FUZZ_OUT").map_or_else(std::env::temp_dir, PathBuf::from)
}

fn keep(target: &str, n: usize, input: &[u8]) -> PathBuf {
    let p = out_dir().join(format!("corelens-fuzz-{target}-{n}"));
    let _ = std::fs::write(&p, input);
    p
}

/// The input a reader is at, and since when.
type Running = Option<(Instant, Vec<u8>)>;

/// Runs `reader` over inputs made by `make` until the time is up.
fn run(
    target: &'static str,
    rounds: usize,
    make: impl Fn(&mut Dice) -> Vec<u8>,
    reader: impl Fn(&[u8]) -> Result<(), String>,
) {
    let seconds: Option<u64> = std::env::var("CORELENS_FUZZ_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok());
    let mut dice = Dice(match seconds {
        Some(_) => {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64
                | 1
        }
        None => 0x5eed_1234_5678_9abc,
    });
    let until = seconds.map(|s| Instant::now() + Duration::from_secs(s));
    let now: Arc<Mutex<Running>> = Arc::default();
    let seen = Arc::downgrade(&now);
    std::thread::spawn(move || {
        while let Some(now) = seen.upgrade() {
            if let Some((since, input)) = &*now.lock().unwrap() {
                if since.elapsed() > SLOW * 10 {
                    let p = keep(target, 999, input);
                    eprintln!("{target} does not finish on {}", p.display());
                    std::process::abort();
                }
            }
            drop(now);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    let mut failed: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut tried = 0usize;
    while until.map_or(tried < rounds, |t| Instant::now() < t) && failed.len() < 20 {
        tried += 1;
        let input = make(&mut dice);
        *now.lock().unwrap() = Some((Instant::now(), input.clone()));
        let began = Instant::now();
        let said = catch_unwind(AssertUnwindSafe(|| reader(&input)));
        let took = began.elapsed();
        *now.lock().unwrap() = None;
        let why = match said {
            Err(e) => Some(format!(
                "panicked: {}",
                e.downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !c.is_ascii_digit())
                    .take(160)
                    .collect::<String>()
            )),
            Ok(Err(e)) => Some(e),
            Ok(Ok(())) if took > SLOW => Some("took too long".to_string()),
            Ok(Ok(())) => None,
        };
        if let Some(why) = why {
            let n = failed.len();
            failed.entry(why).or_insert_with(|| keep(target, n, &input));
        }
    }
    eprintln!(
        "{target}: {tried} inputs, {} kinds of failure",
        failed.len()
    );
    assert!(failed.is_empty(), "{target}: {failed:#?}");
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Every file under `dir` with one of `kinds`, no larger than 64 KB, in an
/// order that is the same each time.
fn samples(dir: &str, kinds: &[&str]) -> Vec<Vec<u8>> {
    let mut paths = Vec::new();
    let mut dirs = vec![repo().join(dir)];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| kinds.contains(&x))
            {
                paths.push(p);
            }
        }
    }
    paths.sort();
    paths
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .filter(|b| b.len() <= 64 * 1024)
        .collect()
}

fn replies() -> Vec<Vec<u8>> {
    let mut all = samples("crates/corelens-discover/fixtures", &["txt", "raw", "json"]);
    all.extend(samples("resources/templates/tests", &["raw"]));
    assert!(all.len() > 400, "{} samples", all.len());
    all
}

type Parts = Vec<(String, Vec<u8>)>;

fn unpacked(bytes: &[u8]) -> Parts {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (f.name().unwrap().to_string(), b)
        })
        .collect()
}

fn packed(parts: &Parts) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in parts {
        z.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(body).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// One part of a package damaged inside an archive that is whole, or the
/// archive itself damaged.
fn package(dice: &mut Dice, whole: &[Parts]) -> Vec<u8> {
    let mut parts = whole[dice.roll(whole.len())].clone();
    if dice.roll(8) == 0 {
        return damaged(dice, &[packed(&parts)]);
    }
    let bodies: Vec<Vec<u8>> = parts.iter().map(|(_, b)| b.clone()).collect();
    let at = dice.roll(parts.len());
    parts[at].1 = damaged(dice, &bodies[at..=at]);
    packed(&parts)
}

fn text(parts: &[(&str, &str)]) -> Parts {
    parts
        .iter()
        .map(|(n, b)| (n.to_string(), b.as_bytes().to_vec()))
        .collect()
}

const DRAWN: &str = r#"<PageContents><Shapes><Shape ID="1" NameU="Router"><Cell N="PinX" V="1"/><Cell N="PinY" V="2"/><Cell N="Width" V="1"/><Cell N="Height" V="1"/><Section N="Property"><Row N="IP"><Cell N="Label" V="IP"/><Cell N="Value" V="192.0.2.1"/></Row></Section><Text>EDGE-RTR1 192.0.2.1</Text></Shape><Shape ID="2" NameU="Switch.4"><Cell N="PinX" V="5"/><Cell N="PinY" V="2"/><Cell N="Width" V="1"/><Cell N="Height" V="1"/><Text>CORE-SW1</Text><Shapes><Shape ID="4"><Text>Gi1/0/1</Text></Shape></Shapes></Shape><Shape ID="3" NameU="Dynamic connector"><Cell N="BeginX" V="1"/><Cell N="BeginY" V="2"/><Cell N="EndX" V="5"/><Cell N="EndY" V="2"/><Cell N="Width" V="4" F="GUARD(EndX-BeginX)"/><Section N="Geometry" IX="0"><Row T="MoveTo" IX="1"><Cell N="X" V="0"/><Cell N="Y" V="0"/></Row><Row T="LineTo" IX="2"><Cell N="X" V="4"/><Cell N="Y" V="0"/></Row></Section><Text>Gi0/0 &lt;&gt; Gi1/0/1</Text></Shape></Shapes><Connects><Connect FromSheet="3" FromCell="BeginX" ToSheet="1" ToCell="PinX"/><Connect FromSheet="3" FromCell="EndX" ToSheet="2" ToCell="PinX"/></Connects></PageContents>"#;

#[test]
fn file_fuzz_visio() {
    let whole = vec![
        unpacked(include_bytes!("../fixtures/blue-box.vsdx")),
        text(&[
            (
                "visio/pages/pages.xml",
                r#"<Pages><Page ID="0" Name="Core"/></Pages>"#,
            ),
            ("visio/pages/page1.xml", DRAWN),
        ]),
    ];
    run(
        "visio",
        300,
        |d| package(d, &whole),
        |b| {
            let _ = corelens_formats::visio_import::import_vsdx(b);
            Ok(())
        },
    );
}

#[test]
fn file_fuzz_visio_page() {
    let all = vec![DRAWN.as_bytes().to_vec()];
    run(
        "visio-page",
        300,
        |d| damaged(d, &all),
        |b| {
            let _ = corelens_formats::visio_import::parse_page(&String::from_utf8_lossy(b), "P");
            Ok(())
        },
    );
}

#[test]
fn file_fuzz_drawio_and_nmap() {
    let all = vec![
        crate::file_properties::DRAWIO.as_bytes().to_vec(),
        crate::file_properties::NMAP.as_bytes().to_vec(),
    ];
    run(
        "drawio-nmap",
        300,
        |d| damaged(d, &all),
        |b| {
            let t = String::from_utf8_lossy(b);
            let _ = corelens_formats::drawio_import::import_drawio(&t);
            let _ = corelens_formats::nmap_import::read_nmap_xml(&t);
            Ok(())
        },
    );
}

#[test]
fn file_fuzz_workbook() {
    let whole = vec![unpacked(include_bytes!(
        "../fixtures/workbook/written.xlsx"
    ))];
    run(
        "workbook",
        200,
        |d| package(d, &whole),
        |b| {
            let _ = crate::spreadsheet::read_xlsx(b);
            let _ = crate::library::extract::from_bytes("xlsx", b);
            Ok(())
        },
    );
}

#[test]
fn file_fuzz_word_and_powerpoint() {
    let whole = vec![text(&[
        (
            "word/document.xml",
            r#"<w:document xmlns:w="w"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>Part A</w:t></w:r></w:p><w:sdt><w:sdtContent><w:p><w:r><w:rPr><w:rFonts w:ascii="Consolas"/></w:rPr><w:t>show version</w:t><w:br/><w:t>show clock</w:t></w:r></w:p></w:sdtContent></w:sdt><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Port</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>VLAN</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#,
        ),
        (
            "word/styles.xml",
            r#"<w:styles xmlns:w="w"><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Normal"><w:name w:val="Normal"/><w:basedOn w:val="Heading1"/></w:style></w:styles>"#,
        ),
        (
            "ppt/slides/slide1.xml",
            r#"<p:sld xmlns:p="p" xmlns:a="a"><p:sp><a:p><a:r><a:t>Title</a:t></a:r></a:p><a:p><a:r><a:t>Point</a:t></a:r></a:p></p:sp></p:sld>"#,
        ),
    ])];
    run(
        "office",
        300,
        |d| package(d, &whole),
        |b| {
            let _ = crate::library::extract::from_bytes("docx", b);
            let _ = crate::library::extract::from_bytes("pptx", b);
            Ok(())
        },
    );
}

/// A PDF of one page with text on it, its table of offsets right.
fn a_pdf() -> Vec<u8> {
    let shown = "BT /F1 12 Tf 72 700 Td (3.2 Routing) Tj 0 -20 Td [(show) -250 (version)] TJ ET";
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".to_string(),
        format!("<</Length {}>>\nstream\n{shown}\nendstream", shown.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding/FirstChar 32/LastChar 34/Widths[278 278 355]>>".to_string(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let table = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1));
    for a in &at {
        out.push_str(&format!("{a:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n",
        at.len() + 1
    ));
    out.into_bytes()
}

#[test]
fn file_fuzz_pdf() {
    let whole = vec![a_pdf()];
    let read = crate::library::extract::from_bytes("pdf", &whole[0]).unwrap();
    assert!(format!("{read:?}").contains("Routing"), "{read:?}");
    run(
        "pdf",
        100,
        |d| damaged(d, &whole),
        |b| {
            let _ = crate::library::extract::from_bytes("pdf", b);
            Ok(())
        },
    );
}

#[test]
fn file_fuzz_text_documents() {
    let all = vec![
        include_bytes!("../../docs/SECURITY-OVERVIEW.md").to_vec(),
        b"<html><head><style>a{}</style></head><body><h1>Part A</h1><table><tr><td>Port</td><td>VLAN</td></tr></table><pre>show version</pre><ul><li>one</li></ul></body></html>".to_vec(),
        b"Name,IP,Notes\nCORE-SW1,192.0.2.1,\"a, b\"\nEDGE-RTR1,192.0.2.2,\"c\"\"d\"\n".to_vec(),
        b"- a: 1\n  b: [1, 2]\n- {\"c\": \"d\"}\n".to_vec(),
    ];
    run(
        "text-documents",
        300,
        |d| damaged(d, &all),
        |b| {
            for kind in ["md", "html", "csv", "tsv", "json", "txt"] {
                let _ = crate::library::extract::from_bytes(kind, b);
            }
            Ok(())
        },
    );
}

/// A licence is accepted only as it was signed: no damage to one, however
/// small, leaves a file that is taken.
#[test]
fn file_fuzz_licence() {
    use corelens_licence::ed25519_dalek::SigningKey;
    let key = SigningKey::from_bytes(&[7; 32]);
    let licence = crate::licence::tests::licence("2099-01-01");
    let whole = corelens_licence::sign(&licence, &key).unwrap();
    let was = corelens_licence::verify_signed(&whole, &key.verifying_key()).unwrap();
    let all = vec![whole.into_bytes()];
    run(
        "licence",
        500,
        |d| damaged(d, &all),
        |b| {
            match corelens_licence::verify_signed(&String::from_utf8_lossy(b), &key.verifying_key())
            {
                // White space and the like around the signed part.
                Ok(read) if format!("{read:?}") != format!("{was:?}") => {
                    Err("a changed licence was accepted".into())
                }
                _ => Ok(()),
            }
        },
    );
}

#[test]
fn file_fuzz_crawl_readers() {
    let all = replies();
    run(
        "crawl-readers",
        60,
        |d| damaged(d, &all),
        |b| {
            crawl_readers(b);
            Ok(())
        },
    );
}

/// The name of every reader a catalog can ask for.
pub(crate) fn collection_readers() -> Vec<&'static str> {
    let source = include_str!("../../crates/corelens-collect/src/readers/mod.rs");
    let names: Vec<&'static str> = source
        .lines()
        .filter_map(|l| {
            l.trim()
                .strip_prefix('"')?
                .split_once("\" =>")
                .map(|(n, _)| n)
        })
        .collect();
    assert!(names.len() > 150, "{}", names.len());
    names
}

#[test]
fn file_fuzz_collection_readers() {
    let names = collection_readers();
    let all = replies();
    run(
        "collection-readers",
        30,
        |d| damaged(d, &all),
        |b| {
            let t = String::from_utf8_lossy(b);
            for n in &names {
                if let Err(e) = corelens_collect::readers::read(n, &t) {
                    if e.contains("stopped on a reply") {
                        return Err(e);
                    }
                }
            }
            let _ = corelens_collect::tables::rows_from_xml(&t);
            Ok(())
        },
    );
}

/// Every template, each given replies of its own kind, damaged.
#[test]
fn file_fuzz_template_readers() {
    let root = repo().join("resources/templates");
    let engine = corelens_catalog::textfsm::Engine::new(root.join("ntc"));
    let mut kinds: Vec<(String, Vec<Vec<u8>>)> = Vec::new();
    for os in std::fs::read_dir(root.join("tests")).unwrap().flatten() {
        for cmd in std::fs::read_dir(os.path()).into_iter().flatten().flatten() {
            let at = cmd.path();
            if !at.is_dir() {
                continue;
            }
            let name = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
            let own = samples(at.strip_prefix(repo()).unwrap().to_str().unwrap(), &["raw"]);
            if !own.is_empty() {
                kinds.push((format!("{}_{}", name(&os.path()), name(&at)), own));
            }
        }
    }
    kinds.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(kinds.len() > 50, "{}", kinds.len());
    run(
        "template-readers",
        150,
        |d| {
            let (name, own) = &kinds[d.roll(kinds.len())];
            let mut b = format!("{name}\n").into_bytes();
            b.extend(damaged(d, own));
            b
        },
        |b| {
            let t = String::from_utf8_lossy(b);
            let (name, raw) = t.split_once('\n').unwrap_or((&t, ""));
            let _ = corelens_collect::run::parse_with_template(&engine, name, &[], raw);
            Ok(())
        },
    );
}

#[test]
fn file_fuzz_probe_readers() {
    let mut all = replies();
    all.push((0..=255u8).collect());
    all.push(vec![0; 300]);
    all.push(b"HTTP/1.1 200 OK\r\nServer: x\r\n\r\n<title>Login</title>".to_vec());
    run(
        "probe-readers",
        200,
        |d| damaged(d, &all),
        |b| {
            probe_readers(b);
            Ok(())
        },
    );
}

/// What a terminal session's log and its plain screen make of any bytes: no
/// control character but the ordinary ones is left in the log.
#[test]
fn file_fuzz_session_output() {
    let mut all = replies();
    all.push(
        b"\x1b]0;name\x07\x1b[31mdown\x1b[0m\x1bP$qm\x1b\\\x1b[6n\x1b[200~x\x1b[201~\r\n".to_vec(),
    );
    all.push(b"\x1b[999999999;999999999H\x1b[999999999A\x1b[999999999L\x1b[999999999@x".to_vec());
    run(
        "session-output",
        200,
        |d| damaged(d, &all),
        |b| {
            let mut log = corelens_discover::sessionlog::SessionLog::new();
            let mut kept = Vec::new();
            for piece in b.chunks(7) {
                kept.extend(log.feed(piece));
            }
            kept.extend(log.finish());
            if kept.contains(&0x1b) {
                return Err("an escape character was written to the log".into());
            }
            let mut screen = corelens_discover::screen::Screen::new(24, 80);
            for piece in b.chunks(11) {
                let _ = screen.feed(piece);
            }
            let _ = (screen.lines(), screen.cursor_line(), screen.cursor());
            Ok(())
        },
    );
}

fn crawl_readers(b: &[u8]) {
    let s = &*String::from_utf8_lossy(b);
    let _ = corelens_discover::arista::model_of(s);
    let _ = corelens_discover::arista::parse_lldp_detail(s);
    let _ = corelens_discover::arista::parse_port_channel_summary(s);
    let _ = corelens_discover::arp::normalise_mac(s);
    let _ = corelens_discover::arp::is_virtual_router_mac(s);
    let _ = corelens_discover::arp::parse_arp_table(s);
    let _ = corelens_discover::arp::parse_arp_table_all(s);
    let _ = corelens_discover::arp::own_virtual_addresses(s);
    let _ = corelens_discover::arubacx::model_of(s);
    let _ = corelens_discover::arubacx::serials_of(s);
    let _ = corelens_discover::arubacx::parse_lldp_neighbor_info_detail(s);
    let _ = corelens_discover::arubacx::parse_mac_address_table(s);
    let _ = corelens_discover::arubasw::is_aruba_table(s);
    let _ = corelens_discover::arubasw::parse_lldp_remote_devices(s);
    let _ = corelens_discover::arubasw::parse_cdp_neighbors(s);
    let _ = corelens_discover::arubasw::parse_mac_address_table(s);
    let _ = corelens_discover::arubasw::parse_vlans(s);
    let _ = corelens_discover::arubasw::is_arubaos_switch(s);
    let _ = corelens_discover::arubasw::parse_trunks(s);
    let _ = corelens_discover::arubasw::parse_show_ip(s);
    let _ = corelens_discover::arubasw::default_gateway(s);
    let _ = corelens_discover::arubasw::parse_interfaces_brief(s);
    let _ = corelens_discover::arubasw::parse_stacking_detail(s);
    let _ = corelens_discover::arubasw::parse_system(s);
    let _ = corelens_discover::arubasw::model_in_modules(s);
    let _ = corelens_discover::asa::model_of(s);
    let _ = corelens_discover::asa::threat_defense_name(s);
    let _ = corelens_discover::asa::cidr_prefixes(s);
    let _ = corelens_discover::backup::check_pattern(s);
    let _ = corelens_discover::backup::stamp_in(s);
    let _ = corelens_discover::backup::safe_component(s);
    let _ = corelens_discover::capture::rewritten_on_read(s);
    let _ = corelens_discover::capture::settled(s);
    let _ = corelens_discover::capture::table_questions(s);
    let _ = corelens_discover::cdp::serial_in_device_id(s);
    let _ = corelens_discover::cdp::short_name(s);
    let _ = corelens_discover::classify::class_from_vendor(s);
    let _ = corelens_discover::cli::find_prompt(s);
    let _ = corelens_discover::cli::prompt_from_line(s);
    let _ = corelens_discover::cli::name_in_version(s);
    let _ = corelens_discover::cli::counts_commands_in_its_prompt(s);
    let _ = corelens_discover::cli::without_command_count(s);
    let _ = corelens_discover::cli::is_paging(s);
    let _ = corelens_discover::cli::visible_text(s);
    let _ = corelens_discover::cli::wants_keypress(s);
    let _ = corelens_discover::cli::accept_notice_at(s);
    let _ = corelens_discover::cli::continuation_reply(s);
    let _ = corelens_discover::cli::readable(s);
    let _ = corelens_discover::cli::strip_paging(s);
    let _ = corelens_discover::cli::command_was_rejected(s);
    let _ = corelens_discover::cli::shell_without_the_program(s);
    let _ = corelens_discover::cli::looks_like_config(s);
    let _ = corelens_discover::cli::missing_last_line(s);
    let _ = corelens_discover::comware::model_of(s);
    let _ = corelens_discover::comware::serials_of(s);
    let _ = corelens_discover::comware::parse_ip_interface_brief(s);
    let _ = corelens_discover::comware::parse_lldp_neighbor_list(s);
    let _ = corelens_discover::comware::parse_mac_address(s);
    let _ = corelens_discover::comware::is_routing_table(s);
    let _ = corelens_discover::comware::parse_routing_table(s);
    let _ = corelens_discover::comware::parse_link_aggregation(s);
    let _ = corelens_discover::counters::parse_interface_counters(s);
    let _ = corelens_discover::cumulus::model_of(s);
    let _ = corelens_discover::cumulus::serials_of(s);
    let _ = corelens_discover::cumulus::parse_ip_addr(s);
    let _ = corelens_discover::cumulus::parse_bridge_fdb(s);
    let _ = corelens_discover::cumulus::parse_bonds(s);
    let _ = corelens_discover::cumulus::parse_net_show_lldp(s);
    let _ = corelens_discover::defaultroute::commands_for(s);
    let _ = corelens_discover::defaultroute::parse_default_route(s);
    let _ = corelens_discover::defaultroute::stated_gateway(s);
    let _ = corelens_discover::defaultroute::parse_default_routes(s);
    let _ = corelens_discover::defaultroute::table_next_hops(s);
    let _ = corelens_discover::dell::detect(s);
    let _ = corelens_discover::dell::model_of(s);
    let _ = corelens_discover::dell::parse_lldp_neighbors(s);
    let _ = corelens_discover::dell::parse_mac_address_table(s);
    let _ = corelens_discover::dell::parse_vlans(s);
    let _ = corelens_discover::dell::parse_port_channel_summary(s);
    let _ = corelens_discover::deviceinfo::questions(s);
    let _ = corelens_discover::deviceinfo::interface_questions(s);
    let _ = corelens_discover::devicelinks::questions(s);
    let _ = corelens_discover::dialect::describes(s);
    let _ = corelens_discover::dialect::identifies(s);
    let _ = corelens_discover::dialect::names_ios(s);
    let _ = corelens_discover::dialect::family_of(s);
    let _ = corelens_discover::dialect::ssh_client_of(s);
    let _ = corelens_discover::dialect::dialect_for(s);
    let _ = corelens_discover::etherchannel::parse_etherchannel_summary(s);
    let _ = corelens_discover::etherchannel::parse_nxos_port_channel_summary(s);
    let _ = corelens_discover::filter::is_private_ip(s);
    let _ = corelens_discover::filter::is_public_ip(s);
    let _ = corelens_discover::fortigate_ipsec::mask_sa_keys(s);
    let _ = corelens_discover::fortigate_ipsec::holds_sa_key(s);
    let _ = corelens_discover::fortigate_ports::parse_virtual_switches(s);
    let _ = corelens_discover::fortigate_ports::parse_aggregate_list(s);
    let _ = corelens_discover::fortigate_ports::parse_aggregate_members(s);
    let _ = corelens_discover::fortigate_wifi::parse_wlac_wtp(s);
    let _ = corelens_discover::fortigate_wifi::parse_wlac_sta(s);
    let _ = corelens_discover::fortios::rejected_command(s);
    let _ = corelens_discover::fortios::parse_system_status(s);
    let _ = corelens_discover::fortios::parse_system_interface(s);
    let _ = corelens_discover::fortios::parse_lldp_summary(s);
    let _ = corelens_discover::fortios::parse_lldp_detail(s);
    let _ = corelens_discover::gaia::serials_of(s);
    let _ = corelens_discover::gaia::model_of(s);
    let _ = corelens_discover::gaia::parse_interfaces_all(s);
    let _ = corelens_discover::hop::failure_when_nothing_follows(s);
    let _ = corelens_discover::huawei::model_of(s);
    let _ = corelens_discover::huawei::serials_of(s);
    let _ = corelens_discover::huawei::parse_ip_interface_brief(s);
    let _ = corelens_discover::huawei::parse_lldp_neighbor_brief(s);
    let _ = corelens_discover::huawei::parse_eth_trunk(s);
    let _ = corelens_discover::ifmacs::parse_interface_macs(s);
    let _ = corelens_discover::imitators::exos_serial(s);
    let _ = corelens_discover::interfaces::parse_ip_interface_brief(s);
    let _ = corelens_discover::junos::model_of(s);
    let _ = corelens_discover::junos::hostname_of(s);
    let _ = corelens_discover::junos::serials_of(s);
    let _ = corelens_discover::junos::parse_interfaces_terse(s);
    let _ = corelens_discover::junos::parse_lldp_neighbors(s);
    let _ = corelens_discover::junos::parse_switching_table(s);
    let _ = corelens_discover::junos::parse_lacp_interfaces(s);
    let _ = corelens_discover::lldp::parse_lldp_detail(s);
    let _ = corelens_discover::lldp::reads_like_a_port(s);
    let _ = corelens_discover::lldp::model_and_version(s);
    let _ = corelens_discover::mac_table::is_tunnel_port(s);
    let _ = corelens_discover::mac_table::parse_mac_table(s);
    let _ = corelens_discover::mac_table::parse_fortiswitch_mac_table(s);
    let _ = corelens_discover::model::model_named(s);
    let _ = corelens_discover::model::written(s);
    let _ = corelens_discover::nvue::json_of(s);
    let _ = corelens_discover::nvue::refused(s);
    let _ = corelens_discover::nvue::is_cumulus(s);
    let _ = corelens_discover::nvue::ports(s);
    let _ = corelens_discover::nvue::neighbours(s);
    let _ = corelens_discover::nvue::vlans(s);
    let _ = corelens_discover::nvue::port_vlans(s);
    let _ = corelens_discover::nvue::stp_ports(s);
    let _ = corelens_discover::nvue::vrfs(s);
    let _ = corelens_discover::nvue::ospf_neighbors(s);
    let _ = corelens_discover::nvue::ospf_router_id(s);
    let _ = corelens_discover::nvue::mlag(s);
    let _ = corelens_discover::nvue::mlag_from_stp(s);
    let _ = corelens_discover::nvue::vxlan(s);
    let _ = corelens_discover::nvue::evpn_on(s);
    let _ = corelens_discover::nvue::parse_interfaces(s);
    let _ = corelens_discover::nvue::parse_bonds(s);
    let _ = corelens_discover::nvue::parse_bond_members(s);
    let _ = corelens_discover::nvue::bridge_domains(s);
    let _ = corelens_discover::nvue::linux_routes(s);
    let _ = corelens_discover::nvue::default_next_hop(s);
    let _ = corelens_discover::onyx::inventory_identity(s);
    let _ = corelens_discover::onyx::parse_lldp_remote(s);
    let _ = corelens_discover::onyx::parse_port_channel_summary(s);
    let _ = corelens_discover::otv::parse_show_otv(s);
    let _ = corelens_discover::otv::parse_adjacency(s);
    let _ = corelens_discover::otv::parse_route(s);
    let _ = corelens_discover::overlay::dialect_for(s);
    let _ = corelens_discover::overlay::parse_source_interface(s);
    let _ = corelens_discover::overlay::parse_vni_table(s);
    let _ = corelens_discover::overlay::parse_peers(s);
    let _ = corelens_discover::overlay::parse_evpn(s);
    let _ = corelens_discover::overlay::parse_evpn_arista(s);
    let _ = corelens_discover::overlay::parse_evpn_junos(s);
    let _ = corelens_discover::panos::model_of(s);
    let _ = corelens_discover::panos::serials_of(s);
    let _ = corelens_discover::panos::parse_interface_all(s);
    let _ = corelens_discover::panos::parse_lldp_neighbors(s);
    let _ = corelens_discover::panos::is_route_table(s);
    let _ = corelens_discover::panos::parse_routes(s);
    let _ = corelens_discover::pathcheck::parse_ios_ping(s);
    let _ = corelens_discover::policyroutes::parse_ip_policy(s);
    let _ = corelens_discover::policyroutes::parse_fortios_policy(s);
    let _ = corelens_discover::release::release_in(s);
    let _ = corelens_discover::release::normalised(s);
    let _ = corelens_discover::release::release_named(s);
    let _ = corelens_discover::release::is_only_a_release(s);
    let _ = corelens_discover::routeros::order_code_of(s);
    let _ = corelens_discover::routeros::serials_of(s);
    let _ = corelens_discover::routeros::parse_ip_address(s);
    let _ = corelens_discover::routeros::parse_neighbors(s);
    let _ = corelens_discover::routeros::parse_bridge_hosts(s);
    let _ = corelens_discover::routeros::is_route_table(s);
    let _ = corelens_discover::routeros::parse_routes(s);
    let _ = corelens_discover::routes::commands_for(s);
    let _ = corelens_discover::routes::parse_routes(s);
    let _ = corelens_discover::routes::default_route_legs(s);
    let _ = corelens_discover::routes::parse_nxos_routes(s);
    let _ = corelens_discover::routes::parse_junos_routes(s);
    let _ = corelens_discover::seeds::parse_seeds(s);
    let _ = corelens_discover::showcmd::check_read_only(s);
    let _ = corelens_discover::showcmd::sections(s);
    let _ = corelens_discover::showcmd::heading_address(s);
    let _ = corelens_discover::snmp::vendor_from_object_id(s);
    let _ = corelens_discover::sonic::model_of(s);
    let _ = corelens_discover::sonic::serials_of(s);
    let _ = corelens_discover::sonic::parse_ip_interfaces(s);
    let _ = corelens_discover::sonic::parse_mac(s);
    let _ = corelens_discover::sonic::parse_portchannels(s);
    let _ = corelens_discover::sonic::parse_lldp_table(s);
    let _ = corelens_discover::ssh::without_os_codes(s);
    let _ = corelens_discover::ssh::login_memory_key(s);
    let _ = corelens_discover::ssh::read_memory_place(s);
    let _ = corelens_discover::stacking::commands_for(s);
    let _ = corelens_discover::stacking::probe_commands_for(s);
    let _ = corelens_discover::stacking::command_rejected(s);
    let _ = corelens_discover::stacking::parse_show_switch(s);
    let _ = corelens_discover::stacking::parse_show_switch_virtual(s);
    let _ = corelens_discover::stacking::parse_stackwise_virtual(s);
    let _ = corelens_discover::stacking::parse_fastpath_stack(s);
    let _ = corelens_discover::stacking::parse_vsf(s);
    let _ = corelens_discover::stacking::parse_vsf_topology(s);
    let _ = corelens_discover::stacking::parse_vsx_status(s);
    let _ = corelens_discover::stacking::parse_virtual_chassis(s);
    let _ = corelens_discover::stacking::parse_any(s);
    let _ = corelens_discover::stp::role_as_printed(s);
    let _ = corelens_discover::stp::state_as_printed(s);
    let _ = corelens_discover::stp::says_it_runs_none(s);
    let _ = corelens_discover::stp::parse_spanning_tree(s);
    let _ = corelens_discover::support::is_configuration(s);
    let _ = corelens_discover::support::is_masked(s);
    let _ = corelens_discover::telnet::login_prompt(s);
    let _ = corelens_discover::telnet::asked_for_a_name(s);
    let _ = corelens_discover::trace::parse_traceroute(s);
    let _ = corelens_discover::trace::parse_ecmp_leg(s);
    let _ = corelens_discover::unifi::is_switch_info(s);
    let _ = corelens_discover::unifi::info(s);
    let _ = corelens_discover::unifi::mca_dump(s);
    let _ = corelens_discover::unifi::lldp(s);
    let _ = corelens_discover::unifi::mac_table(s);
    let _ = corelens_discover::unifi::poe(s);
    let _ = corelens_discover::unifi::system_cfg(s);
    let _ = corelens_discover::unifi::mac_entries(s);
    let _ = corelens_discover::unifi::bindings(s);
    let _ = corelens_discover::unifi::port_vlans(s);
    let _ = corelens_discover::unifi::vlans(s);
    let _ = corelens_discover::unifi::spanning_tree(s);
    let _ = corelens_discover::unifi::gateway_binding(s);
    let _ = corelens_discover::uptime::parse_uptime(s);
    let _ = corelens_discover::vlans::expand_vlan_list(s);
    let _ = corelens_discover::vlans::parse_vlan_brief(s);
    let _ = corelens_discover::vlans::parse_trunks(s);
    let _ = corelens_discover::vlans::parse_interface_status(s);
    let _ = corelens_discover::vrftables::dialect_for(s);
    let _ = corelens_discover::vrftables::is_global(s);
    let _ = corelens_discover::vrftables::parse_vdom_list(s);
    let _ = corelens_discover::vrftables::parse_vrf_table(s);
    let _ = corelens_discover::vrftables::parse_vrf_tables(s);
    let _ = corelens_discover::vyatta::model_of(s);
    let _ = corelens_discover::vyatta::parse_interfaces(s);
    let _ = corelens_discover::vyatta::parse_lldp_detail(s);
    let _ = corelens_discover::wlc::inventory_identity(s);
    let _ = corelens_discover::wlc::aruba_model_of(s);
    let _ = corelens_discover::wlc::aruba_model_in_inventory(s);
    let _ = corelens_discover::wlc::aruba_serials_of(s);
    let _ = corelens_discover::wlc::parse_ap_table(s);
    let _ = corelens_discover::cli::escape_for_reading(b);
    let _ = corelens_discover::telnet::negotiate(b);
    let _ = corelens_discover::telnet::typed(b);
    let _ = corelens_discover::windowshost::says_windows(b);
    let _ = corelens_discover::windowshost::says_server(b);
    let _ = corelens_discover::walkfile::read_walk(s, None);
    let _ = corelens_discover::walkfile::read_walk(s, Some("192.0.2.1"));
}

fn probe_readers(b: &[u8]) {
    let s = &*String::from_utf8_lossy(b);
    let _ = corelens_probe::cert::looks_like_serial(s);
    let _ = corelens_probe::dnsquery::qtype(s);
    let _ = corelens_probe::localnet::parse_proc_route(s);
    let _ = corelens_probe::neighbour::parse_table(s);
    let _ = corelens_probe::neighbour::is_locally_administered(s);
    let _ = corelens_probe::oui::vendor(s);
    let _ = corelens_probe::oui::virtual_router(s);
    let _ = corelens_probe::oui::describe(s);
    let _ = corelens_probe::sweep::parse_cidr(s);
    let _ = corelens_probe::sweep::parse_sweepable_cidr(s);
    let _ = corelens_probe::traceroute::parse_traceroute_output(s);
    let _ = corelens_probe::validate::parse_target(s);
    let _ = corelens_probe::banner::parse_response(b);
    let _ = corelens_probe::cert::read_certificate(b);
    let _ = corelens_probe::certfetch::first_certificate_from_flight(b);
    let _ = corelens_probe::icmp_socket::checksum(b);
    let _ = corelens_probe::names::parse_nbstat(b);
    let _ = corelens_probe::names::parse_mdns_ptr(b);
}
