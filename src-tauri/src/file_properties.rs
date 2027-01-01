//! The file readers never panic on what a file holds.
//!
//! A drawing, a scan or a workbook comes from somebody else's machine. Each
//! reader must turn anything at all — random bytes, a zip that is not a
//! workbook, XML cut off mid-element — into a result or an error.

use proptest::prelude::*;

pub(crate) const DRAWIO: &str = r#"<mxfile><diagram name="Core"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="EDGE-RTR1" style="shape=mxgraph.cisco.routers.router;" parent="1" vertex="1"><mxGeometry x="0" y="0" width="60" height="40" as="geometry"/></mxCell><mxCell id="b" value="CORE-SW1" style="shape=mxgraph.networks.switch;" parent="1" vertex="1"><mxGeometry x="200" y="0" width="60" height="40" as="geometry"/></mxCell><mxCell id="e" value="Gi0/0 &lt;&gt; Gi1/0/1" parent="1" source="a" target="b" edge="1"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="100" y="80"/></Array></mxGeometry></mxCell></root></mxGraphModel></diagram></mxfile>"#;

pub(crate) const NMAP: &str = r#"<?xml version="1.0"?><!DOCTYPE nmaprun><nmaprun args="nmap"><host><status state="up"/><address addr="192.0.2.5" addrtype="ipv4"/><hostnames><hostname name="nas1.example.test" type="PTR"/></hostnames><ports><port protocol="tcp" portid="22"><state state="open"/><service name="ssh"/></port></ports><times srtt="175"/></host><runstats><hosts up="1" total="2"/></runstats></nmaprun>"#;

fn cut_and_flip(text: &str, cut: usize, flips: &[(usize, u8)]) -> Vec<u8> {
    let mut b = text.as_bytes().to_vec();
    for (at, v) in flips {
        let i = at % b.len();
        b[i] = *v;
    }
    b.truncate(cut % (b.len() + 1));
    b
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn no_file_reader_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let text = String::from_utf8_lossy(&bytes);
        let _ = corelens_formats::visio_import::import_vsdx(&bytes);
        let _ = crate::spreadsheet::read_xlsx(&bytes);
        let _ = corelens_formats::drawio_import::import_drawio(&text);
        let _ = corelens_formats::nmap_import::read_nmap_xml(&text);
    }

    #[test]
    fn a_damaged_drawing_or_scan_is_an_error_or_a_result(cut in any::<usize>(), flips in prop::collection::vec((any::<usize>(), any::<u8>()), 0..8)) {
        let drawio = cut_and_flip(DRAWIO, cut, &flips);
        let _ = corelens_formats::drawio_import::import_drawio(&String::from_utf8_lossy(&drawio));
        let nmap = cut_and_flip(NMAP, cut, &flips);
        let _ = corelens_formats::nmap_import::read_nmap_xml(&String::from_utf8_lossy(&nmap));
    }

    /// A real zip whose parts are nonsense is refused, not a panic.
    #[test]
    fn a_zip_of_nonsense_is_not_a_workbook_or_a_drawing(parts in prop::collection::vec(("(xl/workbook.xml|xl/_rels/workbook.xml.rels|xl/sharedStrings.xml|xl/worksheets/sheet1.xml|visio/pages/pages.xml|visio/pages/page1.xml)", ".{0,300}"), 1..6)) {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let mut seen = std::collections::HashSet::new();
            for (name, body) in &parts {
                if !seen.insert(name.clone()) {
                    continue;
                }
                z.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let bytes = buf.into_inner();
        let _ = crate::spreadsheet::read_xlsx(&bytes);
        let _ = corelens_formats::visio_import::import_vsdx(&bytes);
    }
}

#[test]
fn the_samples_are_read() {
    assert_eq!(
        corelens_formats::drawio_import::import_drawio(DRAWIO)
            .unwrap()
            .pages[0]
            .links
            .len(),
        1
    );
    assert_eq!(
        corelens_formats::nmap_import::read_nmap_xml(NMAP)
            .unwrap()
            .hosts
            .len(),
        1
    );
}

