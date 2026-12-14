//! A workbook written by hand: several tables in one .xlsx.
//!
//! The same shape the front end's writer makes: a zip of small XML parts,
//! stored without compression, text inline in its cell. A cell holding text
//! is typed as text, so a value beginning with `=` is shown as typed and
//! never evaluated; the header row is bold, frozen and filtered.

/// A cell: text, or a number a spreadsheet can sum.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    Number(f64),
    Empty,
}

impl From<&str> for Cell {
    fn from(s: &str) -> Self {
        if s.is_empty() {
            Cell::Empty
        } else {
            Cell::Text(s.to_string())
        }
    }
}
impl From<String> for Cell {
    fn from(s: String) -> Self {
        if s.is_empty() {
            Cell::Empty
        } else {
            Cell::Text(s)
        }
    }
}
impl From<&String> for Cell {
    fn from(s: &String) -> Self {
        Cell::from(s.as_str())
    }
}
impl From<Option<String>> for Cell {
    fn from(s: Option<String>) -> Self {
        s.map(Cell::from).unwrap_or(Cell::Empty)
    }
}
impl From<Option<&str>> for Cell {
    fn from(s: Option<&str>) -> Self {
        s.map(Cell::from).unwrap_or(Cell::Empty)
    }
}
impl From<usize> for Cell {
    fn from(n: usize) -> Self {
        Cell::Number(n as f64)
    }
}
impl From<f64> for Cell {
    fn from(n: f64) -> Self {
        if n.is_finite() {
            Cell::Number(n)
        } else {
            Cell::Empty
        }
    }
}
impl From<Option<f64>> for Cell {
    fn from(n: Option<f64>) -> Self {
        n.map(Cell::from).unwrap_or(Cell::Empty)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub name: String,
    /// The header first, then a row per record.
    pub rows: Vec<Vec<Cell>>,
}

const CRC_POLY: u32 = 0xedb8_8320;

fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, slot) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                CRC_POLY ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *slot = c;
    }
    let mut c = 0xffff_ffffu32;
    for b in bytes {
        c = table[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xffff_ffff
}

/// Files as a zip archive, stored without compression. `dos` is the DOS
/// date and time every entry carries, so the same contents give the same bytes.
fn zip_store(files: &[(String, Vec<u8>)], dos: (u16, u16)) -> Vec<u8> {
    let (time, date) = dos;
    let mut out: Vec<u8> = Vec::new();
    let mut dir: Vec<u8> = Vec::new();
    let le16 = |v: &mut Vec<u8>, n: u16| v.extend_from_slice(&n.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, n: u32| v.extend_from_slice(&n.to_le_bytes());
    for (path, bytes) in files {
        let name = path.as_bytes();
        let crc = crc32(bytes);
        let offset = out.len() as u32;
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, 0x0800);
        le16(&mut out, 0);
        le16(&mut out, time);
        le16(&mut out, date);
        le32(&mut out, crc);
        le32(&mut out, bytes.len() as u32);
        le32(&mut out, bytes.len() as u32);
        le16(&mut out, name.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(name);
        out.extend_from_slice(bytes);

        le32(&mut dir, 0x0201_4b50);
        le16(&mut dir, 20);
        le16(&mut dir, 20);
        le16(&mut dir, 0x0800);
        le16(&mut dir, 0);
        le16(&mut dir, time);
        le16(&mut dir, date);
        le32(&mut dir, crc);
        le32(&mut dir, bytes.len() as u32);
        le32(&mut dir, bytes.len() as u32);
        le16(&mut dir, name.len() as u16);
        dir.extend_from_slice(&[0u8; 12]);
        le32(&mut dir, offset);
        dir.extend_from_slice(name);
    }
    let dir_start = out.len() as u32;
    let dir_len = dir.len() as u32;
    out.extend_from_slice(&dir);
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, files.len() as u16);
    le16(&mut out, files.len() as u16);
    le32(&mut out, dir_len);
    le32(&mut out, dir_start);
    le16(&mut out, 0);
    out
}

/// Text as XML character data: the five entities, and none of the control
/// characters XML 1.0 cannot carry.
pub fn xml_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// `0` is `A`, `26` is `AA`.
pub fn column_name(index: usize) -> String {
    let mut n = index as i64;
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        n = n / 26 - 1;
        if n < 0 {
            break;
        }
    }
    s
}