/// A zip of `files`, as a hostile sender would make one.
fn packed(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        for (name, body) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(body).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

const WORKBOOK: &[u8] =
    br#"<workbook xmlns:r="r"><sheets><sheet name="A" r:id="r1"/></sheets></workbook>"#;
const RELS: &[u8] =
    br#"<Relationships><Relationship Id="r1" Target="worksheets/sheet1.xml"/></Relationships>"#;

/// A drawing of a few hundred kilobytes that unpacks to more than any
/// drawing holds is refused, and not unpacked first.
#[test]
fn a_drawing_that_unpacks_without_end_is_refused() {
    let page = vec![b' '; 90 * 1024 * 1024];
    let bytes = packed(&[
        ("visio/pages/page1.xml", &page),
        ("visio/pages/page2.xml", &page),
        ("visio/pages/page3.xml", &page),
    ]);
    assert!(bytes.len() < 1024 * 1024, "{} bytes", bytes.len());
    let said = corelens_formats::visio_import::import_vsdx(&bytes).unwrap_err();
    assert!(said.contains("unpacks to more than"), "{said}");
}

/// Groups inside groups without end, on a thread with the stack a command
/// runs on: an overflow would end the whole application.
#[test]
fn a_file_nested_without_end_does_not_use_up_the_stack() {
    let deep = 50_000;
    let shapes = format!(
        "<PageContents>{}{}</PageContents>",
        "<Shapes><Shape ID='1'>".repeat(deep),
        "</Shape></Shapes>".repeat(deep)
    );
    let vsdx = packed(&[("visio/pages/page1.xml", shapes.as_bytes())]);
    let body = format!(
        "<w:document xmlns:w='w'><w:body>{}{}</w:body></w:document>",
        "<w:sdt>".repeat(deep),
        "</w:sdt>".repeat(deep)
    );
    let docx = packed(&[("word/document.xml", body.as_bytes())]);
    let arrays = format!("{}{}", "[".repeat(deep), "]".repeat(deep));
    let pdf = format!("%PDF-1.4\n1 0 obj\n{arrays}\nendobj\ntrailer<</Root 1 0 R>>\n%%EOF");
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let _ = corelens_formats::visio_import::import_vsdx(&vsdx);
            let _ = crate::library::extract::from_bytes("docx", &docx);
            let _ = crate::library::extract::from_bytes("pdf", pdf.as_bytes());
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The same of what a device answers in XML, by every reader there is: a
/// reply is the device's own words, and no device may end the application.
#[test]
fn a_reply_nested_without_end_does_not_use_up_the_stack() {
    let names = crate::file_fuzz::collection_readers();
    let replies: Vec<String> = ["entry", "route-table", "rt", "a"]
        .iter()
        .map(|tag| {
            format!(
                "<response status=\"success\"><result>{}x{}</result></response>",
                format!("<{tag} name=\"n\">").repeat(30_000),
                format!("</{tag}>").repeat(30_000)
            )
        })
        .collect();
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            for reply in &replies {
                let _ = corelens_collect::tables::rows_from_xml(reply);
            }
            // Every reader with the first; they read XML the same way.
            for name in names {
                let _ = corelens_collect::readers::read(name, &replies[0]);
            }
            let deep = format!("{}1{}", "[".repeat(50_000), "]".repeat(50_000));
            let _ = corelens_collect::readers::read("nvue_lldp", &deep);
            let _ = serde_json::from_str::<serde_json::Value>(&deep).unwrap_err();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A cell that says it stands in a column no sheet has, a far cell in every
/// row, and one long text shown in every cell: each asks for far more room
/// than the file has bytes.
#[test]
fn a_workbook_cannot_ask_for_more_room_than_one_holds() {
    let both = |sheet: &str, shared: &str| {
        let bytes = packed(&[
            ("xl/workbook.xml", WORKBOOK),
            ("xl/_rels/workbook.xml.rels", RELS),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
            ("xl/sharedStrings.xml", shared.as_bytes()),
        ]);
        (
            crate::spreadsheet::read_xlsx(&bytes).map(|_| ()),
            crate::library::extract::from_bytes("xlsx", &bytes).map(|_| ()),
        )
    };
    let none = "<sst/>";
    let far = "<worksheet><row r='1'><c r='ZZZZZZZZZZZZZZZZ1'><v>1</v></c><c r='ZZZ1'><v>2</v></c></row></worksheet>";
    let (a, b) = both(far, none);
    assert!(a.is_ok() && b.is_ok(), "{a:?} {b:?}");

    let wide = format!(
        "<worksheet>{}</worksheet>",
        "<row><c r='XFD1'><v>1</v></c></row>".repeat(4_000)
    );
    let (a, b) = both(&wide, none);
    assert!(a.is_err() && b.is_err(), "{a:?} {b:?}");

    let long = format!("<sst><si><t>{}</t></si></sst>", "x".repeat(1024 * 1024));
    let many = format!(
        "<worksheet>{}</worksheet>",
        "<row><c r='A1' t='s'><v>0</v></c></row>".repeat(1_000)
    );
    let (a, b) = both(&many, &long);
    assert!(a.is_err() && b.is_err(), "{a:?} {b:?}");
}