/// Tab names as a spreadsheet allows them: 31 characters, none of
/// `[ ] : * ? / \`, and no two the same.
pub fn sheet_names(wanted: &[String]) -> Vec<String> {
    let mut taken: Vec<String> = Vec::new();
    wanted
        .iter()
        .enumerate()
        .map(|(i, raw)| {
            let cleaned: String = raw
                .chars()
                .map(|c| if "[]:*?/\\".contains(c) { ' ' } else { c })
                .collect();
            let mut base: String = cleaned.trim().chars().take(31).collect();
            if base.is_empty() {
                base = format!("Sheet{}", i + 1);
            }
            let mut name = base.clone();
            let mut n = 2;
            while taken.contains(&name.to_lowercase()) {
                let suffix = format!(" ({n})");
                name = base.chars().take(31 - suffix.len()).collect::<String>() + &suffix;
                n += 1;
            }
            taken.push(name.to_lowercase());
            name
        })
        .collect()
}

fn text_len(c: &Cell) -> usize {
    match c {
        Cell::Text(s) => s.chars().count(),
        Cell::Number(n) => n.to_string().len(),
        Cell::Empty => 0,
    }
}

fn sheet_xml(rows: &[Vec<Cell>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|c| {
            rows.iter()
                .take(500)
                .map(|r| r.get(c).map(text_len).unwrap_or(0) + 2)
                .max()
                .unwrap_or(8)
                .clamp(8, 60)
        })
        .collect();
    let mut body = String::new();
    for (y, r) in rows.iter().enumerate() {
        body.push_str(&format!("<row r=\"{}\">", y + 1));
        for (x, v) in r.iter().enumerate() {
            let cell_ref = format!("{}{}", column_name(x), y + 1);
            let style = if y == 0 { " s=\"1\"" } else { "" };
            match v {
                Cell::Number(n) => body.push_str(&format!("<c r=\"{cell_ref}\"{style}><v>{n}</v></c>")),
                Cell::Text(t) => body.push_str(&format!(
                    "<c r=\"{cell_ref}\"{style} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml_text(t)
                )),
                Cell::Empty => {}
            }
        }
        body.push_str("</row>");
    }
    let last = format!("{}{}", column_name(columns.max(1) - 1), rows.len().max(1));
    let cols = if columns > 0 {
        format!(
            "<cols>{}</cols>",
            widths
                .iter()
                .enumerate()
                .map(|(i, w)| format!(
                    "<col min=\"{0}\" max=\"{0}\" width=\"{w}\" customWidth=\"1\"/>",
                    i + 1
                ))
                .collect::<String>()
        )
    } else {
        String::new()
    };
    let filter = if columns > 0 && rows.len() > 1 {
        format!("<autoFilter ref=\"A1:{last}\"/>")
    } else {
        String::new()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<dimension ref=\"A1:{last}\"/>\
<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>\
{cols}<sheetData>{body}</sheetData>{filter}</worksheet>"
    )
}

const STYLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
<fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills>\
<borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
<cellXfs count=\"2\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/></cellXfs>\
<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>\
</styleSheet>";

/// The DOS time and date of a moment given in milliseconds since the epoch, in UTC.
pub fn dos_time(ms: i64) -> (u16, u16) {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    let time = ((rem / 3600) << 11) | (((rem % 3600) / 60) << 5) | ((rem % 60) >> 1);
    let date = ((year.max(1980) - 1980) << 9) | (month << 5) | day;
    (time as u16, date as u16)
}

/// The sheets as one .xlsx: a tab each, the first row bold and frozen.
pub fn write(sheets: &[Sheet], when_ms: i64) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let names = sheet_names(&sheets.iter().map(|s| s.name.clone()).collect::<Vec<_>>());
    let n = sheets.len();
    let mut files: Vec<(String, Vec<u8>)> = vec![
        (
            "[Content_Types].xml".into(),
            format!(
                "{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
{}</Types>",
                (1..=n).map(|i| format!("<Override PartName=\"/xl/worksheets/sheet{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>")).collect::<String>()
            )
            .into_bytes(),
        ),
        (
            "_rels/.rels".into(),
            format!(
                "{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
            )
            .into_bytes(),
        ),
        (
            "xl/workbook.xml".into(),
            format!(
                "{head}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{}</sheets></workbook>",
                names.iter().enumerate().map(|(i, s)| format!("<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>", xml_text(s), i + 1, i + 1)).collect::<String>()
            )
            .into_bytes(),
        ),
        (
            "xl/_rels/workbook.xml.rels".into(),
            format!(
                "{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}\
<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>",
                (1..=n).map(|i| format!("<Relationship Id=\"rId{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{i}.xml\"/>")).collect::<String>(),
                n + 1
            )
            .into_bytes(),
        ),
        ("xl/styles.xml".into(), STYLES.as_bytes().to_vec()),
    ];
    for (i, s) in sheets.iter().enumerate() {
        files.push((
            format!("xl/worksheets/sheet{}.xml", i + 1),
            sheet_xml(&s.rows).into_bytes(),
        ));
    }
    zip_store(&files, dos_time(when_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn columns_and_tab_names() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
        let names = sheet_names(&[
            "VLAN 10".into(),
            "vlan 10".into(),
            "a/b:c".into(),
            String::new(),
            "x".repeat(40),
        ]);
        assert_eq!(names[0], "VLAN 10");
        assert_eq!(names[1], "vlan 10 (2)");
        assert_eq!(names[2], "a b c");
        assert_eq!(names[3], "Sheet4");
        assert_eq!(names[4].chars().count(), 31);
    }

    #[test]
    fn a_formula_is_kept_as_text_and_markup_is_escaped() {
        let xml = sheet_xml(&[
            vec!["Name".into()],
            vec!["=1+1".into()],
            vec!["<b>&".into()],
        ]);
        assert!(xml.contains("t=\"inlineStr\"><is><t xml:space=\"preserve\">=1+1</t>"));
        assert!(xml.contains("&lt;b&gt;&amp;"));
        assert!(!xml.contains("<f>"));
    }

    #[test]
    fn the_dos_date_of_a_known_moment() {
        // 2026-12-14 10:30:00 UTC
        let (time, date) = dos_time(1_797_244_200_000);
        assert_eq!(date >> 9, 2026 - 1980);
        assert_eq!((date >> 5) & 0xf, 12);
        assert_eq!(date & 0x1f, 14);
        assert_eq!(time >> 11, 10);
        assert_eq!((time >> 5) & 0x3f, 30);
    }

    #[test]
    fn the_workbook_is_a_zip_with_every_part_and_the_same_bytes_each_time() {
        let sheets = vec![Sheet {
            name: "All".into(),
            rows: vec![
                vec!["MAC".into(), "Watts".into()],
                vec!["0000.5e00.5301".into(), 6.5.into()],
            ],
        }];
        let a = write(&sheets, 1_797_244_200_000);
        let b = write(&sheets, 1_797_244_200_000);
        assert_eq!(a, b);
        assert_eq!(&a[..4], &[0x50, 0x4b, 0x03, 0x04]);
        let text = String::from_utf8_lossy(&a);
        for part in [
            "[Content_Types].xml",
            "xl/workbook.xml",
            "xl/styles.xml",
            "xl/worksheets/sheet1.xml",
            "<v>6.5</v>",
        ] {
            assert!(text.contains(part), "{part}");
        }
    }
}
