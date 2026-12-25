//! The diagram as a Visio drawing.
//!
//! Colleagues who do not have Corelens still have Visio, and a picture they
//! cannot edit is worth much less than a drawing they can. A `.vsdx` is an
//! OPC package — a zip of XML parts with relationship files pointing at each
//! other — and Visio offers to repair one whose parts do not agree. This
//! writes a complete set:
//!
//! - the content types and the package relationships, with the document
//!   properties (`docProps/app.xml` and `core.xml`);
//! - the document, holding the style sheet every shape refers to;
//! - the masters: one per device type, in a plain box of our own, named so
//!   that the importer reads the type back off it, and a dynamic connector;
//! - a page part for every page, holding zones, devices, notes and the
//!   connectors between devices.
//!
//! Every device carries connection points — the midpoints of its sides, its
//! corners, and any point a link is drawn to — and every connector is glued
//! to one of those points at each end, with the formulas and triggers
//! Visio's own dynamic connector uses. Moving a device in Visio takes its
//! links with it. A link routed by hand keeps its route: the connector runs
//! through the same bends, and is left alone until a device it is glued to
//! moves.
//!
//! Units: Visio works in inches with the origin at the *bottom* left; the
//! diagram is in pixels from the top left. Both conversions happen here, in
//! one place, so nothing downstream has to remember which way up a page is.

use std::collections::HashMap;
use std::fmt::Write as _;

/// One row of Shape Data: what Visio shows in its Shape Data window.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioDatum {
    pub label: String,
    pub value: String,
}

/// A device to draw: a box with a name, in diagram pixels from the top left.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioShape {
    pub id: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The device type (`core-switch`, `firewall`, …). Each type is drawn
    /// from a master of its own; empty is a generic device.
    #[serde(default)]
    pub device_type: String,
    /// Lines written under the name: an address, a model.
    #[serde(default)]
    pub caption: Vec<String>,
    /// `#rrggbb`; anything else is left to the style sheet.
    #[serde(default)]
    pub fill: String,
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub data: Vec<VisioDatum>,
    /// Where the device's drawing sits, in diagram pixels from the shape's
    /// top left: `[x, y, width, height]`. The drawing is its type's glyph,
    /// or its picture where it has one; without a place it has neither.
    #[serde(default)]
    pub icon: Option<[f64; 4]>,
    /// Whether the shape's box is drawn, as a card's is. A device drawn as
    /// a glyph stands on the page without one. Absent is drawn.
    #[serde(default)]
    pub outline: Option<bool>,
    /// The id of the picture it is drawn with, one of the drawing's
    /// `images`; empty for its type's glyph.
    #[serde(default)]
    pub image: String,
    /// How its name is written, where it is styled; the drawing's own
    /// default otherwise. The lines under the name keep the default.
    #[serde(default)]
    pub font: Option<VisioFont>,
}

/// How a name or a note's text is written.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioFont {
    /// One of `FACES`; any other name is left to the drawing's default.
    #[serde(default)]
    pub face: String,
    /// In diagram pixels; 0 is the default size.
    #[serde(default)]
    pub size: f64,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    /// `#rrggbb`; anything else is left to the default.
    #[serde(default)]
    pub color: String,
}

/// The faces a label can be given, as Visio names them, with each one's
/// PANOSE number for the document's face table. The same short list the
/// application offers, each a face every Windows and Mac machine has.
const FACES: [(&str, &str); 3] = [
    ("Arial", "2 11 6 4 2 2 2 2 2 4"),
    ("Times New Roman", "2 2 6 3 5 4 5 2 3 4"),
    ("Consolas", "2 11 6 9 2 2 4 3 2 4"),
];

/// A Character section's row for a font: only what it sets, so the rest
/// comes from the style sheet. Empty when it sets nothing.
fn character_row(ix: usize, f: &VisioFont) -> String {
    let mut cells = String::new();
    if let Some((face, _)) = FACES.iter().find(|(name, _)| *name == f.face) {
        let _ = writeln!(
            cells,
            r#"          <Cell N="Font" V="{}"/>"#,
            esc_attr(face)
        );
    }
    if let Some(c) = colour(&f.color) {
        let _ = writeln!(cells, r#"          <Cell N="Color" V="{c}"/>"#);
    }
    let style = u8::from(f.bold) | (u8::from(f.italic) << 1);
    if style != 0 {
        let _ = writeln!(cells, r#"          <Cell N="Style" V="{style}"/>"#);
    }
    if f.size.is_finite() && f.size > 0.0 {
        let size = f.size.clamp(4.0, 96.0);
        let _ = writeln!(
            cells,
            r#"          <Cell N="Size" V="{}" U="PT"/>"#,
            frac(inches(size))
        );
    }
    if cells.is_empty() {
        return String::new();
    }
    format!("        <Row IX=\"{ix}\">\n{cells}        </Row>\n")
}

/// The Character section and the text for a shape whose first line is
/// written in `font` and the rest, if any, in the default. Without a font,
/// or with one that sets nothing, the text is written as it always was.
fn styled_text(font: Option<&VisioFont>, lines: &[&str]) -> (String, String) {
    let plain = esc(&lines.join("\n"));
    let Some(row) = font.map(|f| character_row(0, f)).filter(|r| !r.is_empty()) else {
        return (String::new(), plain);
    };
    if lines.len() <= 1 {
        return (
            format!("      <Section N=\"Character\">\n{row}      </Section>\n"),
            plain,
        );
    }
    // The rest in a row of its own that sets nothing, which is the default.
    let section = format!("      <Section N=\"Character\">\n{row}        <Row IX=\"1\">\n        </Row>\n      </Section>\n");
    let text = format!(
        "<cp IX=\"0\"/>{}\n<cp IX=\"1\"/>{}",
        esc(lines[0]),
        esc(&lines[1..].join("\n"))
    );
    (section, text)
}

/// A device type's glyph, as SVG. Sent once for each type drawn with one.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioGlyph {
    pub device_type: String,
    pub svg: String,
}

/// A picture devices are drawn with, as a `data:image/…` URL. Sent once
/// however many devices use it.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioImage {
    pub id: String,
    pub data_url: String,
}

/// A link between two shapes, by their ids.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioLink {
    pub from: String,
    pub to: String,
    /// What to write along the connector. With no ports given separately
    /// this is the whole text, ports included.
    pub label: String,
    /// The bends the link is routed through, in diagram pixels from
    /// the page's top left. Empty for a link left to route itself.
    #[serde(default)]
    pub points: Vec<[f64; 2]>,
    /// The ports at each end. Written above the label as `A <> B`, the
    /// form the importer splits back into two ports.
    #[serde(default)]
    pub source_port: String,
    #[serde(default)]
    pub target_port: String,
    /// Where the link meets each device, in diagram pixels. The device gets
    /// a connection point there and the connector is glued to it; without
    /// one the connector is glued to the midpoint of the side facing the
    /// way the link leaves.
    #[serde(default)]
    pub source_point: Option<[f64; 2]>,
    #[serde(default)]
    pub target_point: Option<[f64; 2]>,
    /// How Visio routes the connector once a device it is glued to moves:
    /// `straight`, `step` or `curved`. Empty is straight for a link without
    /// bends and the page's routing otherwise.
    #[serde(default)]
    pub route: String,
    /// `#rrggbb`.
    #[serde(default)]
    pub color: String,
    /// Line width in diagram pixels.
    #[serde(default)]
    pub weight: Option<f64>,
    /// `solid`, `dashed`, `dotted` or `dash-dot`.
    #[serde(default)]
    pub pattern: String,
    /// `forward`, `reverse`, `both` or `none`, as the link is drawn from
    /// `from` to `to`.
    #[serde(default)]
    pub arrows: String,
    /// Drawn as two parallel lines.
    #[serde(default)]
    pub double: bool,
    #[serde(default)]
    pub data: Vec<VisioDatum>,
    /// How the label is written, where it is styled.
    #[serde(default)]
    pub label_font: Option<VisioFont>,
    /// How the ports are written, where they are styled.
    #[serde(default)]
    pub port_font: Option<VisioFont>,
}

/// A labelled area drawn behind the devices.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioZone {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub fill: String,
    #[serde(default)]
    pub line: String,
}

/// Free text on the page.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioNote {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// How its text is written; the drawing's default otherwise.
    #[serde(default)]
    pub font: Option<VisioFont>,
}

/// One page of the drawing.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioPage {
    pub name: String,
    pub shapes: Vec<VisioShape>,
    pub links: Vec<VisioLink>,
    /// Page size in diagram pixels.
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub zones: Vec<VisioZone>,
    #[serde(default)]
    pub notes: Vec<VisioNote>,
}

/// The whole drawing, as the frontend hands it over.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisioDrawing {
    pub title: String,
    pub pages: Vec<VisioPage>,
    /// Each device type's glyph, which its master and its shapes are drawn
    /// with.
    #[serde(default)]
    pub glyphs: Vec<VisioGlyph>,
    /// The pictures devices are drawn with, by id.
    #[serde(default)]
    pub images: Vec<VisioImage>,
}

/// Pixels to inches. Visio pages are measured in inches; 96 px to the inch is
/// the CSS convention the diagram is drawn with.
const PX_PER_INCH: f64 = 96.0;

fn inches(px: f64) -> f64 {
    px / PX_PER_INCH
}

/// Text that XML 1.0 can hold: the control characters it forbids are
/// dropped, since one of them makes the whole part unreadable.
fn xml_chars(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().filter(|c| !matches!(*c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'))
}

/// Escaped for element content.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in xml_chars(s) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Escaped for an attribute value. A parser turns a raw line break inside
/// an attribute into a space, so breaks and tabs are written as references.
fn esc_attr(s: &str) -> String {
    esc(s)
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
        .replace('\t', "&#9;")
}

/// `#rrggbb` (or `#rgb`, widened), lower case; `None` for anything else, so
/// nothing but a colour reaches a colour cell.
fn colour(s: &str) -> Option<String> {
    let hex = s.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => Some(format!("#{}", hex.to_ascii_lowercase())),
        3 => Some(hex.chars().fold(String::from("#"), |mut out, c| {
            out.push(c.to_ascii_lowercase());
            out.push(c.to_ascii_lowercase());
            out
        })),
        _ => None,
    }
}

/// A number for a cell: four places, which is a hundredth of a pixel.
fn num(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    format!("{v:.4}")
}

/// A fraction inside a formula (`Width*0.25`), without trailing zeros.
fn frac(v: f64) -> String {
    let s = format!("{:.6}", if v.is_finite() { v } else { 0.0 });
    let s = s.trim_end_matches('0').trim_end_matches('.');
    match s {
        "" | "-" | "-0" => "0".into(),
        // A negative factor in brackets: `Width*(-0.25)`.
        s if s.starts_with('-') => format!("({s})"),
        s => s.into(),
    }
}

/// The master a device type is drawn from: the name the importer knows that
/// kind by (`OWN_KINDS`).
fn master_name(device_type: &str) -> String {
    let kind = device_type.trim();
    let kind = if kind.is_empty() { "generic" } else { kind };
    if let Some((_, name)) = corelens_formats::visio_import::OWN_KINDS
        .iter()
        .find(|(k, _)| *k == kind)
    {
        return (*name).into();
    }
    // A type this list has not met: its own words, capitalised, and only the
    // characters a master name is safe with.
    let words: String = kind
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => "Device".into(),
    }
}

const CONNECTOR_MASTER: &str = "Dynamic connector";

/// A GUID for a master, derived from its name so the same drawing is written
/// the same way twice. Two FNV-1a passes give the 128 bits.
fn guid(seed: &str) -> String {
    let fnv = |basis: u64| {
        seed.bytes().fold(basis, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    };
    let (a, b) = (fnv(0xcbf2_9ce4_8422_2325), fnv(0x6c62_272e_07bb_0142));
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        a >> 32,
        (a >> 16) & 0xffff,
        // Version 4 and the RFC 4122 variant, so it reads as a well-formed GUID.
        (a & 0x0fff) | 0x4000,
        ((b >> 48) & 0x3fff) | 0x8000,
        b & 0xffff_ffff_ffff
    )
}

/// The parts of a drawing that do not depend on what is on it, and those
/// that do: which masters there are, in the order they are numbered.
struct Masters {
    /// Device master names, numbered from 1 in order of first use.
    devices: Vec<String>,
}

impl Masters {
    fn of(d: &VisioDrawing) -> Self {
        let mut devices: Vec<String> = Vec::new();
        for s in d.pages.iter().flat_map(|p| &p.shapes) {
            let name = master_name(&s.device_type);
            if !devices.contains(&name) {
                devices.push(name);
            }
        }
        Masters { devices }
    }
    fn id_of(&self, name: &str) -> usize {
        self.devices
            .iter()
            .position(|n| n == name)
            .map(|i| i + 1)
            .unwrap_or(self.connector())
    }
    fn connector(&self) -> usize {
        self.devices.len() + 1
    }
    fn count(&self) -> usize {
        self.devices.len() + 1
    }
    fn name(&self, id: usize) -> &str {
        self.devices
            .get(id - 1)
            .map(String::as_str)
            .unwrap_or(CONNECTOR_MASTER)
    }
}

/// `[Content_Types].xml` — every part in the package, by extension and name.
fn content_types(pages: usize, masters: usize, pictures: bool) -> String {
    let mut parts = String::new();
    // Pictures are typed by their extension, as Visio types them.
    let png = if pictures {
        "\n  <Default Extension=\"png\" ContentType=\"image/png\"/>"
    } else {
        ""
    };
    for n in 1..=masters {
        let _ = write!(parts, "\n  <Override PartName=\"/visio/masters/master{n}.xml\" ContentType=\"application/vnd.ms-visio.master+xml\"/>");
    }
    for n in 1..=pages {
        let _ = write!(parts, "\n  <Override PartName=\"/visio/pages/page{n}.xml\" ContentType=\"application/vnd.ms-visio.page+xml\"/>");
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>{png}
  <Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
  <Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
  <Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
  <Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
  <Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>{parts}
</Types>"#
    )
}

fn package_rels() -> String {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/>
</Relationships>"#
        .to_string()
}

fn document_rels() -> String {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
  <Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#
        .to_string()
}

/// The document: its settings, the one face its text uses, and style 0,
/// which every shape names as its line, fill and text style. A shape that
/// names a style the document does not hold is one of the things Visio
/// repairs.
fn document_xml() -> String {
    let faces: String = FACES
        .iter()
        .map(|(name, panose)| format!("    <FaceName NameU=\"{name}\" Panose=\"{panose}\"/>\n"))
        .collect();
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<VisioDocument xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xml:space="preserve">
  <DocumentSettings TopPage="0" DefaultTextStyle="0" DefaultLineStyle="0" DefaultFillStyle="0" DefaultGuideStyle="0">
    <GlueSettings>9</GlueSettings>
    <SnapSettings>295</SnapSettings>
    <SnapExtensions>34</SnapExtensions>
    <DynamicGridEnabled>1</DynamicGridEnabled>
    <ProtectStyles>0</ProtectStyles>
    <ProtectShapes>0</ProtectShapes>
    <ProtectMasters>0</ProtectMasters>
    <ProtectBkgnds>0</ProtectBkgnds>
  </DocumentSettings>
  <FaceNames>
    <FaceName NameU="Calibri" UnicodeRanges="-469750017 -1040178053 9 0" CharSets="536871423 0" Panose="2 15 5 2 2 2 4 3 2 4" Flags="357"/>
{faces}  </FaceNames>
  <StyleSheets>
    <StyleSheet ID="0" NameU="No Style" IsCustomNameU="1" Name="No Style" IsCustomName="1">
      <Cell N="EnableLineProps" V="1"/>
      <Cell N="EnableFillProps" V="1"/>
      <Cell N="EnableTextProps" V="1"/>
      <Cell N="HideForApply" V="0"/>
      <Cell N="LineWeight" V="0.01041666666666667"/>
      <Cell N="LineColor" V="0"/>
      <Cell N="LinePattern" V="1"/>
      <Cell N="Rounding" V="0"/>
      <Cell N="EndArrowSize" V="2"/>
      <Cell N="BeginArrow" V="0"/>
      <Cell N="EndArrow" V="0"/>
      <Cell N="LineCap" V="0"/>
      <Cell N="BeginArrowSize" V="2"/>
      <Cell N="LineColorTrans" V="0"/>
      <Cell N="CompoundType" V="0"/>
      <Cell N="FillForegnd" V="1"/>
      <Cell N="FillBkgnd" V="0"/>
      <Cell N="FillPattern" V="1"/>
      <Cell N="ShdwForegnd" V="0"/>
      <Cell N="ShdwPattern" V="0"/>
      <Cell N="FillForegndTrans" V="0"/>
      <Cell N="FillBkgndTrans" V="0"/>
      <Cell N="ShdwForegndTrans" V="0"/>
      <Cell N="ShapeShdwType" V="0"/>
      <Cell N="ShapeShdwOffsetX" V="0"/>
      <Cell N="ShapeShdwOffsetY" V="0"/>
      <Cell N="ShapeShdwObliqueAngle" V="0"/>
      <Cell N="ShapeShdwScaleFactor" V="1"/>
      <Cell N="ShapeShdwBlur" V="0"/>
      <Cell N="ShapeShdwShow" V="0"/>
      <Cell N="LeftMargin" V="0.02777777777777778"/>
      <Cell N="RightMargin" V="0.02777777777777778"/>
      <Cell N="TopMargin" V="0.02777777777777778"/>
      <Cell N="BottomMargin" V="0.02777777777777778"/>
      <Cell N="VerticalAlign" V="1"/>
      <Cell N="TextBkgnd" V="0"/>
      <Cell N="DefaultTabStop" V="0.5"/>
      <Cell N="TextDirection" V="0"/>
      <Cell N="TextBkgndTrans" V="0"/>
      <Section N="Character">
        <Row IX="0">
          <Cell N="Font" V="Calibri"/>
          <Cell N="Color" V="0"/>
          <Cell N="Style" V="0"/>
          <Cell N="Case" V="0"/>
          <Cell N="Pos" V="0"/>
          <Cell N="FontScale" V="1"/>
          <Cell N="Size" V="0.1111111111111111"/>
          <Cell N="LangID" V="en-US"/>
        </Row>
      </Section>
      <Section N="Paragraph">
        <Row IX="0">
          <Cell N="IndFirst" V="0"/>
          <Cell N="IndLeft" V="0"/>
          <Cell N="IndRight" V="0"/>
          <Cell N="SpLine" V="-1.2"/>
          <Cell N="SpBefore" V="0"/>
          <Cell N="SpAfter" V="0"/>
          <Cell N="HorzAlign" V="1"/>
          <Cell N="Bullet" V="0"/>
        </Row>
      </Section>
    </StyleSheet>
  </StyleSheets>
</VisioDocument>"#
        .replace("{faces}", &faces)
}

fn pages_rels(pages: usize) -> String {
    let rels: String = (1..=pages)
        .map(|n| format!("\n  <Relationship Id=\"rId{n}\" Type=\"http://schemas.microsoft.com/visio/2010/relationships/page\" Target=\"page{n}.xml\"/>"))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}
</Relationships>"#
    )
}

/// A page's name: its own, else the drawing's title for a one-page drawing,
/// else its number.
fn page_name(d: &VisioDrawing, i: usize) -> String {
    let p = &d.pages[i];
    if !p.name.trim().is_empty() {
        p.name.clone()
    } else if d.pages.len() == 1 && !d.title.is_empty() {
        d.title.clone()
    } else {
        format!("Page-{}", i + 1)
    }
}

fn pages_xml(d: &VisioDrawing) -> String {
    let mut pages = String::new();
    for (i, p) in d.pages.iter().enumerate() {
        let _ = write!(
            pages,
            r#"
  <Page ID="{id}" NameU="{name}" Name="{name}" ViewScale="-1" ViewCenterX="{cx}" ViewCenterY="{cy}">
    <PageSheet LineStyle="0" FillStyle="0" TextStyle="0">
      <Cell N="PageWidth" V="{w}"/>
      <Cell N="PageHeight" V="{h}"/>
      <Cell N="PageScale" V="1" U="IN_F"/>
      <Cell N="DrawingScale" V="1" U="IN_F"/>
    </PageSheet>
    <Rel r:id="rId{rel}"/>
  </Page>"#,
            id = i,
            rel = i + 1,
            name = esc_attr(&page_name(d, i)),
            w = num(inches(p.width)),
            h = num(inches(p.height)),
            cx = num(inches(p.width) / 2.0),
            cy = num(inches(p.height) / 2.0),
        );
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Pages xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xml:space="preserve">{pages}
</Pages>"#
    )
}

fn masters_rels(masters: usize) -> String {
    let rels: String = (1..=masters)
        .map(|n| format!("\n  <Relationship Id=\"rId{n}\" Type=\"http://schemas.microsoft.com/visio/2010/relationships/master\" Target=\"master{n}.xml\"/>"))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}
</Relationships>"#
    )
}

fn masters_xml(m: &Masters) -> String {
    let mut out = String::new();
    for id in 1..=m.count() {
        let name = esc_attr(m.name(id));
        let connector = id == m.connector();
        let _ = write!(
            out,
            r#"
  <Master ID="{id}" NameU="{name}" IsCustomNameU="1" Name="{name}" IsCustomName="1" Prompt="{prompt}" IconSize="1" AlignName="2" MatchByName="{by_name}" IconUpdate="1" UniqueID="{unique}" BaseID="{base}" PatternFlags="0" Hidden="0">
    <PageSheet LineStyle="0" FillStyle="0" TextStyle="0">
      <Cell N="PageWidth" V="2"/>
      <Cell N="PageHeight" V="2"/>
      <Cell N="PageScale" V="1" U="IN_F"/>
      <Cell N="DrawingScale" V="1" U="IN_F"/>
      <Cell N="DrawingSizeType" V="4"/>
    </PageSheet>
    <Rel r:id="rId{id}"/>
  </Master>"#,
            prompt = if connector {
                "This connector automatically routes between the shapes it connects."
            } else {
                ""
            },
            by_name = u8::from(connector),
            unique = guid(&format!("corelens-visio-master-unique:{}", m.name(id))),
            base = guid(&format!("corelens-visio-master-base:{}", m.name(id))),
        );
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Masters xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xml:space="preserve">{out}
</Masters>"#
    )
}

/// Where on a box its connection points sit, as fractions of its width and
/// height from the bottom left: the midpoints of the four sides, then the
/// corners. The first four are what an end without a point of its own is
/// glued to.
const STANDARD_POINTS: [(f64, f64); 8] = [
    (0.5, 1.0),
    (1.0, 0.5),
    (0.5, 0.0),
    (0.0, 0.5),
    (0.0, 0.0),
    (1.0, 0.0),
    (1.0, 1.0),
    (0.0, 1.0),
];
const SIDE_POINTS: usize = 4;

/// A box's outline, relative to its size so it follows the box.
const BOX_GEOMETRY: &str = r#"        <Row T="RelMoveTo" IX="1"><Cell N="X" V="0"/><Cell N="Y" V="0"/></Row>
        <Row T="RelLineTo" IX="2"><Cell N="X" V="1"/><Cell N="Y" V="0"/></Row>
        <Row T="RelLineTo" IX="3"><Cell N="X" V="1"/><Cell N="Y" V="1"/></Row>
        <Row T="RelLineTo" IX="4"><Cell N="X" V="0"/><Cell N="Y" V="1"/></Row>
        <Row T="RelLineTo" IX="5"><Cell N="X" V="0"/><Cell N="Y" V="0"/></Row>
"#;

/// A `Connection` section: one row per point, each a formula of the box's
/// size so the point stays put on the box when it is resized.
fn connection_section(points: &[(f64, f64)], w: f64, h: f64) -> String {
    let mut out = String::from("      <Section N=\"Connection\">\n");
    for (ix, (fx, fy)) in points.iter().enumerate() {
        let _ = writeln!(
            out,
            r#"        <Row IX="{ix}"><Cell N="X" V="{x}" F="Width*{fxs}"/><Cell N="Y" V="{y}" F="Height*{fys}"/><Cell N="DirX" V="0"/><Cell N="DirY" V="0"/><Cell N="Type" V="0"/><Cell N="AutoGen" V="0"/></Row>"#,
            x = num(w * fx),
            y = num(h * fy),
            fxs = frac(*fx),
            fys = frac(*fy),
        );
    }
    out.push_str("      </Section>\n");
    out
}

/// Shape Data rows. Each row's name is its label in the characters a cell
/// name may use, unique within the shape, so `Prop.Serial` reads as it should
/// in a formula; the label itself is shown as given.
fn property_section(data: &[VisioDatum]) -> String {
    let rows: Vec<&VisioDatum> = data.iter().filter(|d| !d.label.trim().is_empty()).collect();
    if rows.is_empty() {
        return String::new();
    }
    let mut used: Vec<String> = Vec::new();
    let mut out = String::from("      <Section N=\"Property\">\n");
    for (i, d) in rows.iter().enumerate() {
        let mut base: String = d
            .label
            .trim()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        if !base.starts_with(|c: char| c.is_ascii_alphabetic()) {
            base = format!("Row_{base}");
        }
        // Short enough for a row name, with room left for a suffix.
        base.truncate(24);
        let mut name = base.clone();
        let mut n = i + 1;
        while used.iter().any(|u| u.eq_ignore_ascii_case(&name)) {
            name = format!("{base}_{n}");
            n += 1;
        }
        used.push(name.clone());
        let _ = writeln!(
            out,
            r#"        <Row N="{name}"><Cell N="Value" V="{value}" U="STR"/><Cell N="Prompt" V=""/><Cell N="Label" V="{label}"/><Cell N="Format" V=""/><Cell N="SortKey" V=""/><Cell N="Type" V="0"/><Cell N="Invisible" V="0"/><Cell N="Verify" V="0"/><Cell N="DataLinked" V="0"/><Cell N="LangID" V="en-US"/><Cell N="Calendar" V="0"/></Row>"#,
            value = esc_attr(&d.value),
            label = esc_attr(d.label.trim()),
        );
    }
    out.push_str("      </Section>\n");
    out
}

/// A device's drawing as Visio geometry. Each run is one outline, as
/// fractions of the drawing's box from its bottom left; its first point is
/// a move and the rest are lines.
#[derive(Debug, Clone, Default)]
struct Drawing {
    runs: Vec<Run>,
    /// The widest stroke, as a fraction of the box's shorter side.
    stroke: f64,
}

#[derive(Debug, Clone)]
struct Run {
    points: Vec<(f64, f64)>,
    filled: bool,
    stroked: bool,
}

/// How far a glyph's curve may stray from the lines it is written as, as a
/// fraction of its box: a tenth of a pixel on a 46-pixel glyph.
const GLYPH_TOLERANCE: f64 = 0.002;

/// Options for reading SVG that never reach outside the markup: an image
/// whose `href` is not a `data:` URL reads nothing.
fn svg_options() -> resvg::usvg::Options<'static> {
    resvg::usvg::Options {
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_data: resvg::usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

/// `svg_options` with the machine's fonts, for painting pictures: text in
/// imported artwork is painted as the PDF export paints it rather than left
/// out. The fonts are read once.
fn picture_options() -> resvg::usvg::Options<'static> {
    use std::sync::{Arc, OnceLock};
    static FONTS: OnceLock<(Arc<resvg::usvg::fontdb::Database>, String)> = OnceLock::new();
    let (db, family) = FONTS.get_or_init(|| {
        let mut o = resvg::usvg::Options::default();
        o.fontdb_mut().load_system_fonts();
        crate::pdf::resolve_generic_families(&mut o);
        (o.fontdb.clone(), o.font_family.clone())
    });
    let mut options = svg_options();
    options.fontdb = db.clone();
    options.font_family = family.clone();
    options
}

/// SVG written to sit inside a page leaves out its namespace, which a
/// document of its own needs.
fn with_namespace(svg: &str) -> String {
    if svg.contains("http://www.w3.org/2000/svg") {
        svg.to_string()
    } else {
        svg.replacen("<svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"", 1)
    }
}

/// A cubic from `p0` to `p3` as the points after `p0`, each line within
/// `tol` of the curve: a piece is cut in two until its control points lie
/// that close to its chord, which bounds the curve's distance from it.
fn flatten_cubic(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    tol: f64,
    out: &mut Vec<(f64, f64)>,
    depth: u32,
) {
    let (dx, dy) = (p3.0 - p0.0, p3.1 - p0.1);
    let len = dx.hypot(dy);
    let off = |p: (f64, f64)| {
        if len < 1e-12 {
            (p.0 - p0.0).hypot(p.1 - p0.1)
        } else {
            ((p.0 - p0.0) * dy - (p.1 - p0.1) * dx).abs() / len
        }
    };
    if depth >= 16 || off(p1).max(off(p2)) <= tol {
        out.push(p3);
        return;
    }
    let mid = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let (a, b, c) = (mid(p0, p1), mid(p1, p2), mid(p2, p3));
    let (ab, bc) = (mid(a, b), mid(b, c));
    let m = mid(ab, bc);
    flatten_cubic(p0, a, ab, m, tol, out, depth + 1);
    flatten_cubic(m, bc, c, p3, tol, out, depth + 1);
}

/// A glyph's SVG as Visio geometry: every visible outline, its transforms
/// applied, its curves cut into lines within `GLYPH_TOLERANCE`. `None` for
/// markup that does not read as SVG or draws nothing.
fn glyph_drawing(svg: &str) -> Option<Drawing> {
    use resvg::tiny_skia::PathSegment;
    use resvg::usvg;

    fn walk(g: &usvg::Group, f: &mut dyn FnMut(&usvg::Path)) {
        for n in g.children() {
            match n {
                usvg::Node::Group(g) => walk(g, f),
                usvg::Node::Path(p) => f(p),
                _ => {}
            }
        }
    }

    let tree = usvg::Tree::from_str(&with_namespace(svg), &svg_options()).ok()?;
    let (w, h) = (
        f64::from(tree.size().width()),
        f64::from(tree.size().height()),
    );
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let side = w.min(h);
    let tol = GLYPH_TOLERANCE * side;
    let mut out = Drawing::default();
    walk(tree.root(), &mut |p: &usvg::Path| {
        if !p.is_visible() || (p.fill().is_none() && p.stroke().is_none()) {
            return;
        }
        let t = p.abs_transform();
        let (sx, kx, ky, sy, tx, ty) = (
            f64::from(t.sx),
            f64::from(t.kx),
            f64::from(t.ky),
            f64::from(t.sy),
            f64::from(t.tx),
            f64::from(t.ty),
        );
        let map = |pt: resvg::tiny_skia::Point| {
            let (x, y) = (f64::from(pt.x), f64::from(pt.y));
            (sx * x + kx * y + tx, ky * x + sy * y + ty)
        };
        if let Some(stroke) = p.stroke() {
            let scale = (sx * sy - kx * ky).abs().sqrt();
            out.stroke = out
                .stroke
                .max(f64::from(stroke.width().get()) * scale / side);
        }
        let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut run: Vec<(f64, f64)> = Vec::new();
        let mut start = (0.0, 0.0);
        for seg in p.data().segments() {
            let at = run.last().copied().unwrap_or(start);
            match seg {
                PathSegment::MoveTo(pt) => {
                    runs.push(std::mem::take(&mut run));
                    start = map(pt);
                    run.push(start);
                }
                PathSegment::LineTo(pt) => {
                    if run.is_empty() {
                        run.push(start);
                    }
                    run.push(map(pt));
                }
                PathSegment::QuadTo(q, pt) => {
                    if run.is_empty() {
                        run.push(start);
                    }
                    let (q, end) = (map(q), map(pt));
                    // The same curve as a cubic.
                    let c1 = (
                        at.0 + (q.0 - at.0) * 2.0 / 3.0,
                        at.1 + (q.1 - at.1) * 2.0 / 3.0,
                    );
                    let c2 = (
                        end.0 + (q.0 - end.0) * 2.0 / 3.0,
                        end.1 + (q.1 - end.1) * 2.0 / 3.0,
                    );
                    flatten_cubic(at, c1, c2, end, tol, &mut run, 0);
                }
                PathSegment::CubicTo(c1, c2, pt) => {
                    if run.is_empty() {
                        run.push(start);
                    }
                    flatten_cubic(at, map(c1), map(c2), map(pt), tol, &mut run, 0);
                }
                PathSegment::Close => {
                    if !run.is_empty() {
                        run.push(start);
                        runs.push(std::mem::take(&mut run));
                    }
                }
            }
        }
        runs.push(run);
        for points in runs.into_iter().filter(|r| r.len() >= 2) {
            let closed = points.first() == points.last();
            out.runs.push(Run {
                points: points
                    .into_iter()
                    .map(|(x, y)| (x / w, 1.0 - y / h))
                    .collect(),
                filled: p.fill().is_some() && closed,
                stroked: p.stroke().is_some(),
            });
        }
    });
    (!out.runs.is_empty()).then_some(out)
}

/// The drawing's runs as `Geometry` sections numbered from `first_ix`, each
/// point placed on the shape by `place` and written as a fraction of the
/// shape's size, so the drawing follows the shape when it is resized.
fn drawing_sections(
    d: &Drawing,
    first_ix: usize,
    place: impl Fn((f64, f64)) -> (f64, f64),
) -> String {
    let mut out = String::new();
    for (i, run) in d.runs.iter().enumerate() {
        let _ = writeln!(
            out,
            r#"      <Section N="Geometry" IX="{ix}">
        <Cell N="NoFill" V="{nf}"/>
        <Cell N="NoLine" V="{nl}"/>
        <Cell N="NoShow" V="0"/>
        <Cell N="NoSnap" V="0"/>"#,
            ix = first_ix + i,
            nf = u8::from(!run.filled),
            nl = u8::from(!run.stroked),
        );
        for (j, p) in run.points.iter().enumerate() {
            let (x, y) = place(*p);
            let _ = writeln!(
                out,
                r#"        <Row T="{t}" IX="{ix}"><Cell N="X" V="{x}"/><Cell N="Y" V="{y}"/></Row>"#,
                t = if j == 0 { "RelMoveTo" } else { "RelLineTo" },
                ix = j + 1,
                x = num(x),
                y = num(y),
            );
        }
        out.push_str("      </Section>\n");
    }
    out
}

/// Sections a master has that this shape does not draw: deleted, or the
/// shape would inherit them.
fn deleted_sections(count: usize, first_ix: usize) -> String {
    (first_ix..first_ix + count)
        .map(|ix| format!("      <Section N=\"Geometry\" IX=\"{ix}\" Del=\"1\"/>\n"))
        .collect()
}

/// The size pictures are painted at, in pixels a side: four times the
/// largest a device draws one on the canvas.
const PICTURE_PX: u32 = 256;

/// A `data:` URL's type and bytes. Base64 and percent-encoded bodies are
/// both read.
fn data_url(url: &str) -> Option<(String, Vec<u8>)> {
    use base64::Engine as _;
    let rest = url.trim().strip_prefix("data:")?;
    let (head, body) = rest.split_once(',')?;
    let mut parts = head.split(';');
    let mime = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let base64 = parts.any(|p| p.trim().eq_ignore_ascii_case("base64"));
    let bytes = if base64 {
        let clean: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        base64::engine::general_purpose::STANDARD
            .decode(&clean)
            .or_else(|_| {
                base64::engine::general_purpose::STANDARD_NO_PAD.decode(clean.trim_end_matches('='))
            })
            .ok()?
    } else {
        let raw = body.as_bytes();
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            match (
                raw[i],
                raw.get(i + 1).copied().and_then(hex),
                raw.get(i + 2).copied().and_then(hex),
            ) {
                (b'%', Some(a), Some(b)) => {
                    out.push((a * 16 + b) as u8);
                    i += 3;
                }
                (c, _, _) => {
                    out.push(c);
                    i += 1;
                }
            }
        }
        out
    };
    Some((mime, bytes))
}

/// A picture painted to a PNG `PICTURE_PX` square, fitted inside it and
/// centred, as the canvas fits a device's picture to its place. SVG is
/// painted from its outlines; a bitmap is scaled. `None` for anything that
/// does not read as a picture or paints nothing.
fn picture_png(url: &str) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let (mime, bytes) = data_url(url)?;
    let n = PICTURE_PX;
    let tree = if mime == "image/svg+xml" {
        usvg::Tree::from_data(&bytes, &picture_options()).ok()?
    } else if mime.starts_with("image/") {
        // A bitmap is read the way SVG reads one, through an image of its own.
        let wrapper = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{n}" height="{n}" viewBox="0 0 {n} {n}"><image width="{n}" height="{n}" preserveAspectRatio="xMidYMid meet" xlink:href="{href}"/></svg>"#,
            href = esc_attr(url.trim()),
        );
        usvg::Tree::from_str(&wrapper, &svg_options()).ok()?
    } else {
        return None;
    };
    let (w, h) = (tree.size().width(), tree.size().height());
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let scale = n as f32 / w.max(h);
    let at = tiny_skia::Transform::from_row(
        scale,
        0.0,
        0.0,
        scale,
        (n as f32 - w * scale) / 2.0,
        (n as f32 - h * scale) / 2.0,
    );
    let mut pixmap = tiny_skia::Pixmap::new(n, n)?;
    resvg::render(&tree, at, &mut pixmap.as_mut());
    if pixmap.pixels().iter().all(|p| p.alpha() == 0) {
        return None;
    }
    pixmap.encode_png().ok()
}

/// What the devices are drawn with: each master's glyph, and each picture
/// painted once, in the order the media parts are numbered.
#[derive(Default)]
struct Art {
    /// By master name.
    glyphs: HashMap<String, Drawing>,
    /// PNG bytes; the first is `visio/media/image1.png`.
    media: Vec<Vec<u8>>,
    /// A picture's id to its place in `media`.
    media_of: HashMap<String, usize>,
}

impl Art {
    fn of(d: &VisioDrawing) -> Self {
        let mut art = Art::default();
        for g in &d.glyphs {
            let master = master_name(&g.device_type);
            if art.glyphs.contains_key(&master) {
                continue;
            }
            if let Some(drawing) = glyph_drawing(&g.svg) {
                art.glyphs.insert(master, drawing);
            }
        }
        // Only the pictures a device on a page is drawn with, each once.
        for s in d
            .pages
            .iter()
            .flat_map(|p| &p.shapes)
            .filter(|s| s.icon.is_some() && !s.image.is_empty())
        {
            if art.media_of.contains_key(&s.image) {
                continue;
            }
            let png = d
                .images
                .iter()
                .find(|i| i.id == s.image)
                .and_then(|i| picture_png(&i.data_url));
            if let Some(png) = png {
                art.media_of.insert(s.image.clone(), art.media.len());
                art.media.push(png);
            }
        }
        art
    }
    /// The picture a shape is drawn with, as its place in `media`.
    fn picture(&self, s: &VisioShape) -> Option<usize> {
        s.icon?;
        self.media_of.get(&s.image).copied()
    }
}

/// A device master: a box with the standard connection points, and the
/// type's glyph filling it where there is one.
fn device_master_xml(glyph: Option<&Drawing>) -> String {
    let (w, h): (f64, f64) = (0.75, 0.75);
    let weight = glyph
        .filter(|g| g.stroke > 0.0)
        .map(|g| {
            format!(
                "      <Cell N=\"LineWeight\" V=\"{}\" U=\"PT\"/>\n",
                frac(g.stroke * w.min(h))
            )
        })
        .unwrap_or_default();
    let drawn = glyph
        .map(|g| drawing_sections(g, 1, |p| p))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<MasterContents xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xml:space="preserve">
  <Shapes>
    <Shape ID="5" Type="Shape" LineStyle="0" FillStyle="0" TextStyle="0">
      <Cell N="PinX" V="1"/>
      <Cell N="PinY" V="1"/>
      <Cell N="Width" V="{w}"/>
      <Cell N="Height" V="{h}"/>
      <Cell N="LocPinX" V="{lw}" F="Width*0.5"/>
      <Cell N="LocPinY" V="{lh}" F="Height*0.5"/>
      <Cell N="Angle" V="0"/>
      <Cell N="FlipX" V="0"/>
      <Cell N="FlipY" V="0"/>
      <Cell N="ResizeMode" V="0"/>
{weight}{conn}      <Section N="Geometry" IX="0">
        <Cell N="NoFill" V="0"/>
        <Cell N="NoLine" V="0"/>
        <Cell N="NoShow" V="0"/>
        <Cell N="NoSnap" V="0"/>
{geo}      </Section>
{drawn}    </Shape>
  </Shapes>
</MasterContents>"#,
        w = num(w),
        h = num(h),
        lw = num(w / 2.0),
        lh = num(h / 2.0),
        conn = connection_section(&STANDARD_POINTS, w, h),
        geo = BOX_GEOMETRY,
    )
}

/// The dynamic connector's master. Its shape transform is defined by its two
/// ends with the same formulas as the master Visio itself ships.
fn connector_master_xml() -> String {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<MasterContents xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xml:space="preserve">
  <Shapes>
    <Shape ID="5" Type="Shape" LineStyle="0" FillStyle="0" TextStyle="0">
      <Cell N="PinX" V="1.5" F="GUARD((BeginX+EndX)/2)"/>
      <Cell N="PinY" V="1" F="GUARD((BeginY+EndY)/2)"/>
      <Cell N="Width" V="1" F="GUARD(EndX-BeginX)"/>
      <Cell N="Height" V="0" F="GUARD(EndY-BeginY)"/>
      <Cell N="LocPinX" V="0.5" F="GUARD(Width*0.5)"/>
      <Cell N="LocPinY" V="0" F="GUARD(Height*0.5)"/>
      <Cell N="Angle" V="0" F="GUARD(0DA)"/>
      <Cell N="FlipX" V="0" F="GUARD(FALSE)"/>
      <Cell N="FlipY" V="0" F="GUARD(FALSE)"/>
      <Cell N="ResizeMode" V="0"/>
      <Cell N="BeginX" V="1"/>
      <Cell N="BeginY" V="1"/>
      <Cell N="EndX" V="2"/>
      <Cell N="EndY" V="1"/>
      <Cell N="TxtPinX" V="0.5" F="Width*0.5"/>
      <Cell N="TxtPinY" V="0" F="Height*0.5"/>
      <Cell N="TxtWidth" V="0.5556" F="MAX(TEXTWIDTH(TheText),5*Char.Size)"/>
      <Cell N="TxtHeight" V="0.1611" F="TEXTHEIGHT(TheText,TxtWidth)"/>
      <Cell N="TxtLocPinX" V="0.2778" F="TxtWidth*0.5"/>
      <Cell N="TxtLocPinY" V="0.0806" F="TxtHeight*0.5"/>
      <Cell N="TxtAngle" V="0"/>
      <Cell N="LockHeight" V="1"/>
      <Cell N="LockCalcWH" V="1"/>
      <Cell N="NoAlignBox" V="1"/>
      <Cell N="DynFeedback" V="2"/>
      <Cell N="GlueType" V="2"/>
      <Cell N="ObjType" V="2"/>
      <Cell N="NoLiveDynamics" V="1"/>
      <Cell N="ShapeSplittable" V="1"/>
      <Cell N="ConFixedCode" V="1"/>
      <Section N="Geometry" IX="0">
        <Cell N="NoFill" V="1"/>
        <Cell N="NoLine" V="0"/>
        <Cell N="NoShow" V="0"/>
        <Cell N="NoSnap" V="0"/>
        <Row T="MoveTo" IX="1"><Cell N="X" V="0"/><Cell N="Y" V="0"/></Row>
        <Row T="LineTo" IX="2"><Cell N="X" V="1"/><Cell N="Y" V="0"/></Row>
      </Section>
    </Shape>
  </Shapes>
</MasterContents>"#
        .to_string()
}

/// `docProps/app.xml`: what made the file and the names of its pages and
/// masters, which Visio lists in a file's properties.
fn app_xml(d: &VisioDrawing, m: &Masters) -> String {
    let titles: String = (0..d.pages.len())
        .map(|i| page_name(d, i))
        .chain((1..=m.count()).map(|id| m.name(id).to_string()))
        .map(|t| format!("\n      <vt:lpstr>{}</vt:lpstr>", esc(&t)))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes">
  <Application>Corelens</Application>
  <ScaleCrop>false</ScaleCrop>
  <HeadingPairs>
    <vt:vector size="4" baseType="variant">
      <vt:variant><vt:lpstr>Pages</vt:lpstr></vt:variant>
      <vt:variant><vt:i4>{pages}</vt:i4></vt:variant>
      <vt:variant><vt:lpstr>Masters</vt:lpstr></vt:variant>
      <vt:variant><vt:i4>{masters}</vt:i4></vt:variant>
    </vt:vector>
  </HeadingPairs>
  <TitlesOfParts>
    <vt:vector size="{total}" baseType="lpstr">{titles}
    </vt:vector>
  </TitlesOfParts>
  <LinksUpToDate>false</LinksUpToDate>
  <SharedDoc>false</SharedDoc>
  <HyperlinksChanged>false</HyperlinksChanged>
</Properties>"#,
        pages = d.pages.len(),
        masters = m.count(),
        total = d.pages.len() + m.count(),
    )
}

/// Now, as the W3C date and time the core properties take.
fn w3c_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let (y, mo, d) = crate::terminal::civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    format!(
        "{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// `docProps/core.xml`: the title and when it was made. No author: the file
/// is often sent on, and who exported it is not the drawing's business.
fn core_xml(d: &VisioDrawing) -> String {
    let now = w3c_now();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <dc:title>{title}</dc:title>
  <dcterms:created xsi:type="dcterms:W3CDTF">{now}</dcterms:created>
  <dcterms:modified xsi:type="dcterms:W3CDTF">{now}</dcterms:modified>
</cp:coreProperties>"#,
        title = esc(&d.title),
    )
}

/// A box on the page in inches, from a box in diagram pixels.
#[derive(Clone, Copy)]
struct Placed {
    /// Bottom left, in page inches.
    left: f64,
    bottom: f64,
    w: f64,
    h: f64,
}

impl Placed {
    fn new(page_h: f64, x: f64, y: f64, width: f64, height: f64) -> Self {
        let (w, h) = (inches(width), inches(height));
        Placed {
            left: inches(x),
            bottom: page_h - inches(y) - h,
            w,
            h,
        }
    }
    fn centre(&self) -> (f64, f64) {
        (self.left + self.w / 2.0, self.bottom + self.h / 2.0)
    }
    /// A point given as fractions of the box, on the page.
    fn at(&self, (fx, fy): (f64, f64)) -> (f64, f64) {
        (self.left + self.w * fx, self.bottom + self.h * fy)
    }
    /// A page point as fractions of the box. A box with no width or height
    /// puts the point on its middle along that axis.
    fn fraction_of(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let f = |v: f64, from: f64, size: f64| {
            if size.abs() > 1e-9 {
                (v - from) / size
            } else {
                0.5
            }
        };
        (f(x, self.left, self.w), f(y, self.bottom, self.h))
    }
    /// The transform cells and a box outline every page shape starts with.
    fn cells(&self) -> String {
        format!(
            r#"      <Cell N="PinX" V="{px}"/>
      <Cell N="PinY" V="{py}"/>
      <Cell N="Width" V="{w}"/>
      <Cell N="Height" V="{h}"/>
      <Cell N="LocPinX" V="{lpx}" F="Width*0.5"/>
      <Cell N="LocPinY" V="{lpy}" F="Height*0.5"/>
"#,
            px = num(self.left + self.w / 2.0),
            py = num(self.bottom + self.h / 2.0),
            w = num(self.w),
            h = num(self.h),
            lpx = num(self.w / 2.0),
            lpy = num(self.h / 2.0),
        )
    }
}

/// Where one end of a connector is glued: which device, and which of its
/// connection points (a row of its `Connection` section, from 0).
#[derive(Clone, Copy)]
struct Glue {
    shape: usize,
    row: usize,
}

/// The side midpoint of a box nearest to a point: where a link heading for
/// that point leaves the box. `avoid` is a row already used by the other end
/// of a link that starts and finishes on the same box.
fn facing_side(b: &Placed, toward: (f64, f64), avoid: Option<usize>) -> usize {
    (0..SIDE_POINTS)
        .filter(|r| Some(*r) != avoid)
        .min_by(|a, c| {
            let d = |r: usize| {
                let (x, y) = b.at(STANDARD_POINTS[r]);
                (x - toward.0).hypot(y - toward.1)
            };
            d(*a).total_cmp(&d(*c))
        })
        .unwrap_or(0)
}

/// The ports line and the label, each with the font it is written in;
/// only those with text.
fn link_runs(l: &VisioLink) -> Vec<(String, Option<&VisioFont>)> {
    let (a, b) = (l.source_port.trim(), l.target_port.trim());
    let ports = if a.is_empty() && b.is_empty() {
        String::new()
    } else {
        format!("{a} <> {b}").trim().to_string()
    };
    [
        (ports, l.port_font.as_ref()),
        (l.label.clone(), l.label_font.as_ref()),
    ]
    .into_iter()
    .filter(|(t, _)| !t.is_empty())
    .collect()
}

fn link_text(l: &VisioLink) -> String {
    link_runs(l)
        .into_iter()
        .map(|(t, _)| t)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The Character section and the text for a link: the ports and the label
/// each in its own style. Without a style that sets anything the text is
/// written as it always was; with one run it needs no marks in the text.
fn link_styled_text(l: &VisioLink) -> (String, String) {
    let runs = link_runs(l);
    let rows: Vec<String> = runs
        .iter()
        .enumerate()
        .map(|(ix, (_, f))| f.map(|f| character_row(ix, f)).unwrap_or_default())
        .collect();
    let plain = esc(&runs
        .iter()
        .map(|(t, _)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n"));
    if rows.iter().all(String::is_empty) {
        return (String::new(), plain);
    }
    // A run that sets nothing still has its row, which is the default.
    let section: String = rows
        .iter()
        .enumerate()
        .map(|(ix, r)| {
            if r.is_empty() {
                format!("        <Row IX=\"{ix}\">\n        </Row>\n")
            } else {
                r.clone()
            }
        })
        .collect();
    let section = format!("      <Section N=\"Character\">\n{section}      </Section>\n");
    if runs.len() == 1 {
        return (section, plain);
    }
    let text = runs
        .iter()
        .enumerate()
        .map(|(ix, (t, _))| format!("<cp IX=\"{ix}\"/>{}", esc(t)))
        .collect::<Vec<_>>()
        .join("\n");
    (section, text)
}

/// The line cells a link states: colour, weight, pattern, arrows, double.
fn line_cells(l: &VisioLink) -> String {
    let mut out = String::new();
    if let Some(c) = colour(&l.color) {
        let _ = writeln!(out, r#"      <Cell N="LineColor" V="{c}"/>"#);
    }
    if let Some(w) = l.weight.filter(|w| w.is_finite() && *w > 0.0) {
        let _ = writeln!(
            out,
            r#"      <Cell N="LineWeight" V="{}" U="PT"/>"#,
            frac(inches(w.min(48.0)))
        );
    }
    // Visio's own line patterns: 1 solid, 2 dashes, 3 dots, 4 dash and dot.
    let pattern = match l.pattern.trim() {
        "solid" => Some(1),
        "dashed" => Some(2),
        "dotted" => Some(3),
        "dash-dot" => Some(4),
        _ => None,
    };
    if let Some(p) = pattern {
        let _ = writeln!(out, r#"      <Cell N="LinePattern" V="{p}"/>"#);
    }
    // 13 is the filled arrowhead Visio's connectors use.
    let (begin, end) = match l.arrows.trim() {
        "forward" => (false, true),
        "reverse" => (true, false),
        "both" => (true, true),
        _ => (false, false),
    };
    if begin {
        out.push_str("      <Cell N=\"BeginArrow\" V=\"13\"/>\n");
    }
    if end {
        out.push_str("      <Cell N=\"EndArrow\" V=\"13\"/>\n");
    }
    if l.double {
        out.push_str("      <Cell N=\"CompoundType\" V=\"1\"/>\n");
    }
    out
}

/// How Visio routes the connector when it has to: `ShapeRouteStyle` and
/// `ConLineRouteExt`, or nothing for the page's own routing.
fn route_cells(l: &VisioLink) -> &'static str {
    let route = match l.route.trim() {
        "" if l.points.is_empty() => "straight",
        r => r,
    };
    match route {
        "straight" => "      <Cell N=\"ShapeRouteStyle\" V=\"2\"/>\n      <Cell N=\"ConLineRouteExt\" V=\"1\"/>\n",
        "step" => "      <Cell N=\"ShapeRouteStyle\" V=\"1\"/>\n      <Cell N=\"ConLineRouteExt\" V=\"1\"/>\n",
        "curved" => "      <Cell N=\"ConLineRouteExt\" V=\"2\"/>\n",
        _ => "",
    }
}

/// Where a device's name is written when it has a drawing: under it for a
/// glyph standing on the page, beside it inside a card. The text block's
/// cells, in the shape's own inches.
fn text_cells(icon: [f64; 4], outline: bool, b: &Placed) -> String {
    let [ix, iy, iw, ih] = icon.map(inches);
    let (pin_x, pin_y, tw, th) = if outline {
        // Right of the drawing, the full height of the card.
        let left = (ix + iw + inches(9.0)).min(b.w);
        (
            (left + b.w) / 2.0,
            b.h / 2.0,
            (b.w - left).max(inches(20.0)),
            b.h,
        )
    } else {
        // Under the drawing, as wide as the canvas lets a name run.
        let top = (iy + ih).min(b.h);
        let room = (b.h - top).max(inches(14.0));
        (
            b.w / 2.0,
            b.h - top - room / 2.0,
            b.w.max(inches(170.0)),
            room,
        )
    };
    format!(
        r#"      <Cell N="TxtPinX" V="{px}"/>
      <Cell N="TxtPinY" V="{py}"/>
      <Cell N="TxtWidth" V="{tw}"/>
      <Cell N="TxtHeight" V="{th}"/>
      <Cell N="TxtLocPinX" V="{lx}" F="TxtWidth*0.5"/>
      <Cell N="TxtLocPinY" V="{ly}" F="TxtHeight*0.5"/>
      <Cell N="VerticalAlign" V="{va}"/>
"#,
        px = num(pin_x),
        py = num(pin_y),
        tw = num(tw),
        th = num(th),
        lx = num(tw / 2.0),
        ly = num(th / 2.0),
        va = if outline { 1 } else { 0 },
    )
}

/// A picture standing on a device: placed by formulas of the device's own
/// cells, so it moves and grows with the device, and painted from the
/// page's relationship `rel`. The formulas are guarded, so dragging or
/// sizing the picture alone does not replace them and part it from its
/// device.
fn picture_shape(id: usize, device: usize, icon: [f64; 4], b: &Placed, rel: usize) -> String {
    let [ix, iy, iw, ih] = icon.map(inches);
    // The picture's centre and size as fractions of the device, from its
    // bottom left.
    let fx = if b.w > 1e-9 {
        (ix + iw / 2.0) / b.w
    } else {
        0.5
    };
    let fy = if b.h > 1e-9 {
        1.0 - (iy + ih / 2.0) / b.h
    } else {
        0.5
    };
    let fw = if b.w > 1e-9 { iw / b.w } else { 1.0 };
    let fh = if b.h > 1e-9 { ih / b.h } else { 1.0 };
    format!(
        // No name: a shape named like a master's copy is read back as a
        // device of that master, and a picture is part of its device.
        r#"    <Shape ID="{id}" Type="Foreign" LineStyle="0" FillStyle="0" TextStyle="0">
      <Cell N="PinX" V="{px}" F="GUARD(Sheet.{device}!PinX-Sheet.{device}!LocPinX+Sheet.{device}!Width*{fxs})"/>
      <Cell N="PinY" V="{py}" F="GUARD(Sheet.{device}!PinY-Sheet.{device}!LocPinY+Sheet.{device}!Height*{fys})"/>
      <Cell N="Width" V="{w}" F="GUARD(Sheet.{device}!Width*{fws})"/>
      <Cell N="Height" V="{h}" F="GUARD(Sheet.{device}!Height*{fhs})"/>
      <Cell N="LocPinX" V="{lx}" F="Width*0.5"/>
      <Cell N="LocPinY" V="{ly}" F="Height*0.5"/>
      <Cell N="ImgOffsetX" V="0" F="ImgWidth*0"/>
      <Cell N="ImgOffsetY" V="0" F="ImgHeight*0"/>
      <Cell N="ImgWidth" V="{w}" F="Width*1"/>
      <Cell N="ImgHeight" V="{h}" F="Height*1"/>
      <Section N="Geometry" IX="0">
        <Cell N="NoFill" V="1"/>
        <Cell N="NoLine" V="1"/>
        <Cell N="NoShow" V="0"/>
        <Cell N="NoSnap" V="0"/>
{BOX_GEOMETRY}      </Section>
      <ForeignData ForeignType="Bitmap" CompressionType="PNG"><Rel r:id="rId{rel}"/></ForeignData>
    </Shape>
"#,
        px = num(b.left + b.w * fx),
        py = num(b.bottom + b.h * fy),
        w = num(iw),
        h = num(ih),
        lx = num(iw / 2.0),
        ly = num(ih / 2.0),
        fxs = frac(fx),
        fys = frac(fy),
        fws = frac(fw),
        fhs = frac(fh),
    )
}

/// One page: zones at the back, a shape per device with its picture over
/// it, a connector per link, and notes on top. With it, the media the page
/// uses, each by its place in `Art::media`, in the order of its `rId`s.
fn page_xml(d: &VisioPage, masters: &Masters, art: &Art) -> (String, Vec<usize>) {
    let page_h = inches(d.height);
    let mut shapes = String::new();
    let mut next_id = 1usize;

    for z in &d.zones {
        let b = Placed::new(page_h, z.x, z.y, z.width, z.height);
        let mut cells = b.cells();
        cells.push_str(&format!(
            "      <Cell N=\"LineColor\" V=\"{}\"/>\n",
            colour(&z.line).unwrap_or_else(|| "#7f7f7f".into())
        ));
        cells.push_str(&format!(
            "      <Cell N=\"FillForegnd\" V=\"{}\"/>\n",
            colour(&z.fill).unwrap_or_else(|| "#f2f2f2".into())
        ));
        cells.push_str(
            "      <Cell N=\"LinePattern\" V=\"2\"/>\n      <Cell N=\"VerticalAlign\" V=\"0\"/>\n",
        );
        let _ = write!(
            shapes,
            r#"    <Shape ID="{next_id}" Type="Shape" LineStyle="0" FillStyle="0" TextStyle="0">
{cells}      <Section N="Geometry" IX="0">
        <Cell N="NoFill" V="0"/>
        <Cell N="NoLine" V="0"/>
{BOX_GEOMETRY}      </Section>
      <Text>{name}</Text>
    </Shape>
"#,
            name = esc(&z.name),
        );
        next_id += 1;
    }

    // Visio ids start at 1, and connectors reference shapes by id.
    let first_device = next_id;
    let placed: Vec<Placed> = d
        .shapes
        .iter()
        .map(|s| Placed::new(page_h, s.x, s.y, s.width, s.height))
        .collect();
    let mut id_of: HashMap<&str, usize> = HashMap::new();
    for (i, s) in d.shapes.iter().enumerate() {
        id_of.insert(s.id.as_str(), i);
    }
    // Each device's connection points: the standard eight, then every point
    // a link is drawn to that is not one of them already.
    let mut points: Vec<Vec<(f64, f64)>> =
        d.shapes.iter().map(|_| STANDARD_POINTS.to_vec()).collect();
    let mut point_for = |shape: usize, at: [f64; 2]| -> usize {
        let b = &placed[shape];
        let f = b.fraction_of((inches(at[0]), page_h - inches(at[1])));
        let near = |p: &(f64, f64)| {
            let (x, y) = b.at(*p);
            let (tx, ty) = b.at(f);
            (x - tx).hypot(y - ty) < 1e-4
        };
        if let Some(row) = points[shape].iter().position(near) {
            return row;
        }
        points[shape].push(f);
        points[shape].len() - 1
    };

    let page_pt = |p: &[f64; 2]| (inches(p[0]), page_h - inches(p[1]));
    let mut glued: Vec<(usize, Glue, Glue)> = Vec::new();
    for (j, l) in d.links.iter().enumerate() {
        let (Some(&from), Some(&to)) = (id_of.get(l.from.as_str()), id_of.get(l.to.as_str()))
        else {
            continue;
        };
        let begin_row = match l.source_point {
            Some(p) => point_for(from, p),
            None => {
                let toward = l
                    .points
                    .first()
                    .map(page_pt)
                    .or(l.target_point.as_ref().map(page_pt))
                    .unwrap_or_else(|| placed[to].centre());
                facing_side(&placed[from], toward, None)
            }
        };
        let end_row = match l.target_point {
            Some(p) => point_for(to, p),
            None => {
                let toward = l
                    .points
                    .last()
                    .map(page_pt)
                    .or(l.source_point.as_ref().map(page_pt))
                    .unwrap_or_else(|| placed[from].centre());
                facing_side(&placed[to], toward, (from == to).then_some(begin_row))
            }
        };
        glued.push((
            j,
            Glue {
                shape: from,
                row: begin_row,
            },
            Glue {
                shape: to,
                row: end_row,
            },
        ));
    }

    // Zones go at the back; each device's own XML is kept apart until its
    // picture's place in front of or behind it is known.
    let zones_xml = std::mem::take(&mut shapes);
    let mut device_xml: Vec<String> = Vec::with_capacity(d.shapes.len());
    let mut pictures: Vec<(usize, usize)> = Vec::new();
    for (i, s) in d.shapes.iter().enumerate() {
        let id = first_device + i;
        let b = &placed[i];
        let master = master_name(&s.device_type);
        let outline = s.outline.unwrap_or(true);
        let mut cells = b.cells();
        let glyph = art.glyphs.get(&master);
        let picture = art.picture(s);
        // The type's glyph in the drawing's place, unless a picture stands
        // there; what the master draws and this shape does not is deleted.
        let drawn = match (s.icon, glyph) {
            (Some(icon), Some(g)) if picture.is_none() => {
                let [ix, iy, iw, ih] = icon;
                let (sw, sh) = (s.width.max(1e-9), s.height.max(1e-9));
                if g.stroke > 0.0 {
                    let _ = writeln!(
                        cells,
                        r#"      <Cell N="LineWeight" V="{}" U="PT"/>"#,
                        frac(g.stroke * inches(iw.min(ih)))
                    );
                }
                drawing_sections(g, 1, |(fx, fy)| {
                    ((ix + fx * iw) / sw, 1.0 - (iy + (1.0 - fy) * ih) / sh)
                })
            }
            (_, Some(g)) => deleted_sections(g.runs.len(), 1),
            _ => String::new(),
        };
        // Something is drawn in the drawing's place: the picture, or the
        // type's glyph. With neither, the device is its box with its name in
        // it, as it was before it had a drawing.
        let shows = s.icon.is_some() && (picture.is_some() || glyph.is_some());
        let mut paragraph = "";
        if let (Some(icon), true) = (s.icon, shows) {
            cells.push_str(&text_cells(icon, outline, b));
            if outline {
                // Beside the drawing on a card the text starts at its left.
                paragraph = "      <Section N=\"Paragraph\">\n        <Row IX=\"0\">\n          <Cell N=\"HorzAlign\" V=\"0\"/>\n        </Row>\n      </Section>\n";
            }
        }
        if let Some(media) = picture {
            pictures.push((i, media));
        }
        // Without a box, a device over a picture is still filled, though
        // the fill is not seen, so a click on its picture is a click on it.
        let bare = !outline && shows;
        let clear_fill = bare && picture.is_some();
        if clear_fill {
            cells.push_str("      <Cell N=\"FillForegndTrans\" V=\"1\"/>\n      <Cell N=\"FillBkgndTrans\" V=\"1\"/>\n");
        }
        if let Some(c) = colour(&s.line) {
            cells.push_str(&format!("      <Cell N=\"LineColor\" V=\"{c}\"/>\n"));
        }
        if let Some(c) = colour(&s.fill) {
            cells.push_str(&format!("      <Cell N=\"FillForegnd\" V=\"{c}\"/>\n"));
        }
        let text: Vec<&str> = std::iter::once(s.name.as_str())
            .chain(s.caption.iter().map(String::as_str))
            .filter(|t| !t.trim().is_empty())
            .collect();
        // The name in its own style when it has one; a name left empty has
        // no line of its own to style.
        let named = !s.name.trim().is_empty();
        let (chars, text) = styled_text(s.font.as_ref().filter(|_| named), &text);
        // Named as Visio names a copy of a master, `Router.12`, which is
        // also what the importer takes the type from.
        device_xml.push(format!(
            r#"    <Shape ID="{id}" NameU="{name}.{id}" Name="{name}.{id}" Type="Shape" Master="{mid}" LineStyle="0" FillStyle="0" TextStyle="0">
{cells}{conn}      <Section N="Geometry" IX="0">
        <Cell N="NoFill" V="{no_fill}"/>
        <Cell N="NoLine" V="{no_line}"/>
{BOX_GEOMETRY}      </Section>
{drawn}{paragraph}{chars}{props}      <Text>{text}</Text>
    </Shape>
"#,
            no_fill = u8::from(bare && !clear_fill),
            no_line = u8::from(bare),
            name = esc_attr(&master),
            mid = masters.id_of(&master),
            conn = connection_section(&points[i], b.w, b.h),
            props = property_section(&s.data),
        ));
    }
    next_id = first_device + d.shapes.len();

    // Connectors, each glued at both ends to a connection point. The ends'
    // formulas put them on those points, and the triggers make Visio work the
    // connector out again when either device moves; until one does, the
    // route written here is the route.
    let mut connects = String::new();
    let connector_master = masters.connector();
    for (j, begin, end) in glued {
        let l = &d.links[j];
        let id = next_id;
        next_id += 1;
        let (from_id, to_id) = (first_device + begin.shape, first_device + end.shape);
        let (ax, ay) = placed[begin.shape].at(points[begin.shape][begin.row]);
        let (bx, by) = placed[end.shape].at(points[end.shape][end.row]);
        let (w, h) = (bx - ax, by - ay);
        // The run in the connector's own coordinates, which start on its
        // begin point: Visio pins a connector at its middle with `LocPin`
        // half its (possibly negative) width and height.
        let mut rows = String::from("        <Row T=\"MoveTo\" IX=\"1\"><Cell N=\"X\" V=\"0\"/><Cell N=\"Y\" V=\"0\"/></Row>\n");
        let mut ix = 2;
        for p in &l.points {
            let (x, y) = page_pt(p);
            let _ = writeln!(
                rows,
                r#"        <Row T="LineTo" IX="{ix}"><Cell N="X" V="{}"/><Cell N="Y" V="{}"/></Row>"#,
                num(x - ax),
                num(y - ay)
            );
            ix += 1;
        }
        let _ = writeln!(
            rows,
            r#"        <Row T="LineTo" IX="{ix}"><Cell N="X" V="{}"/><Cell N="Y" V="{}"/></Row>"#,
            num(w),
            num(h)
        );
        let text = link_text(l);
        let (link_chars, link_label) = link_styled_text(l);
        let longest = text.lines().map(|t| t.chars().count()).max().unwrap_or(0) as f64;
        let lines = text.lines().count().max(1) as f64;
        // What Visio's text formulas would give for 8 pt text; it works them
        // out again as soon as the text changes.
        let (tw, th) = ((longest * 0.0611).max(5.0 / 9.0), lines * 0.1333 + 0.0556);
        let (pb, pe) = (begin.row + 1, end.row + 1);
        let _ = write!(
            shapes,
            r#"    <Shape ID="{id}" NameU="{cn}.{id}" Name="{cn}.{id}" Type="Shape" Master="{connector_master}" LineStyle="0" FillStyle="0" TextStyle="0">
      <Cell N="PinX" V="{px}" F="GUARD((BeginX+EndX)/2)"/>
      <Cell N="PinY" V="{py}" F="GUARD((BeginY+EndY)/2)"/>
      <Cell N="Width" V="{wv}" F="GUARD(EndX-BeginX)"/>
      <Cell N="Height" V="{hv}" F="GUARD(EndY-BeginY)"/>
      <Cell N="LocPinX" V="{lpx}" F="GUARD(Width*0.5)"/>
      <Cell N="LocPinY" V="{lpy}" F="GUARD(Height*0.5)"/>
      <Cell N="BeginX" V="{axv}" F="PAR(PNT(Sheet.{from_id}!Connections.X{pb},Sheet.{from_id}!Connections.Y{pb}))"/>
      <Cell N="BeginY" V="{ayv}" F="PAR(PNT(Sheet.{from_id}!Connections.X{pb},Sheet.{from_id}!Connections.Y{pb}))"/>
      <Cell N="EndX" V="{bxv}" F="PAR(PNT(Sheet.{to_id}!Connections.X{pe},Sheet.{to_id}!Connections.Y{pe}))"/>
      <Cell N="EndY" V="{byv}" F="PAR(PNT(Sheet.{to_id}!Connections.X{pe},Sheet.{to_id}!Connections.Y{pe}))"/>
      <Cell N="TxtPinX" V="{tpx}" F="Width*0.5"/>
      <Cell N="TxtPinY" V="{tpy}" F="Height*0.5"/>
      <Cell N="TxtWidth" V="{twv}" F="MAX(TEXTWIDTH(TheText),5*Char.Size)"/>
      <Cell N="TxtHeight" V="{thv}" F="TEXTHEIGHT(TheText,TxtWidth)"/>
      <Cell N="TxtLocPinX" V="{tlx}" F="TxtWidth*0.5"/>
      <Cell N="TxtLocPinY" V="{tly}" F="TxtHeight*0.5"/>
      <Cell N="BegTrigger" V="2" F="_XFTRIGGER(Sheet.{from_id}!EventXFMod)"/>
      <Cell N="EndTrigger" V="2" F="_XFTRIGGER(Sheet.{to_id}!EventXFMod)"/>
      <Cell N="ObjType" V="2"/>
      <Cell N="ConFixedCode" V="1"/>
{route}{line}      <Section N="Geometry" IX="0">
        <Cell N="NoFill" V="1"/>
        <Cell N="NoLine" V="0"/>
        <Cell N="NoShow" V="0"/>
        <Cell N="NoSnap" V="0"/>
{rows}      </Section>
{chars}{props}      <Text>{label}</Text>
    </Shape>
"#,
            cn = CONNECTOR_MASTER,
            px = num((ax + bx) / 2.0),
            py = num((ay + by) / 2.0),
            wv = num(w),
            hv = num(h),
            lpx = num(w / 2.0),
            lpy = num(h / 2.0),
            axv = num(ax),
            ayv = num(ay),
            bxv = num(bx),
            byv = num(by),
            tpx = num(w / 2.0),
            tpy = num(h / 2.0),
            twv = num(tw),
            thv = num(th),
            tlx = num(tw / 2.0),
            tly = num(th / 2.0),
            route = route_cells(l),
            line = line_cells(l),
            props = property_section(&l.data),
            chars = link_chars,
            label = link_label,
        );
        // Glue: which end of the connector is held by which point. A
        // connection point is part 100 and up, by its row.
        let _ = write!(
            connects,
            r#"    <Connect FromSheet="{id}" FromCell="BeginX" FromPart="9" ToSheet="{from_id}" ToCell="Connections.X{pb}" ToPart="{tpb}"/>
    <Connect FromSheet="{id}" FromCell="EndX" FromPart="12" ToSheet="{to_id}" ToCell="Connections.X{pe}" ToPart="{tpe}"/>
"#,
            tpb = 100 + begin.row,
            tpe = 100 + end.row,
        );
    }

    // Pictures on their devices, each media part related once: behind a
    // device without a box, which a click on the picture then selects, and
    // in front of a card, whose fill would hide it.
    let connectors_xml = std::mem::take(&mut shapes);
    let mut behind: Vec<String> = vec![String::new(); d.shapes.len()];
    let mut in_front: Vec<String> = vec![String::new(); d.shapes.len()];
    let mut media: Vec<usize> = Vec::new();
    for (i, m) in pictures {
        let rel = match media.iter().position(|x| *x == m) {
            Some(r) => r + 1,
            None => {
                media.push(m);
                media.len()
            }
        };
        let icon = d.shapes[i]
            .icon
            .unwrap_or([0.0, 0.0, d.shapes[i].width, d.shapes[i].height]);
        let xml = picture_shape(next_id, first_device + i, icon, &placed[i], rel);
        if d.shapes[i].outline.unwrap_or(true) {
            in_front[i] = xml;
        } else {
            behind[i] = xml;
        }
        next_id += 1;
    }
    shapes = zones_xml;
    for ((b, dev), f) in behind.iter().zip(&device_xml).zip(&in_front) {
        shapes.push_str(b);
        shapes.push_str(dev);
        shapes.push_str(f);
    }
    shapes.push_str(&connectors_xml);

    for n in &d.notes {
        let b = Placed::new(page_h, n.x, n.y, n.width, n.height);
        // A note is one run of text: its style is all of it.
        let (chars, text) = styled_text(n.font.as_ref(), &[n.text.as_str()]);
        let _ = write!(
            shapes,
            r#"    <Shape ID="{next_id}" Type="Shape" LineStyle="0" FillStyle="0" TextStyle="0">
{cells}      <Section N="Geometry" IX="0">
        <Cell N="NoFill" V="1"/>
        <Cell N="NoLine" V="1"/>
{BOX_GEOMETRY}      </Section>
{chars}      <Text>{text}</Text>
    </Shape>
"#,
            cells = b.cells(),
        );
        next_id += 1;
    }

    // An empty collection is left out rather than written empty.
    let shapes = if shapes.is_empty() {
        String::new()
    } else {
        format!("  <Shapes>\n{shapes}  </Shapes>\n")
    };
    let connects = if connects.is_empty() {
        String::new()
    } else {
        format!("  <Connects>\n{connects}  </Connects>\n")
    };
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<PageContents xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xml:space="preserve">
{shapes}{connects}</PageContents>"#
    );
    (xml, media)
}

/// A page's relationships to the pictures on it.
fn page_rels(media: &[usize]) -> String {
    let rels: String = media
        .iter()
        .enumerate()
        .map(|(r, m)| format!("\n  <Relationship Id=\"rId{}\" Type=\"{IMAGE_REL}\" Target=\"../media/image{}.png\"/>", r + 1, m + 1))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}
</Relationships>"#
    )
}

/// The relationship from a page to a picture on it.
const IMAGE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

/// The whole `.vsdx` as bytes.
pub fn to_vsdx(d: &VisioDrawing) -> Result<Vec<u8>, String> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    if d.pages.is_empty() {
        return Err("There are no pages to draw.".into());
    }
    let masters = Masters::of(d);
    let art = Art::of(d);
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut put_bytes = |name: &str, body: &[u8]| -> Result<(), String> {
            zip.start_file(name, opts).map_err(|e| e.to_string())?;
            zip.write_all(body).map_err(|e| e.to_string())
        };
        let mut put = |name: &str, body: String| put_bytes(name, body.as_bytes());
        put(
            "[Content_Types].xml",
            content_types(d.pages.len(), masters.count(), !art.media.is_empty()),
        )?;
        put("_rels/.rels", package_rels())?;
        put("docProps/app.xml", app_xml(d, &masters))?;
        put("docProps/core.xml", core_xml(d))?;
        put("visio/document.xml", document_xml())?;
        put("visio/_rels/document.xml.rels", document_rels())?;
        put("visio/masters/masters.xml", masters_xml(&masters))?;
        put(
            "visio/masters/_rels/masters.xml.rels",
            masters_rels(masters.count()),
        )?;
        for id in 1..=masters.count() {
            let body = if id == masters.connector() {
                connector_master_xml()
            } else {
                device_master_xml(art.glyphs.get(masters.name(id)))
            };
            put(&format!("visio/masters/master{id}.xml"), body)?;
        }
        put("visio/pages/pages.xml", pages_xml(d))?;
        put(
            "visio/pages/_rels/pages.xml.rels",
            pages_rels(d.pages.len()),
        )?;
        for (i, page) in d.pages.iter().enumerate() {
            let (xml, media) = page_xml(page, &masters, &art);
            put(&format!("visio/pages/page{}.xml", i + 1), xml)?;
            if !media.is_empty() {
                put(
                    &format!("visio/pages/_rels/page{}.xml.rels", i + 1),
                    page_rels(&media),
                )?;
            }
        }
        for (m, png) in art.media.iter().enumerate() {
            put_bytes(&format!("visio/media/image{}.png", m + 1), png)?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn shape(id: &str, name: &str, x: f64, y: f64) -> VisioShape {
        VisioShape {
            id: id.into(),
            name: name.into(),
            x,
            y,
            width: 192.0,
            height: 96.0,
            ..Default::default()
        }
    }

    fn link(from: &str, to: &str, label: &str) -> VisioLink {
        VisioLink {
            from: from.into(),
            to: to.into(),
            label: label.into(),
            ..Default::default()
        }
    }

    fn lab() -> VisioDrawing {
        VisioDrawing {
            title: "Lab network".into(),
            pages: vec![VisioPage {
                name: String::new(),
                width: 1584.0,
                height: 1224.0,
                shapes: vec![
                    shape("a", "9300-LAB", 96.0, 96.0),
                    shape("b", "Cisco-Rack1-3850", 768.0, 480.0),
                ],
                links: vec![link("a", "b", "Po1")],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// Everything the payload can say, on two pages: typed and coloured
    /// devices with captions and Shape Data, a zone, a note, and links with
    /// ports, end points, routes and line styles.
    fn full() -> VisioDrawing {
        let mut core = shape("fw", "EDGE-FW1", 96.0, 96.0);
        core.device_type = "firewall".into();
        core.caption = vec!["192.0.2.1".into()];
        core.fill = "#FFEEDD".into();
        core.line = "#c00".into();
        core.data = vec![
            VisioDatum {
                label: "Serial".into(),
                value: "FAKE-SERIAL-0001".into(),
            },
            VisioDatum {
                label: "Site".into(),
                value: "Lab\nrow 2".into(),
            },
        ];
        // Drawn as a glyph standing on the page, the name under it.
        core.icon = Some([73.0, 4.0, 46.0, 46.0]);
        core.outline = Some(false);
        let mut sw = shape("sw", "CORE-SW1", 768.0, 480.0);
        sw.device_type = "core-switch".into();
        // Drawn as a card, the glyph at its left.
        sw.icon = Some([10.0, 33.0, 30.0, 30.0]);
        sw.outline = Some(true);
        let mut ap = shape("ap", "AP-1", 96.0, 768.0);
        ap.device_type = "access-point".into();
        // A place for a drawing, and no glyph sent for its type.
        ap.icon = Some([73.0, 4.0, 46.0, 46.0]);
        let mut uplink = link("fw", "sw", "Uplink");
        uplink.source_port = "Gi0/1".into();
        uplink.target_port = "Te1/0/1".into();
        // Out of the firewall's right side a quarter of the way down, along,
        // down, and into the switch's top at its left third.
        uplink.source_point = Some([288.0, 120.0]);
        uplink.points = vec![[528.0, 120.0], [528.0, 400.0], [832.0, 400.0]];
        uplink.target_point = Some([832.0, 480.0]);
        uplink.route = "step".into();
        uplink.color = "#0070C0".into();
        uplink.weight = Some(3.0);
        uplink.pattern = "dashed".into();
        uplink.arrows = "forward".into();
        uplink.double = true;
        uplink.data = vec![VisioDatum {
            label: "Circuit".into(),
            value: "LAB-CIRCUIT-1".into(),
        }];
        let mut wifi = link("sw", "ap", "");
        wifi.source_port = "Gi1/0/2".into();
        wifi.target_port = "Gi0".into();
        wifi.route = "curved".into();
        wifi.pattern = "dotted".into();
        wifi.arrows = "both".into();
        let first = VisioPage {
            name: "Core".into(),
            width: 1584.0,
            height: 1224.0,
            shapes: vec![core, sw, ap],
            links: vec![uplink, wifi],
            zones: vec![VisioZone {
                name: "DMZ".into(),
                x: 48.0,
                y: 48.0,
                width: 320.0,
                height: 240.0,
                fill: "#eef".into(),
                line: String::new(),
            }],
            notes: vec![VisioNote {
                text: "Change window: Saturday".into(),
                x: 1000.0,
                y: 96.0,
                width: 300.0,
                height: 60.0,
                font: None,
            }],
        };
        let mut second = lab();
        second.pages[0].name = "Branch".into();
        VisioDrawing {
            title: "Lab".into(),
            pages: vec![first, second.pages.remove(0)],
            glyphs: vec![
                VisioGlyph {
                    device_type: "firewall".into(),
                    svg: FIREWALL_GLYPH.into(),
                },
                VisioGlyph {
                    device_type: "core-switch".into(),
                    svg: SWITCH_GLYPH.into(),
                },
            ],
            images: Vec::new(),
        }
    }

    /// Glyphs written as the app writes its own: on a 24-unit grid, stroked,
    /// and without the SVG namespace, which markup made for a page leaves
    /// out.
    const FIREWALL_GLYPH: &str = r##"<svg viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2"></rect><path d="M3 9h18M3 14h18M9 4v5M15 9v5M9 14v6"></path></svg>"##;
    const SWITCH_GLYPH: &str = r##"<svg viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.6" aria-hidden="true"><circle cx="12" cy="12" r="9"></circle><path d="M7 10h10l-2-2M17 14H7l2 2"></path></svg>"##;

    /// A picture, as an imported stencil's artwork arrives: SVG in a
    /// base64 `data:` URL.
    fn picture_url() -> String {
        use base64::Engine as _;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><rect x="1" y="1" width="38" height="18" fill="#c00000"/><circle cx="10" cy="10" r="4" fill="#ffffff"/></svg>"##;
        format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(svg)
        )
    }

    /// The fullest drawing with the firewall drawn from a picture.
    fn pictured() -> VisioDrawing {
        let mut d = full();
        d.images = vec![VisioImage {
            id: "art-1".into(),
            data_url: picture_url(),
        }];
        d.pages[0].shapes[0].image = "art-1".into();
        d
    }

    fn sections<'a, 'i>(shape: roxmltree::Node<'a, 'i>) -> Vec<roxmltree::Node<'a, 'i>> {
        shape
            .children()
            .filter(|c| c.has_tag_name("Section") && c.attribute("N") == Some("Geometry"))
            .collect()
    }

    /// Every `X` and `Y` of a section's rows.
    fn row_points(section: roxmltree::Node) -> Vec<(f64, f64)> {
        section
            .children()
            .filter(|r| r.has_tag_name("Row"))
            .map(|r| {
                let v = |n: &str| {
                    cell_of(r, n)
                        .and_then(|c| c.attribute("V"))
                        .unwrap()
                        .parse::<f64>()
                        .unwrap()
                };
                (v("X"), v("Y"))
            })
            .collect()
    }

    fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).expect("zip");
        let mut out = BTreeMap::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).expect("entry");
            let mut body = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut body).expect("read");
            out.insert(f.name().expect("a name").into_owned(), body);
        }
        out
    }

    fn part(bytes: &[u8], name: &str) -> String {
        let all = parts(bytes);
        String::from_utf8(
            all.get(name)
                .unwrap_or_else(|| panic!("missing part {name}"))
                .clone(),
        )
        .expect("utf-8")
    }

    /// `visio/pages/_rels/pages.xml.rels` → `visio/pages/pages.xml`.
    fn source_of(rels: &str) -> String {
        let (dir, file) = rels.rsplit_once('/').unwrap_or(("", rels));
        let dir = dir.trim_end_matches("_rels").trim_end_matches('/');
        let file = file.trim_end_matches(".rels");
        if dir.is_empty() {
            file.to_string()
        } else {
            format!("{dir}/{file}")
        }
    }

    /// A relationship's target, from the folder of the part it belongs to.
    fn resolve(source: &str, target: &str) -> String {
        if let Some(abs) = target.strip_prefix('/') {
            return abs.to_string();
        }
        let mut segs: Vec<&str> = source.split('/').collect();
        segs.pop();
        for s in target.split('/') {
            match s {
                ".." => {
                    segs.pop();
                }
                "." | "" => {}
                s => segs.push(s),
            }
        }
        segs.join("/")
    }

    fn cell_of<'a, 'i>(
        node: roxmltree::Node<'a, 'i>,
        name: &str,
    ) -> Option<roxmltree::Node<'a, 'i>> {
        node.children()
            .find(|c| c.has_tag_name("Cell") && c.attribute("N") == Some(name))
    }

    /// Every sheet reference in a formula: `Sheet.4!Connections.X2` gives
    /// (4, "Connections.X2").
    fn sheet_refs(formula: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut rest = formula;
        while let Some(at) = rest.find("Sheet.") {
            rest = &rest[at + 6..];
            let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let after = &rest[id.len()..];
            if let Some(cell) = after.strip_prefix('!') {
                let name: String = cell
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
                    .collect();
                out.push((id, name));
            }
        }
        out
    }

    /// Each kind of relationship, by the end of its type, and the content
    /// type its target must have.
    const PART_TYPES: &[(&str, &str)] = &[
        (
            "/relationships/document",
            "application/vnd.ms-visio.drawing.main+xml",
        ),
        ("/relationships/pages", "application/vnd.ms-visio.pages+xml"),
        ("/relationships/page", "application/vnd.ms-visio.page+xml"),
        (
            "/relationships/masters",
            "application/vnd.ms-visio.masters+xml",
        ),
        (
            "/relationships/master",
            "application/vnd.ms-visio.master+xml",
        ),
        (
            "/metadata/core-properties",
            "application/vnd.openxmlformats-package.core-properties+xml",
        ),
        (
            "/relationships/extended-properties",
            "application/vnd.openxmlformats-officedocument.extended-properties+xml",
        ),
    ];

    /// The package is complete and agrees with itself, which is what Visio
    /// checks before it offers to repair a file:
    /// - every part parses, and every part has a content type;
    /// - every `Override` names a part that is there;
    /// - every relationship's target is there, ids are unique per file, and
    ///   the target of each kind of relationship has that kind's content type;
    /// - every part but the content types and the relationships is reached
    ///   by a relationship;
    /// - every `r:id` a part uses is one of its relationships;
    /// - every style a shape names is in the document's style sheet;
    /// - on each page, shape ids are unique, every `Master` is a master,
    ///   every `Connect` joins shapes that are there at a connection point
    ///   that is there, and every sheet a formula names is on the page.
    fn assert_consistent(bytes: &[u8]) {
        let all = parts(bytes);
        let text = |name: &str| {
            String::from_utf8(all[name].clone())
                .unwrap_or_else(|e| panic!("{name} is not UTF-8: {e}"))
        };
        for name in all
            .keys()
            .filter(|n| n.ends_with(".xml") || n.ends_with(".rels"))
        {
            roxmltree::Document::parse(&text(name))
                .unwrap_or_else(|e| panic!("{name} does not parse: {e}"));
        }

        let types = text("[Content_Types].xml");
        let types = roxmltree::Document::parse(&types).unwrap();
        let defaults: BTreeMap<String, String> = types
            .descendants()
            .filter(|n| n.has_tag_name("Default"))
            .map(|n| {
                (
                    n.attribute("Extension").unwrap().to_ascii_lowercase(),
                    n.attribute("ContentType").unwrap().to_string(),
                )
            })
            .collect();
        let overrides: BTreeMap<String, String> = types
            .descendants()
            .filter(|n| n.has_tag_name("Override"))
            .map(|n| {
                (
                    n.attribute("PartName")
                        .unwrap()
                        .trim_start_matches('/')
                        .to_string(),
                    n.attribute("ContentType").unwrap().to_string(),
                )
            })
            .collect();
        for name in overrides.keys() {
            assert!(
                all.contains_key(name),
                "an Override names {name}, which is not in the package"
            );
        }
        for name in all.keys().filter(|n| *n != "[Content_Types].xml") {
            let ext = name.rsplit('.').next().unwrap().to_ascii_lowercase();
            assert!(
                overrides.contains_key(name) || defaults.contains_key(&ext),
                "{name} has no content type"
            );
        }

        let mut reached: BTreeSet<String> = BTreeSet::new();
        let mut rels_of: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for name in all.keys().filter(|n| n.ends_with(".rels")) {
            let source = source_of(name);
            assert!(
                source.is_empty() || all.contains_key(&source),
                "{name} belongs to {source}, which is not there"
            );
            let body = text(name);
            let doc = roxmltree::Document::parse(&body).unwrap();
            let mut ids = BTreeMap::new();
            for r in doc.descendants().filter(|n| n.has_tag_name("Relationship")) {
                let id = r.attribute("Id").unwrap().to_string();
                let target = resolve(&source, r.attribute("Target").unwrap());
                assert!(
                    all.contains_key(&target),
                    "{name}: {id} points at {target}, which is not there"
                );
                assert!(
                    ids.insert(id.clone(), target.clone()).is_none(),
                    "{name}: {id} is used twice"
                );
                let kind = r.attribute("Type").unwrap();
                if let Some((_, want)) = PART_TYPES.iter().find(|(rel, _)| kind.ends_with(rel)) {
                    assert_eq!(
                        overrides.get(&target).map(String::as_str),
                        Some(*want),
                        "{name}: {id} is a {kind} whose part is not typed as one"
                    );
                }
                reached.insert(target);
            }
            rels_of.insert(source, ids);
        }
        for name in all
            .keys()
            .filter(|n| *n != "[Content_Types].xml" && !n.ends_with(".rels"))
        {
            assert!(reached.contains(name), "nothing points at {name}");
        }

        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        for name in all
            .keys()
            .filter(|n| n.ends_with(".xml") && !n.starts_with('['))
        {
            let body = text(name);
            let doc = roxmltree::Document::parse(&body).unwrap();
            for n in doc.descendants().filter(|n| n.is_element()) {
                if let Some(id) = n.attribute((R, "id")) {
                    assert!(
                        rels_of.get(name).is_some_and(|r| r.contains_key(id)),
                        "{name} uses {id}, which is not one of its relationships"
                    );
                }
            }
        }

        let document = text("visio/document.xml");
        let document = roxmltree::Document::parse(&document).unwrap();
        let styles: BTreeSet<&str> = document
            .descendants()
            .filter(|n| n.has_tag_name("StyleSheet"))
            .filter_map(|n| n.attribute("ID"))
            .collect();
        let masters = text("visio/masters/masters.xml");
        let masters = roxmltree::Document::parse(&masters).unwrap();
        let master_ids: BTreeSet<&str> = masters
            .descendants()
            .filter(|n| n.has_tag_name("Master"))
            .filter_map(|n| n.attribute("ID"))
            .collect();

        for name in all.keys().filter(|n| {
            (n.starts_with("visio/pages/page") || n.starts_with("visio/masters/master"))
                && n.ends_with(".xml")
        }) {
            let body = text(name);
            let doc = roxmltree::Document::parse(&body).unwrap();
            for n in doc.descendants().filter(|n| n.is_element()) {
                for attr in ["LineStyle", "FillStyle", "TextStyle"] {
                    if let Some(s) = n.attribute(attr) {
                        assert!(
                            styles.contains(s),
                            "{name}: {attr} {s} is not in the style sheet"
                        );
                    }
                }
            }
            if !name.starts_with("visio/pages/page") || name.ends_with("pages.xml") {
                continue;
            }
            let shapes: Vec<roxmltree::Node> = doc
                .descendants()
                .filter(|n| n.has_tag_name("Shape"))
                .collect();
            let mut by_id: BTreeMap<&str, roxmltree::Node> = BTreeMap::new();
            for s in &shapes {
                let id = s.attribute("ID").expect("a shape has an id");
                assert!(by_id.insert(id, *s).is_none(), "{name}: shape {id} twice");
                if let Some(m) = s.attribute("Master") {
                    assert!(
                        master_ids.contains(m),
                        "{name}: shape {id} is drawn from master {m}, which is not there"
                    );
                }
            }
            let has_point = |sheet: &str, cell: &str| -> bool {
                let Some(s) = by_id.get(sheet) else {
                    return false;
                };
                let Some(n) = cell
                    .strip_prefix("Connections.X")
                    .or_else(|| cell.strip_prefix("Connections.Y"))
                else {
                    return true;
                };
                let Ok(n) = n.parse::<usize>() else {
                    return false;
                };
                let ix = n.saturating_sub(1).to_string();
                n >= 1
                    && s.children()
                        .filter(|c| {
                            c.has_tag_name("Section") && c.attribute("N") == Some("Connection")
                        })
                        .flat_map(|c| c.children())
                        .any(|r| r.has_tag_name("Row") && r.attribute("IX") == Some(ix.as_str()))
            };
            for c in doc.descendants().filter(|n| n.has_tag_name("Connect")) {
                let (from, to, cell) = (
                    c.attribute("FromSheet").unwrap(),
                    c.attribute("ToSheet").unwrap(),
                    c.attribute("ToCell").unwrap(),
                );
                assert!(
                    by_id.contains_key(from),
                    "{name}: a Connect from {from}, which is not there"
                );
                assert!(
                    has_point(to, cell),
                    "{name}: a Connect to {to}!{cell}, which is not there"
                );
                if let Some(n) = cell.strip_prefix("Connections.X") {
                    let n: usize = n.parse().unwrap();
                    assert_eq!(
                        c.attribute("ToPart"),
                        Some((99 + n).to_string().as_str()),
                        "{name}: the part of {to}!{cell}"
                    );
                }
            }
            for s in &shapes {
                for c in s.descendants().filter(|n| n.has_tag_name("Cell")) {
                    for (sheet, cell) in c.attribute("F").map(sheet_refs).unwrap_or_default() {
                        assert!(
                            has_point(&sheet, &cell),
                            "{name}: shape {} refers to Sheet.{sheet}!{cell}, which is not there",
                            s.attribute("ID").unwrap()
                        );
                    }
                }
            }
        }
    }

    /// The parts that make a package what it is: the content types it
    /// declares and the kinds of relationship it uses.
    fn kinds(bytes: &[u8]) -> (BTreeSet<String>, BTreeSet<String>) {
        let all = parts(bytes);
        let mut types = BTreeSet::new();
        let mut rels = BTreeSet::new();
        for (name, body) in &all {
            let body = String::from_utf8_lossy(body);
            let Ok(doc) = roxmltree::Document::parse(&body) else {
                continue;
            };
            if name == "[Content_Types].xml" {
                types.extend(
                    doc.descendants()
                        .filter_map(|n| n.attribute("ContentType"))
                        .map(str::to_string),
                );
            } else if name.ends_with(".rels") {
                rels.extend(
                    doc.descendants()
                        .filter_map(|n| n.attribute("Type"))
                        .map(str::to_string),
                );
            }
        }
        (types, rels)
    }

    /// A package with one part changed, or left out where `edit` gives `None`.
    fn with_part(bytes: &[u8], name: &str, edit: impl Fn(&str) -> Option<String>) -> Vec<u8> {
        use std::io::Write;
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            for (n, body) in parts(bytes) {
                let body = if n == name {
                    let was = String::from_utf8(body).unwrap();
                    match edit(&was) {
                        Some(changed) => {
                            assert_ne!(changed, was, "the edit to {name} changed nothing");
                            changed.into_bytes()
                        }
                        None => continue,
                    }
                } else {
                    body
                };
                zip.start_file(n.as_str(), zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(&body).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    /// The check is not a formality: each of these breaks it.
    #[test]
    fn the_consistency_check_finds_a_broken_package() {
        let good = to_vsdx(&full()).expect("vsdx");
        assert_consistent(&good);
        let broken: Vec<(&str, Vec<u8>)> = vec![
            (
                "a master's content type",
                with_part(&good, "[Content_Types].xml", |s| {
                    Some(s.replace(r#"<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/>"#, ""))
                }),
            ),
            (
                "a relationship's target",
                with_part(&good, "visio/masters/master2.xml", |_| None),
            ),
            (
                "an id used twice",
                with_part(&good, "_rels/.rels", |s| {
                    Some(s.replace(r#"Id="rId3""#, r#"Id="rId2""#))
                }),
            ),
            (
                "a part nothing points at",
                with_part(&good, "visio/_rels/document.xml.rels", |s| {
                    Some(s.replace(r#"<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>"#, ""))
                }),
            ),
            (
                "a connection point",
                with_part(&good, "visio/pages/page1.xml", |s| {
                    Some(s.replacen(
                        r#"ToCell="Connections.X9" ToPart="108""#,
                        r#"ToCell="Connections.X40" ToPart="139""#,
                        1,
                    ))
                }),
            ),
            (
                "a sheet in a formula",
                with_part(&good, "visio/pages/page1.xml", |s| {
                    Some(s.replacen("_XFTRIGGER(Sheet.2!", "_XFTRIGGER(Sheet.99!", 1))
                }),
            ),
            (
                "a master",
                with_part(&good, "visio/pages/page1.xml", |s| {
                    Some(s.replacen(r#"Master="1""#, r#"Master="77""#, 1))
                }),
            ),
            (
                "a style",
                with_part(&good, "visio/pages/page1.xml", |s| {
                    Some(s.replacen(r#"LineStyle="0""#, r#"LineStyle="3""#, 1))
                }),
            ),
            (
                "well-formed XML",
                with_part(&good, "docProps/app.xml", |s| {
                    Some(s.replace("</Properties>", ""))
                }),
            ),
        ];
        for (what, bytes) in broken {
            let caught = std::panic::catch_unwind(|| assert_consistent(&bytes)).is_err();
            assert!(caught, "a package with a broken {what} passed the check");
        }
    }

    fn visios_own() -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/blue-box.vsdx"),
        )
        .expect("the Visio-saved fixture")
    }

    /// A link's ports and its label, written and read back. The export
    /// used to write the label alone where a link had one, and to join two
    /// ports with a character its own reader does not split on: a drawing
    /// exported and brought back had no ports on any link.
    #[test]
    fn a_links_ports_and_label_survive_the_file() {
        let mut d = lab();
        d.pages[0].links = vec![
            link("a", "b", "Gi0/1 <> Gi0/2\nTrunk VLAN 10,20,30"),
            link("a", "b", "Gi0/3 \u{2194} Gi0/4"),
            // Ports nothing would take for ports by their look.
            VisioLink {
                source_port: "vmnic2".into(),
                target_port: "fc0".into(),
                ..link("a", "b", "Storage fabric B")
            },
            VisioLink {
                source_port: "ha1".into(),
                target_port: "ha1".into(),
                ..link("a", "b", "")
            },
            VisioLink {
                target_port: "wan".into(),
                ..link("a", "b", "")
            },
        ];
        let read = corelens_formats::visio_import::import_vsdx(&to_vsdx(&d).expect("vsdx"))
            .expect("reads back");
        let links = &read.pages[0].links;
        assert_eq!(links.len(), 5);
        let with = |port: &str| {
            links
                .iter()
                .find(|l| l.source_port == port)
                .unwrap_or_else(|| panic!("a link from {port}: {links:?}"))
        };
        assert_eq!(
            (
                with("Gi0/1").target_port.as_str(),
                with("Gi0/1").label.as_str()
            ),
            ("Gi0/2", "Trunk VLAN 10,20,30")
        );
        assert_eq!(
            with("Gi0/3").target_port,
            "Gi0/4",
            "the arrow an earlier version wrote between two ports"
        );
        // Each port once: the pair is not the line's label as well.
        let said: Vec<_> = links[1..]
            .iter()
            .map(|l| {
                (
                    l.source_port.as_str(),
                    l.target_port.as_str(),
                    l.label.as_str(),
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                ("Gi0/3", "Gi0/4", ""),
                ("vmnic2", "fc0", "Storage fabric B"),
                ("ha1", "ha1", ""),
                ("", "wan", "")
            ]
        );
    }

    #[test]
    fn the_package_holds_every_part_visio_requires() {
        let bytes = to_vsdx(&lab()).expect("vsdx");
        assert_eq!(&bytes[..2], b"PK");
        for name in [
            "[Content_Types].xml",
            "_rels/.rels",
            "docProps/app.xml",
            "docProps/core.xml",
            "visio/document.xml",
            "visio/_rels/document.xml.rels",
            "visio/masters/masters.xml",
            "visio/masters/_rels/masters.xml.rels",
            "visio/masters/master1.xml",
            "visio/masters/master2.xml",
            "visio/pages/pages.xml",
            "visio/pages/_rels/pages.xml.rels",
            "visio/pages/page1.xml",
        ] {
            let _ = part(&bytes, name);
        }
    }

    /// The package agrees with itself, for the smallest drawing, for the
    /// fullest, for the payload an older copy of the app sends, and for the
    /// one the app sends now.
    #[test]
    fn the_package_is_complete_and_consistent() {
        assert_consistent(&to_vsdx(&lab()).expect("vsdx"));
        assert_consistent(&to_vsdx(&full()).expect("vsdx"));
        assert_consistent(&to_vsdx(&pictured()).expect("vsdx"));
        let old: VisioDrawing = serde_json::from_str(
            r#"{"title":"Lab","pages":[{"name":"Core","width":1584,"height":1224,
                "shapes":[{"id":"a","name":"CORE-SW1","x":0,"y":0,"width":76,"height":76},{"id":"b","name":"EDGE-RTR1","x":300,"y":0,"width":76,"height":76}],
                "links":[{"from":"a","to":"b","label":"Gi0/1 <> Gi0/0","points":[[40,150],[340,150]]}]}]}"#,
        )
        .expect("the payload without the newer fields still reads");
        assert_consistent(&to_vsdx(&old).expect("vsdx"));
        // And what the app sends now, every field set.
        let now: VisioDrawing = serde_json::from_str(
            &std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("fixtures/ipc/visio_drawing.json"),
            )
            .unwrap(),
        )
        .expect("the app's payload reads");
        assert_consistent(&to_vsdx(&now).expect("vsdx"));
        // A page with nothing on it writes no empty collections.
        let mut empty = lab();
        empty.pages[0].shapes.clear();
        empty.pages[0].links.clear();
        let bytes = to_vsdx(&empty).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        assert!(
            !page.contains("<Shapes>") && !page.contains("<Connects>"),
            "{page}"
        );
    }

    /// The same kinds of part, with the same content types and relationship
    /// types, as a file Visio saved itself. Those it has and this does not
    /// are the optional ones: the window state, the theme, custom properties
    /// and the thumbnail.
    #[test]
    fn its_parts_are_the_kinds_visio_writes() {
        let (types, rels) = kinds(&to_vsdx(&full()).expect("vsdx"));
        let (visio_types, visio_rels) = kinds(&visios_own());
        for t in &types {
            assert!(
                visio_types.contains(t),
                "content type {t} is not one Visio wrote"
            );
        }
        for r in &rels {
            assert!(
                visio_rels.contains(r),
                "relationship {r} is not one Visio wrote"
            );
        }
        let optional = |s: &str| {
            [
                "windows",
                "theme",
                "custom-properties",
                "thumbnail",
                "image/",
            ]
            .iter()
            .any(|o| s.contains(o))
        };
        for t in visio_types.iter().filter(|t| !optional(t)) {
            assert!(types.contains(t), "Visio's {t} is missing");
        }
        for r in visio_rels.iter().filter(|r| !optional(r)) {
            assert!(rels.contains(r), "Visio's {r} is missing");
        }
    }

    /// The connector master's transform is Visio's own dynamic connector's,
    /// formula for formula, and each connector on a page uses the same
    /// formulas, glues its ends with `PAR(PNT(…))` to a connection point and
    /// is woken by `_XFTRIGGER` when either device moves.
    #[test]
    fn the_connector_is_built_like_visios_dynamic_connector() {
        let visio = parts(&visios_own());
        let theirs = String::from_utf8(visio["visio/masters/master1.xml"].clone()).unwrap();
        let theirs = roxmltree::Document::parse(&theirs).unwrap();
        let their_shape = theirs
            .descendants()
            .find(|n| n.has_tag_name("Shape"))
            .unwrap();
        assert_eq!(
            cell_of(their_shape, "ObjType").and_then(|c| c.attribute("V")),
            Some("2"),
            "the fixture is a connector"
        );

        let bytes = to_vsdx(&full()).expect("vsdx");
        let masters = part(&bytes, "visio/masters/masters.xml");
        let masters = roxmltree::Document::parse(&masters).unwrap();
        let connector = masters
            .descendants()
            .find(|n| n.attribute("NameU") == Some("Dynamic connector"))
            .expect("a Dynamic connector master");
        let id = connector.attribute("ID").unwrap();
        let ours = part(&bytes, &format!("visio/masters/master{id}.xml"));
        let ours = roxmltree::Document::parse(&ours).unwrap();
        let our_shape = ours
            .descendants()
            .find(|n| n.has_tag_name("Shape"))
            .unwrap();
        for name in [
            "PinX",
            "PinY",
            "Width",
            "Height",
            "LocPinX",
            "LocPinY",
            "Angle",
            "FlipX",
            "FlipY",
            "TxtWidth",
            "TxtHeight",
        ] {
            assert_eq!(
                cell_of(our_shape, name).and_then(|c| c.attribute("F")),
                cell_of(their_shape, name).and_then(|c| c.attribute("F")),
                "{name}'s formula"
            );
        }
        for name in [
            "ObjType",
            "GlueType",
            "DynFeedback",
            "LockHeight",
            "LockCalcWH",
            "NoAlignBox",
            "NoLiveDynamics",
            "ShapeSplittable",
        ] {
            assert_eq!(
                cell_of(our_shape, name).and_then(|c| c.attribute("V")),
                cell_of(their_shape, name).and_then(|c| c.attribute("V")),
                "{name}"
            );
        }

        let page = part(&bytes, "visio/pages/page1.xml");
        let page = roxmltree::Document::parse(&page).unwrap();
        let connectors: Vec<_> = page
            .descendants()
            .filter(|n| n.has_tag_name("Shape") && n.attribute("Master") == Some(id))
            .collect();
        assert_eq!(connectors.len(), 2);
        for c in connectors {
            for name in ["PinX", "PinY", "Width", "Height", "LocPinX", "LocPinY"] {
                assert_eq!(
                    cell_of(c, name).and_then(|n| n.attribute("F")),
                    cell_of(their_shape, name).and_then(|n| n.attribute("F")),
                    "{name} on the page"
                );
            }
            for (end, trigger) in [("Begin", "BegTrigger"), ("End", "EndTrigger")] {
                let x = cell_of(c, &format!("{end}X"))
                    .and_then(|n| n.attribute("F"))
                    .unwrap();
                let y = cell_of(c, &format!("{end}Y"))
                    .and_then(|n| n.attribute("F"))
                    .unwrap();
                assert!(
                    x.starts_with("PAR(PNT(") && x.contains("!Connections.X") && x == y,
                    "{x} / {y}"
                );
                let t = cell_of(c, trigger).and_then(|n| n.attribute("F")).unwrap();
                let sheet = &sheet_refs(x)[0].0;
                assert_eq!(t, format!("_XFTRIGGER(Sheet.{sheet}!EventXFMod)"));
            }
            // Rerouted only when it must be: the route written is kept until
            // a device it is glued to moves.
            assert_eq!(
                cell_of(c, "ConFixedCode").and_then(|n| n.attribute("V")),
                Some("1")
            );
        }
    }

    /// The other way round: what the importer reads out of the file is what
    /// went in. The type from the master, Shape Data, the line's colour, the
    /// ports from `A <> B`, the bends, and glue at both ends.
    #[test]
    fn everything_the_importer_reads_survives_the_round_trip() {
        let read = corelens_formats::visio_import::import_vsdx(&to_vsdx(&full()).expect("vsdx"))
            .expect("reads back");
        assert_eq!(read.pages.len(), 2);
        let core = &read.pages[0];
        assert_eq!(core.name, "Core");
        assert_eq!(
            core.devices.len(),
            3,
            "the zone and the note are not devices: {:?}",
            core.devices
        );
        assert_eq!(
            read.warnings,
            vec!["Core: 2 areas, captions and other shapes that are not devices were left out."],
            "and what was left out is said"
        );
        let device = |label: &str| {
            core.devices
                .iter()
                .find(|d| d.label == label)
                .unwrap_or_else(|| panic!("{label} in {:?}", core.devices))
        };
        let fw = device("EDGE-FW1");
        assert_eq!(fw.device_type, "firewall");
        assert_eq!(
            fw.addresses,
            vec!["192.0.2.1".to_string()],
            "the caption's address"
        );
        assert_eq!(
            fw.properties.get("Serial").map(String::as_str),
            Some("FAKE-SERIAL-0001")
        );
        assert_eq!(
            fw.properties.get("Site").map(String::as_str),
            Some("Lab\nrow 2"),
            "a line break in Shape Data"
        );
        assert_eq!(device("CORE-SW1").device_type, "core-switch");
        assert_eq!(device("AP-1").device_type, "access-point");
        assert!(
            read.pages[1]
                .devices
                .iter()
                .all(|d| d.device_type == "generic"),
            "no type is a generic device"
        );

        let uplink = core
            .links
            .iter()
            .find(|l| l.source_port == "Gi0/1")
            .expect("the uplink");
        assert!(uplink.glued);
        assert_eq!(
            (uplink.source.as_str(), uplink.target.as_str()),
            (fw.id.as_str(), device("CORE-SW1").id.as_str())
        );
        assert_eq!(
            (uplink.target_port.as_str(), uplink.label.as_str()),
            ("Te1/0/1", "Uplink")
        );
        assert_eq!(uplink.color, "#0070c0");
        // 528px = 5.5in; 120px down a 12.75in page is 11.5in up.
        assert_eq!(uplink.waypoints.len(), 3, "{:?}", uplink.waypoints);
        for (got, want) in uplink.waypoints.iter().zip([
            [5.5, 11.5],
            [5.5, 12.75 - 400.0 / 96.0],
            [832.0 / 96.0, 12.75 - 400.0 / 96.0],
        ]) {
            assert!(
                (got[0] - want[0]).abs() < 1e-3 && (got[1] - want[1]).abs() < 1e-3,
                "{:?} against {want:?}",
                uplink.waypoints
            );
        }
        let wifi = core
            .links
            .iter()
            .find(|l| l.source_port == "Gi1/0/2")
            .expect("the second link");
        assert_eq!((wifi.target_port.as_str(), wifi.glued), ("Gi0", true));
    }

    /// The point a link is drawn to becomes a connection point on the
    /// device, and the connector's end sits on it and is glued to it.
    #[test]
    fn a_link_is_glued_to_the_point_it_is_drawn_to() {
        let bytes = to_vsdx(&full()).expect("vsdx");
        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let shape_by_id = |id: &str| {
            doc.descendants()
                .find(|n| n.has_tag_name("Shape") && n.attribute("ID") == Some(id))
                .unwrap()
        };
        let v = |n: roxmltree::Node, name: &str| {
            cell_of(n, name)
                .and_then(|c| c.attribute("V"))
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        let uplink = doc
            .descendants()
            .find(|n| {
                n.has_tag_name("Shape")
                    && n.descendants().any(|t| {
                        t.has_tag_name("Text") && t.text().is_some_and(|t| t.contains("Uplink"))
                    })
            })
            .unwrap();
        let uplink_id = uplink.attribute("ID").unwrap();
        for (from_cell, want) in [
            ("BeginX", (3.0, 12.75 - 1.25)),
            ("EndX", (832.0 / 96.0, 12.75 - 5.0)),
        ] {
            let connect = doc
                .descendants()
                .find(|n| {
                    n.has_tag_name("Connect")
                        && n.attribute("FromSheet") == Some(uplink_id)
                        && n.attribute("FromCell") == Some(from_cell)
                })
                .unwrap();
            let device = shape_by_id(connect.attribute("ToSheet").unwrap());
            let row: usize = connect
                .attribute("ToCell")
                .unwrap()
                .trim_start_matches("Connections.X")
                .parse::<usize>()
                .unwrap()
                - 1;
            assert!(
                row >= STANDARD_POINTS.len(),
                "a point of its own, not one of the standard eight"
            );
            let ix = row.to_string();
            let point = device
                .descendants()
                .find(|n| {
                    n.has_tag_name("Row")
                        && n.parent()
                            .is_some_and(|p| p.attribute("N") == Some("Connection"))
                        && n.attribute("IX") == Some(ix.as_str())
                })
                .unwrap();
            let (left, bottom) = (
                v(device, "PinX") - v(device, "LocPinX"),
                v(device, "PinY") - v(device, "LocPinY"),
            );
            let at = (left + v(point, "X"), bottom + v(point, "Y"));
            assert!(
                (at.0 - want.0).abs() < 1e-3 && (at.1 - want.1).abs() < 1e-3,
                "{from_cell}: the point is at {at:?}, not {want:?}"
            );
            let end = from_cell.trim_end_matches('X');
            let (ex, ey) = (v(uplink, &format!("{end}X")), v(uplink, &format!("{end}Y")));
            assert!(
                (ex - want.0).abs() < 1e-3 && (ey - want.1).abs() < 1e-3,
                "{end} is at ({ex}, {ey})"
            );
        }
        // Its formula follows the box: a quarter of the way down the right side.
        assert!(
            page.contains(r#"F="Width*1"/><Cell N="Y" V="0.7500" F="Height*0.75"/>"#),
            "{page}"
        );
    }

    /// An end with no point of its own is glued to the side facing the way
    /// the link goes: here, straight across from left to right.
    #[test]
    fn an_end_without_a_point_is_glued_to_the_facing_side() {
        let mut d = lab();
        d.pages[0].shapes[1].y = 96.0;
        let page = part(&to_vsdx(&d).expect("vsdx"), "visio/pages/page1.xml");
        // Row 2 is the right side's midpoint, row 4 the left's.
        assert!(
            page.contains(
                r#"FromCell="BeginX" FromPart="9" ToSheet="1" ToCell="Connections.X2" ToPart="101""#
            ),
            "{page}"
        );
        assert!(
            page.contains(
                r#"FromCell="EndX" FromPart="12" ToSheet="2" ToCell="Connections.X4" ToPart="103""#
            ),
            "{page}"
        );
        // And a link from a device to itself leaves and returns by two sides.
        let mut lp = lab();
        lp.pages[0].links = vec![link("a", "a", "")];
        let bytes = to_vsdx(&lp).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let cells: Vec<&str> = doc
            .descendants()
            .filter(|n| n.has_tag_name("Connect"))
            .filter_map(|n| n.attribute("ToCell"))
            .collect();
        assert_eq!(cells.len(), 2);
        assert_ne!(cells[0], cells[1], "{page}");
    }

    /// Every field the payload gained is read from JSON and lands in its cell.
    #[test]
    fn every_new_field_is_read_and_written() {
        let json = serde_json::json!({
            "title": "Lab",
            "pages": [{
                "name": "Core", "width": 1584, "height": 1224,
                "shapes": [
                    { "id": "a", "name": "R1", "x": 96, "y": 96, "width": 96, "height": 96, "deviceType": "router", "caption": ["198.51.100.1", "Lab edge"], "fill": "#ffeedd", "line": "#112233", "data": [{ "label": "Model", "value": "FAKE-MODEL" }] },
                    { "id": "b", "name": "S1", "x": 480, "y": 96, "width": 96, "height": 96, "deviceType": "access-switch" }
                ],
                "links": [{
                    "from": "a", "to": "b", "label": "Trunk", "points": [],
                    "sourcePort": "Gi0/0", "targetPort": "Gi1/0/1", "sourcePoint": [192, 144], "targetPoint": [480, 144],
                    "route": "straight", "color": "#00ff00", "weight": 2, "pattern": "dash-dot", "arrows": "reverse", "double": true,
                    "data": [{ "label": "Notes", "value": "Fake note" }]
                }],
                "zones": [{ "name": "Server room", "x": 48, "y": 48, "width": 600, "height": 200, "fill": "#abcdef", "line": "#123456" }],
                "notes": [{ "text": "Lab only", "x": 900, "y": 48, "width": 200, "height": 40 }]
            }]
        });
        let d: VisioDrawing = serde_json::from_value(json.clone()).expect("the new fields read");
        let bytes = to_vsdx(&d).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        for expected in [
            r#"NameU="Router.2""#,
            r#"NameU="Access switch.3""#,
            "<Text>R1\n198.51.100.1\nLab edge</Text>",
            r##"<Cell N="FillForegnd" V="#ffeedd"/>"##,
            r##"<Cell N="LineColor" V="#112233"/>"##,
            r#"<Cell N="Label" V="Model"/>"#,
            r#"V="FAKE-MODEL" U="STR""#,
            "<Text>Gi0/0 &lt;&gt; Gi1/0/1\nTrunk</Text>",
            r#"<Cell N="ShapeRouteStyle" V="2"/>"#,
            r##"<Cell N="LineColor" V="#00ff00"/>"##,
            r#"<Cell N="LineWeight" V="0.020833" U="PT"/>"#,
            r#"<Cell N="LinePattern" V="4"/>"#,
            r#"<Cell N="BeginArrow" V="13"/>"#,
            r#"<Cell N="CompoundType" V="1"/>"#,
            r#"V="Fake note" U="STR""#,
            "<Text>Server room</Text>",
            r##"<Cell N="FillForegnd" V="#abcdef"/>"##,
            r##"<Cell N="LineColor" V="#123456"/>"##,
            "<Text>Lab only</Text>",
        ] {
            assert!(
                page.contains(expected),
                "{expected} is not on the page:\n{page}"
            );
        }
        assert!(
            !page.contains(r#"N="EndArrow""#),
            "reverse is an arrow at the start only"
        );
        let masters = part(&bytes, "visio/masters/masters.xml");
        assert!(
            masters.contains(r#"NameU="Router""#)
                && masters.contains(r#"NameU="Access switch""#)
                && masters.contains(r#"NameU="Dynamic connector""#),
            "{masters}"
        );

        // Each new object refuses a field it does not have, like the old ones.
        for (path, field) in [
            (&["pages", "0", "zones", "0"][..], "colour"),
            (&["pages", "0", "notes", "0"][..], "font"),
            (&["pages", "0", "shapes", "0", "data", "0"][..], "kind"),
        ] {
            let mut bad = json.clone();
            let mut at = &mut bad;
            for k in path {
                at = match k.parse::<usize>() {
                    Ok(i) => &mut at[i],
                    Err(_) => &mut at[*k],
                };
            }
            at[field] = serde_json::json!(1);
            assert!(
                serde_json::from_value::<VisioDrawing>(bad).is_err(),
                "{field} at {path:?} was accepted"
            );
        }
    }

    /// Every kind the application draws comes back from its own file as that
    /// kind, a load balancer and an IP phone as much as a router, and with
    /// no model it was never given.
    #[test]
    fn each_types_master_reads_back_as_that_type() {
        use corelens_formats::visio_import::{device_type_for, OWN_KINDS};
        for (t, _) in OWN_KINDS {
            assert_eq!(
                device_type_for(&master_name(t)),
                *t,
                "{t} is drawn from {}",
                master_name(t)
            );
        }
        let d = VisioDrawing {
            pages: vec![VisioPage {
                shapes: OWN_KINDS
                    .iter()
                    .enumerate()
                    .map(|(i, (t, _))| VisioShape {
                        device_type: (*t).into(),
                        ..shape(t, &format!("ONE-{i}"), 200.0 * i as f64, 100.0)
                    })
                    .collect(),
                ..lab().pages[0].clone()
            }],
            ..lab()
        };
        let read = corelens_formats::visio_import::import_vsdx(&to_vsdx(&d).expect("vsdx"))
            .expect("reads back");
        assert_eq!(read.pages[0].devices.len(), OWN_KINDS.len());
        for (i, (t, _)) in OWN_KINDS.iter().enumerate() {
            let back = read.pages[0]
                .devices
                .iter()
                .find(|x| x.label == format!("ONE-{i}"))
                .unwrap_or_else(|| panic!("{t} came back"));
            assert_eq!((back.device_type.as_str(), back.model.as_str()), (*t, ""));
        }
        assert_eq!(master_name("some new-type"), "Some new type");
        assert_eq!(
            master_name("\"/>"),
            "Device",
            "nothing but words reaches a name"
        );
    }

    /// Shape Data rows get names a formula can use, each different from the
    /// rest, while the labels are shown as given.
    #[test]
    fn shape_data_rows_have_usable_unique_names() {
        let datum = |label: &str| VisioDatum {
            label: label.into(),
            value: "x".into(),
        };
        let rows = property_section(&[
            datum("Serial no."),
            datum("serial no."),
            datum("Serial_no__2"),
            datum("2nd"),
            datum(&"Long".repeat(20)),
            datum("  "),
        ]);
        let doc = roxmltree::Document::parse(&rows).unwrap();
        let names: Vec<&str> = doc
            .descendants()
            .filter(|n| n.has_tag_name("Row"))
            .filter_map(|n| n.attribute("N"))
            .collect();
        assert_eq!(names.len(), 5, "a row with no label is left out: {names:?}");
        let unique: BTreeSet<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        assert!(
            names.iter().all(|n| n.len() <= 31
                && n.starts_with(|c: char| c.is_ascii_alphabetic())
                && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
            "{names:?}"
        );
        assert!(
            rows.contains(r#"<Cell N="Label" V="Serial no."/>"#),
            "{rows}"
        );
    }

    #[test]
    fn only_a_colour_reaches_a_colour_cell() {
        assert_eq!(colour("#0070C0").as_deref(), Some("#0070c0"));
        assert_eq!(colour("#abc").as_deref(), Some("#aabbcc"));
        for bad in ["", "red", "#12345", "#gg0000", "\"/><x", "rgb(0,0,0)"] {
            assert_eq!(colour(bad), None, "{bad}");
        }
    }

    #[test]
    fn every_device_becomes_a_named_shape() {
        let page = part(&to_vsdx(&lab()).expect("vsdx"), "visio/pages/page1.xml");
        assert!(page.contains("<Text>9300-LAB</Text>"), "{page}");
        assert!(page.contains("<Text>Cisco-Rack1-3850</Text>"));
        assert_eq!(
            page.matches("Type=\"Shape\"").count(),
            3,
            "two devices and one link"
        );
    }

    #[test]
    fn the_link_is_glued_to_both_devices() {
        let page = part(&to_vsdx(&lab()).expect("vsdx"), "visio/pages/page1.xml");
        assert!(
            page.contains(r#"FromCell="BeginX""#),
            "no glue at the start"
        );
        assert!(page.contains(r#"FromCell="EndX""#), "no glue at the end");
        assert!(
            page.contains("<Text>Po1</Text>"),
            "the port label is missing"
        );
    }

    #[test]
    fn pixels_become_inches_with_the_origin_flipped() {
        let page = part(&to_vsdx(&lab()).expect("vsdx"), "visio/pages/page1.xml");
        // Device A: x 96px + half of 192px = 192px = 2in across.
        assert!(page.contains(r#"<Cell N="PinX" V="2.0000"/>"#), "{page}");
        // Page is 1224px = 12.75in tall; A's centre is 144px = 1.5in from the
        // top, so 11.25in from the bottom — Visio measures upward.
        assert!(page.contains(r#"<Cell N="PinY" V="11.2500"/>"#), "{page}");
    }

    /// A type's glyph is its master's drawing: the master holds it as
    /// geometry after its box, in fractions of the master's size so it
    /// grows with it, and a type no glyph was sent for keeps the plain box.
    #[test]
    fn each_types_glyph_is_drawn_in_its_master() {
        let bytes = to_vsdx(&full()).expect("vsdx");
        let read = corelens_formats::visio_import::import_vsdx(&bytes).expect("reads back");
        assert_eq!(
            read.pages[0].devices.len(),
            3,
            "{:?}",
            read.pages[0].devices
        );
        let masters = part(&bytes, "visio/masters/masters.xml");
        let masters = roxmltree::Document::parse(&masters).unwrap();
        let master_of = |name: &str| {
            let id = masters
                .descendants()
                .find(|n| n.attribute("NameU") == Some(name))
                .unwrap_or_else(|| panic!("a {name} master"))
                .attribute("ID")
                .unwrap();
            part(&bytes, &format!("visio/masters/master{id}.xml"))
        };
        for name in ["Firewall", "Core switch"] {
            let body = master_of(name);
            let doc = roxmltree::Document::parse(&body).unwrap();
            let shape = doc.descendants().find(|n| n.has_tag_name("Shape")).unwrap();
            let geometry = sections(shape);
            assert!(geometry.len() > 1, "{name}: the box and the glyph");
            assert_eq!(geometry[0].attribute("IX"), Some("0"));
            for (i, section) in geometry.iter().enumerate().skip(1) {
                assert_eq!(section.attribute("IX"), Some(i.to_string().as_str()));
                let points = row_points(*section);
                assert!(
                    points.len() >= 2,
                    "{name}: a run has a start and somewhere to go"
                );
                let kinds: Vec<&str> = section
                    .children()
                    .filter(|r| r.has_tag_name("Row"))
                    .filter_map(|r| r.attribute("T"))
                    .collect();
                assert_eq!(kinds[0], "RelMoveTo");
                assert!(kinds[1..].iter().all(|k| *k == "RelLineTo"), "{kinds:?}");
                assert!(
                    points
                        .iter()
                        .all(|(x, y)| (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y)),
                    "{name}: inside the box: {points:?}"
                );
                // Stroked, as the glyph is, and only a closed outline can be filled.
                assert_eq!(
                    cell_of(*section, "NoLine").and_then(|c| c.attribute("V")),
                    Some("0")
                );
                assert_eq!(
                    cell_of(*section, "NoFill").and_then(|c| c.attribute("V")),
                    Some("1")
                );
            }
            // 1.6 on a 24-unit grid across the master's 0.75 in.
            let weight: f64 = cell_of(shape, "LineWeight")
                .and_then(|c| c.attribute("V"))
                .unwrap()
                .parse()
                .unwrap();
            assert!((weight - 1.6 / 24.0 * 0.75).abs() < 1e-4, "{weight}");
        }
        // The firewall's outline: its frame from 3 to 21 across and 4 to 20
        // down the grid, Visio's y running up.
        let body = master_of("Firewall");
        let doc = roxmltree::Document::parse(&body).unwrap();
        let shape = doc.descendants().find(|n| n.has_tag_name("Shape")).unwrap();
        let all: Vec<(f64, f64)> = sections(shape)
            .iter()
            .skip(1)
            .flat_map(|s| row_points(*s))
            .collect();
        let (min_x, max_x) = all.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
            (lo.min(p.0), hi.max(p.0))
        });
        let (min_y, max_y) = all.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
            (lo.min(p.1), hi.max(p.1))
        });
        for (got, want) in [
            (min_x, 3.0 / 24.0),
            (max_x, 21.0 / 24.0),
            (min_y, 1.0 - 20.0 / 24.0),
            (max_y, 1.0 - 4.0 / 24.0),
        ] {
            assert!((got - want).abs() < 1e-3, "{got} against {want}");
        }
        assert_eq!(
            sections(
                roxmltree::Document::parse(&master_of("Access point"))
                    .unwrap()
                    .descendants()
                    .find(|n| n.has_tag_name("Shape"))
                    .unwrap()
            )
            .len(),
            1,
            "no glyph was sent for it"
        );
    }

    /// A curve in a glyph is written as lines that keep to it: every point of
    /// a circle's run on the circle, and the lines between close enough that
    /// the circle does not show as a polygon.
    #[test]
    fn a_glyphs_curves_become_lines_that_keep_to_them() {
        let d = glyph_drawing(SWITCH_GLYPH).expect("the glyph reads");
        let circle = d.runs.iter().max_by_key(|r| r.points.len()).unwrap();
        assert!(circle.points.len() >= 24, "{} points", circle.points.len());
        let (first, last) = (circle.points[0], *circle.points.last().unwrap());
        assert!(
            (first.0 - last.0).abs() < 1e-6 && (first.1 - last.1).abs() < 1e-6,
            "a circle is closed"
        );
        let r = 9.0 / 24.0;
        // The SVG reader itself draws an arc as cubics within a tenth of a
        // grid unit; the lines are held to the tolerance on top of that.
        let arc = 0.1 / 24.0;
        for (x, y) in &circle.points {
            assert!(
                ((x - 0.5).hypot(y - 0.5) - r).abs() < arc,
                "({x}, {y}) is off the circle"
            );
        }
        for w in circle.points.windows(2) {
            let mid = ((w[0].0 + w[1].0) / 2.0, (w[0].1 + w[1].1) / 2.0);
            assert!(r - (mid.0 - 0.5).hypot(mid.1 - 0.5) <= GLYPH_TOLERANCE + arc);
        }
        // And each cubic is cut until its lines keep to it.
        let mut cut = vec![(0.0, 0.0)];
        flatten_cubic(
            (0.0, 0.0),
            (0.0, 1.0),
            (1.0, 1.0),
            (1.0, 0.0),
            0.001,
            &mut cut,
            0,
        );
        let bezier = |t: f64| {
            let u = 1.0 - t;
            (
                3.0 * u * t * t + t * t * t,
                3.0 * u * u * t + 3.0 * u * t * t,
            )
        };
        for i in 0..=200 {
            let p = bezier(f64::from(i) / 200.0);
            let near = cut.windows(2).map(|w| {
                let (a, b) = (w[0], w[1]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let t =
                    (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t)
            });
            assert!(
                near.fold(f64::MAX, f64::min) <= 0.001 + 1e-9,
                "the curve at {i}/200 strays from its lines"
            );
        }
        // `M7 10h10l-2-2`: one open run of three points, in the grid's
        // fractions with y running up.
        let arrow = d
            .runs
            .iter()
            .find(|r| r.points.len() == 3 && (r.points[0].0 - 7.0 / 24.0).abs() < 1e-6)
            .expect("the arrow's run");
        for (got, want) in arrow.points.iter().zip([
            (7.0 / 24.0, 1.0 - 10.0 / 24.0),
            (17.0 / 24.0, 1.0 - 10.0 / 24.0),
            (15.0 / 24.0, 1.0 - 8.0 / 24.0),
        ]) {
            assert!(
                (got.0 - want.0).abs() < 1e-5 && (got.1 - want.1).abs() < 1e-5,
                "{:?}",
                arrow.points
            );
        }
        assert!(
            glyph_drawing("not svg").is_none()
                && glyph_drawing(r#"<svg viewBox="0 0 24 24"></svg>"#).is_none()
        );
    }

    /// A device draws its glyph where the canvas draws it: in its place on
    /// the shape, as fractions of the shape. A glyph standing on the page has
    /// no box and its name under it; a card keeps its box. A device whose
    /// type has a glyph but which has no place for one deletes the master's.
    #[test]
    fn a_device_draws_its_glyph_in_its_place() {
        let mut d = full();
        d.pages[0].shapes.push(VisioShape {
            device_type: "firewall".into(),
            ..shape("bare", "EDGE-FW2", 600.0, 96.0)
        });
        let bytes = to_vsdx(&d).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let by_name = |prefix: &str, n: usize| {
            doc.descendants()
                .filter(|s| {
                    s.has_tag_name("Shape")
                        && s.attribute("NameU").is_some_and(|v| v.starts_with(prefix))
                })
                .nth(n)
                .unwrap_or_else(|| panic!("{prefix} {n}"))
        };
        let runs = glyph_drawing(FIREWALL_GLYPH).unwrap().runs.len();

        let fw = by_name("Firewall.", 0);
        let geometry = sections(fw);
        assert_eq!(geometry.len(), 1 + runs);
        assert_eq!(
            cell_of(geometry[0], "NoLine").and_then(|c| c.attribute("V")),
            Some("1"),
            "a glyph has no box"
        );
        // The glyph's place: 73 to 119 across a 192 px shape, 4 to 50 down a
        // 96 px one.
        for (x, y) in geometry.iter().skip(1).flat_map(|s| row_points(*s)) {
            assert!(
                (73.0 / 192.0 - 1e-3..=119.0 / 192.0 + 1e-3).contains(&x),
                "x {x}"
            );
            assert!(
                (1.0 - 50.0 / 96.0 - 1e-3..=1.0 - 4.0 / 96.0 + 1e-3).contains(&y),
                "y {y}"
            );
        }
        // The name under it.
        let v = |n: roxmltree::Node, c: &str| {
            cell_of(n, c)
                .and_then(|c| c.attribute("V"))
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        assert!(
            v(fw, "TxtPinY") + v(fw, "TxtHeight") / 2.0 <= v(fw, "Height") - inches(50.0) + 1e-4
        );
        assert_eq!(
            cell_of(fw, "VerticalAlign").and_then(|c| c.attribute("V")),
            Some("0")
        );
        assert!((v(fw, "LineWeight") - 1.6 / 24.0 * inches(46.0)).abs() < 1e-4);

        let sw = by_name("Core switch.", 0);
        assert_eq!(
            cell_of(sections(sw)[0], "NoLine").and_then(|c| c.attribute("V")),
            Some("0"),
            "a card keeps its box"
        );
        assert!(
            v(sw, "TxtPinX") - v(sw, "TxtWidth") / 2.0 >= inches(40.0) - 1e-4,
            "the name beside the glyph"
        );

        let bare = by_name("Firewall.", 1);
        let deleted = sections(bare);
        assert_eq!(deleted.len(), 1 + runs);
        assert!(
            deleted
                .iter()
                .skip(1)
                .all(|s| s.attribute("Del") == Some("1") && s.children().all(|c| !c.is_element())),
            "the master's glyph is deleted"
        );
        assert_eq!(
            cell_of(deleted[0], "NoLine").and_then(|c| c.attribute("V")),
            Some("0"),
            "absent is a box, as before"
        );
    }

    /// Imported artwork is painted to a PNG once, put in `visio/media`, and
    /// stood on its device as a picture related from the page. The device
    /// draws no glyph under it, and the importer still reads the devices it
    /// read before: the picture is not one.
    #[test]
    fn a_picture_is_painted_into_the_package() {
        let mut d = pictured();
        // The same picture on a second device is the same part.
        d.pages[1].shapes[0].icon = Some([73.0, 4.0, 46.0, 46.0]);
        d.pages[1].shapes[0].image = "art-1".into();
        let bytes = to_vsdx(&d).expect("vsdx");
        assert_consistent(&bytes);
        let all = parts(&bytes);
        let media: Vec<&String> = all
            .keys()
            .filter(|k| k.starts_with("visio/media/"))
            .collect();
        assert_eq!(media, vec!["visio/media/image1.png"]);
        let png = &all["visio/media/image1.png"];
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let picture = resvg::tiny_skia::Pixmap::decode_png(png).expect("a PNG");
        assert_eq!(
            (picture.width(), picture.height()),
            (PICTURE_PX, PICTURE_PX)
        );
        // Fitted and centred: a 2:1 picture leaves a quarter clear above
        // and below, and is red in the middle.
        let at = |x: u32, y: u32| picture.pixel(x, y).unwrap();
        assert_eq!(at(128, 10).alpha(), 0);
        assert_eq!(
            (at(128, 72).red(), at(128, 72).green(), at(128, 72).alpha()),
            (192, 0, 255)
        );
        assert!(part(&bytes, "[Content_Types].xml")
            .contains(r#"<Default Extension="png" ContentType="image/png"/>"#));
        for page in [1, 2] {
            let rels = part(&bytes, &format!("visio/pages/_rels/page{page}.xml.rels"));
            assert!(
                rels.contains(&format!(
                    r#"Type="{IMAGE_REL}" Target="../media/image1.png""#
                )),
                "{rels}"
            );
        }

        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let fw = doc
            .descendants()
            .find(|s| {
                s.has_tag_name("Shape")
                    && s.attribute("NameU")
                        .is_some_and(|v| v.starts_with("Firewall."))
            })
            .unwrap();
        assert!(
            sections(fw)
                .iter()
                .skip(1)
                .all(|s| s.attribute("Del") == Some("1")),
            "no glyph under the picture"
        );
        let fw_id = fw.attribute("ID").unwrap();
        let pic = doc
            .descendants()
            .find(|s| s.has_tag_name("Shape") && s.attribute("Type") == Some("Foreign"))
            .expect("the picture");
        let foreign = pic
            .children()
            .find(|c| c.has_tag_name("ForeignData"))
            .unwrap();
        assert_eq!(
            (
                foreign.attribute("ForeignType"),
                foreign.attribute("CompressionType")
            ),
            (Some("Bitmap"), Some("PNG"))
        );
        // It follows the device.
        for cell in ["PinX", "PinY", "Width", "Height"] {
            let f = cell_of(pic, cell).and_then(|c| c.attribute("F")).unwrap();
            assert!(
                sheet_refs(f).iter().all(|(sheet, _)| sheet == fw_id) && !sheet_refs(f).is_empty(),
                "{cell}: {f}"
            );
        }
        let v = |n: roxmltree::Node, c: &str| {
            cell_of(n, c)
                .and_then(|c| c.attribute("V"))
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        assert!((v(pic, "Width") - inches(46.0)).abs() < 1e-4);
        assert!(
            (v(pic, "PinX") - (v(fw, "PinX") - v(fw, "Width") / 2.0 + inches(96.0))).abs() < 1e-4,
            "centred on the device's glyph place"
        );

        let read = corelens_formats::visio_import::import_vsdx(&bytes).expect("reads back");
        assert_eq!(
            read.pages[0].devices.len(),
            3,
            "{:?}",
            read.pages[0].devices
        );
        assert_eq!(
            read.pages[1].devices.len(),
            2,
            "{:?}",
            read.pages[1].devices
        );
    }

    /// A bitmap is painted too, scaled into the square.
    #[test]
    fn a_bitmap_picture_is_painted() {
        use base64::Engine as _;
        let mut tile = resvg::tiny_skia::Pixmap::new(4, 4).unwrap();
        tile.fill(resvg::tiny_skia::Color::from_rgba8(0, 112, 192, 255));
        let url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(tile.encode_png().unwrap())
        );
        let png = picture_png(&url).expect("painted");
        let painted = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
        let mid = painted.pixel(PICTURE_PX / 2, PICTURE_PX / 2).unwrap();
        assert_eq!(
            (mid.red(), mid.green(), mid.blue(), mid.alpha()),
            (0, 112, 192, 255)
        );
        // SVG written into the URL as text, not base64.
        let svg = "data:image/svg+xml;utf8,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'%3E%3Crect width='10' height='10' fill='%23000'/%3E%3C/svg%3E";
        assert!(picture_png(svg).is_some());
    }

    /// Without a picture to paint there is no media part at all: not for a
    /// drawing sent vendor-safe, which carries none, not for an id the
    /// drawing does not hold, and not for one that does not read as a
    /// picture or reaches for a file. The device falls back to its glyph.
    #[test]
    fn no_media_part_without_a_picture() {
        let no_media = |d: &VisioDrawing| {
            let bytes = to_vsdx(d).expect("vsdx");
            assert_consistent(&bytes);
            let all = parts(&bytes);
            let page_rels = |k: &str| {
                k.starts_with("visio/pages/_rels/page") && k != "visio/pages/_rels/pages.xml.rels"
            };
            assert!(
                all.keys()
                    .all(|k| !k.starts_with("visio/media/") && !page_rels(k)),
                "{:?}",
                all.keys().collect::<Vec<_>>()
            );
            assert!(!part(&bytes, "[Content_Types].xml").contains("image/png"));
            bytes
        };
        // As the app sends it with vendor-safe on: glyphs, and no images.
        no_media(&full());
        let mut missing = pictured();
        missing.images.clear();
        let bytes = no_media(&missing);
        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let fw = doc
            .descendants()
            .find(|s| {
                s.has_tag_name("Shape")
                    && s.attribute("NameU")
                        .is_some_and(|v| v.starts_with("Firewall."))
            })
            .unwrap();
        assert!(
            sections(fw)
                .iter()
                .skip(1)
                .all(|s| s.attribute("Del").is_none()),
            "its glyph instead"
        );
        for url in [
            "data:image/png;base64,bm90IGEgcGljdHVyZQ==".to_string(),
            "data:text/html,<b>no</b>".to_string(),
            "https://example.test/art.png".to_string(),
            format!("data:image/svg+xml,{}", "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' width='10' height='10'><image width='10' height='10' xlink:href='Cargo.toml'/></svg>"),
        ] {
            let mut bad = pictured();
            bad.images[0].data_url = url;
            no_media(&bad);
        }
    }

    /// A device whose picture does not paint, and whose type has no glyph to
    /// draw instead, keeps its box with its name in it rather than being
    /// written with nothing to see but the name.
    #[test]
    fn a_device_with_nothing_to_draw_keeps_its_box() {
        let mut d = pictured();
        d.images[0].data_url = "data:image/png;base64,bm90IGEgcGljdHVyZQ==".into();
        d.glyphs.retain(|g| g.device_type != "firewall");
        let bytes = to_vsdx(&d).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let fw = doc
            .descendants()
            .find(|s| {
                s.has_tag_name("Shape")
                    && s.attribute("NameU")
                        .is_some_and(|v| v.starts_with("Firewall."))
            })
            .unwrap();
        let geometry = sections(fw);
        assert_eq!(geometry.len(), 1);
        assert_eq!(
            cell_of(geometry[0], "NoLine").and_then(|c| c.attribute("V")),
            Some("0"),
            "its box is drawn"
        );
        assert_eq!(
            cell_of(geometry[0], "NoFill").and_then(|c| c.attribute("V")),
            Some("0"),
            "and filled"
        );
        assert!(
            cell_of(fw, "TxtPinY").is_none(),
            "its name in the box, not under a drawing that is not there"
        );
    }

    /// A picture cannot be pulled off its device: its place and size are
    /// guarded formulas of the device's cells, which a drag does not replace.
    /// Over a glyph it stands behind its device, whose box is filled but
    /// wholly transparent, so a click on the picture takes the device; on a
    /// card it stands in front, since the card's fill would hide it.
    #[test]
    fn a_picture_moves_only_with_its_device() {
        let mut d = pictured();
        d.pages[0].shapes[1].image = "art-1".into();
        let bytes = to_vsdx(&d).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let order: Vec<roxmltree::Node> = doc
            .descendants()
            .filter(|s| s.has_tag_name("Shape"))
            .collect();
        let at = |n: roxmltree::Node| order.iter().position(|s| *s == n).unwrap();
        let named = |prefix: &str| {
            *order
                .iter()
                .find(|s| s.attribute("NameU").is_some_and(|v| v.starts_with(prefix)))
                .unwrap()
        };
        let picture_of = |device: roxmltree::Node| {
            let id = device.attribute("ID").unwrap();
            *order
                .iter()
                .find(|s| {
                    s.attribute("Type") == Some("Foreign")
                        && cell_of(**s, "PinX")
                            .and_then(|c| c.attribute("F"))
                            .is_some_and(|f| sheet_refs(f).iter().any(|(sheet, _)| sheet == id))
                })
                .unwrap_or_else(|| panic!("a picture on {id}"))
        };
        let (fw, sw) = (named("Firewall."), named("Core switch."));
        let (fw_pic, sw_pic) = (picture_of(fw), picture_of(sw));
        for pic in [fw_pic, sw_pic] {
            for cell in ["PinX", "PinY", "Width", "Height"] {
                let f = cell_of(pic, cell).and_then(|c| c.attribute("F")).unwrap();
                assert!(f.starts_with("GUARD(") && f.ends_with(')'), "{cell}: {f}");
            }
        }
        assert!(at(fw_pic) < at(fw), "behind the glyph's device");
        assert!(at(sw_pic) > at(sw), "in front of the card");
        let box_of = sections(fw)[0];
        assert_eq!(
            cell_of(box_of, "NoFill").and_then(|c| c.attribute("V")),
            Some("0"),
            "filled, so a click there is the device's"
        );
        assert_eq!(
            cell_of(box_of, "NoLine").and_then(|c| c.attribute("V")),
            Some("1")
        );
        assert_eq!(
            cell_of(fw, "FillForegndTrans").and_then(|c| c.attribute("V")),
            Some("1"),
            "and the fill is not seen"
        );
        let read = corelens_formats::visio_import::import_vsdx(&bytes).expect("reads back");
        assert_eq!(
            read.pages[0].devices.len(),
            3,
            "{:?}",
            read.pages[0].devices
        );
    }

    /// Text in imported artwork is painted with the machine's fonts, as the
    /// PDF export paints it, rather than left out of the picture.
    #[test]
    fn text_in_a_picture_is_painted() {
        use base64::Engine as _;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="40" viewBox="0 0 100 40"><text x="4" y="30" font-family="sans-serif" font-size="28" fill="#000000">MX-1</text></svg>"##;
        let url = format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(svg)
        );
        let png = picture_png(&url).expect("text alone paints");
        let painted = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
        assert!(painted.pixels().iter().filter(|p| p.alpha() > 0).count() > 100);
    }

    /// A card's name and address start beside its drawing, as the canvas
    /// writes them, rather than centred in the room to its right; under a
    /// glyph they stay centred.
    #[test]
    fn a_cards_text_starts_beside_its_drawing() {
        let bytes = to_vsdx(&full()).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let named = |prefix: &str| {
            doc.descendants()
                .find(|s| {
                    s.has_tag_name("Shape")
                        && s.attribute("NameU").is_some_and(|v| v.starts_with(prefix))
                })
                .unwrap()
        };
        let align = |shape: roxmltree::Node| {
            shape
                .children()
                .find(|c| c.has_tag_name("Section") && c.attribute("N") == Some("Paragraph"))
                .and_then(|s| s.children().find(|r| r.has_tag_name("Row")))
                .and_then(|r| cell_of(r, "HorzAlign"))
                .and_then(|c| c.attribute("V").map(str::to_string))
        };
        assert_eq!(align(named("Core switch.")).as_deref(), Some("0"), "left");
        assert_eq!(
            align(named("Firewall.")),
            None,
            "centred, as the style sheet has it"
        );
    }

    /// Written out so the package can be unzipped and looked at, and — on a
    /// machine with Visio — opened (with `CORELENS_KEEP_TEST_OUTPUT=1`, which
    /// keeps the file and says where). It is the fullest drawing, so one
    /// look in Visio covers every kind of thing the export writes.
    #[test]
    fn a_real_drawing_is_written_out() {
        let bytes = to_vsdx(&pictured()).expect("vsdx");
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let out = scratch.path().join("corelens-visio-check.vsdx");
        std::fs::write(&out, &bytes).expect("write");
        // Removed with its folder, unless asked to keep it to look at.
        if std::env::var_os("CORELENS_KEEP_TEST_OUTPUT").is_some() {
            let _ = scratch.keep();
            eprintln!("kept {} ({} bytes)", out.display(), bytes.len());
        }
    }

    /// Every page, named, each its own part, and a routed link that
    /// the importer reads back with the same bends.
    #[test]
    fn pages_and_routes_survive_the_round_trip() {
        let mut d = lab();
        d.pages[0].name = "Core".into();
        let mut second = d.pages[0].clone();
        second.name = "Branch".into();
        // Down from a's centre (192, 144), across, and down into b's (864, 528).
        second.links[0].points = vec![[192.0, 336.0], [864.0, 336.0]];
        d.pages.push(second);
        let bytes = to_vsdx(&d).expect("vsdx");
        let pages = part(&bytes, "visio/pages/pages.xml");
        assert!(
            pages.contains(r#"Name="Core""#) && pages.contains(r#"Name="Branch""#),
            "{pages}"
        );
        assert!(part(&bytes, "[Content_Types].xml").contains("/visio/pages/page2.xml"));
        assert!(part(&bytes, "visio/pages/_rels/pages.xml.rels").contains(r#"Target="page2.xml""#));

        let read = corelens_formats::visio_import::import_vsdx(&bytes).expect("reads back");
        assert_eq!(read.pages.len(), 2);
        assert_eq!(read.pages[1].name, "Branch");
        assert_eq!(
            read.pages[0].links[0].waypoints,
            Vec::<[f64; 2]>::new(),
            "a straight link stays straight"
        );
        let bends = &read.pages[1].links[0].waypoints;
        assert_eq!(bends.len(), 2, "{bends:?}");
        // 192px = 2in; 336px down a 12.75in page is 9.25in up.
        assert!(
            (bends[0][0] - 2.0).abs() < 1e-3 && (bends[0][1] - 9.25).abs() < 1e-3,
            "{bends:?}"
        );
        assert!(
            (bends[1][0] - 9.0).abs() < 1e-3 && (bends[1][1] - 9.25).abs() < 1e-3,
            "{bends:?}"
        );
    }

    /// A curve is written as the short straight pieces it is drawn with, and
    /// marked as a curved connector; it is read back as a curve, not as a
    /// route bent by hand at every one of those pieces.
    #[test]
    fn a_curve_comes_back_as_a_curve() {
        let mut d = lab();
        let l = &mut d.pages[0].links[0];
        l.route = "curved".into();
        l.points = (1..12)
            .map(|i| {
                let t = f64::from(i) / 12.0;
                [192.0 + 672.0 * t, 144.0 + 384.0 * t * t]
            })
            .collect();
        let mut square = l.clone();
        square.route = "step".into();
        square.points = vec![[192.0, 336.0], [864.0, 336.0]];
        d.pages[0].links.push(square);
        let bytes = to_vsdx(&d).expect("vsdx");
        let read = corelens_formats::visio_import::import_vsdx(&bytes).expect("reads back");
        let links = &read.pages[0].links;
        assert_eq!(links.len(), 2);
        assert_eq!(
            links[0].waypoints,
            Vec::<[f64; 2]>::new(),
            "the curve has no bends"
        );
        assert_eq!(
            links[1].waypoints.len(),
            2,
            "a square route keeps its bends: {:?}",
            links[1].waypoints
        );
    }

    /// Widened it: `]]>` may not appear in character data at all, and
    /// a link's label goes through the same door as a device's name. A
    /// control character XML cannot hold is dropped, and a line break in an
    /// attribute is kept as a reference rather than read back as a space.
    #[test]
    fn a_name_with_xml_in_it_cannot_break_the_file() {
        let mut d = lab();
        d.pages[0].shapes[0].name = "SW <core> & \"edge\" ]]> it's\u{1}\u{b}".into();
        d.pages[0].shapes[0].data = vec![VisioDatum {
            label: "Notes\u{0}".into(),
            value: "two\nlines".into(),
        }];
        d.pages[0].name = "Core \"1\"\u{1f}".into();
        if let Some(link) = d.pages[0].links.first_mut() {
            link.label = "Gi0/1 <-> Gi0/2 & \"trunk\"".into();
        }
        let bytes = to_vsdx(&d).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        assert!(
            page.contains("SW &lt;core&gt; &amp; &quot;edge&quot; ]]&gt; it&apos;s</Text>"),
            "{page}"
        );
        assert!(!page.contains("<core>"));
        assert!(
            !page.contains("]]>"),
            "the CDATA terminator never reaches character data"
        );
        assert!(
            page.contains("Gi0/1 &lt;-&gt; Gi0/2 &amp; &quot;trunk&quot;"),
            "{page}"
        );
        assert!(page.contains(r#"V="two&#10;lines""#), "{page}");
        roxmltree::Document::parse(&page).expect("the page is well-formed XML");
        let read = corelens_formats::visio_import::import_vsdx(&bytes).expect("reads back");
        assert_eq!(read.pages[0].name, "Core \"1\"");
    }

    #[test]
    fn a_link_to_a_device_that_is_not_there_is_skipped_not_written_broken() {
        let mut d = lab();
        d.pages[0].links.push(link("a", "ghost", ""));
        let bytes = to_vsdx(&d).expect("vsdx");
        let page = part(&bytes, "visio/pages/page1.xml");
        assert_eq!(
            page.matches("Type=\"Shape\"").count(),
            3,
            "the ghost link must not be drawn"
        );
        assert_consistent(&bytes);
    }
    /// A styled name is written in its face, size, weight, slant and colour,
    /// the lines under it in the default, and the text still reads back as
    /// it was written.
    #[test]
    fn a_styled_name_is_written_in_its_font() {
        let mut d = full();
        d.pages[0].shapes[0].font = Some(VisioFont {
            face: "Times New Roman".into(),
            size: 24.0,
            bold: true,
            italic: true,
            color: "#112233".into(),
        });
        d.pages[0].notes[0].font = Some(VisioFont {
            face: "Consolas".into(),
            size: 18.0,
            ..Default::default()
        });
        let bytes = to_vsdx(&d).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        roxmltree::Document::parse(&page).expect("the page is well-formed XML");
        let doc = roxmltree::Document::parse(&page).unwrap();
        let shape_with = |text: &str| {
            doc.descendants()
                .find(|n| {
                    n.has_tag_name("Shape")
                        && n.children().any(|t| {
                            t.has_tag_name("Text")
                                && t.descendants()
                                    .filter(|x| x.is_text())
                                    .any(|x| x.text().is_some_and(|x| x.contains(text)))
                        })
                })
                .unwrap_or_else(|| panic!("a shape with {text}"))
        };
        let row_cells =
            |shape: roxmltree::Node, ix: &str| -> BTreeMap<String, (String, Option<String>)> {
                let section = shape
                    .children()
                    .find(|c| c.has_tag_name("Section") && c.attribute("N") == Some("Character"))
                    .expect("a Character section");
                let row = section
                    .children()
                    .find(|r| r.has_tag_name("Row") && r.attribute("IX") == Some(ix))
                    .expect("the row");
                row.children()
                    .filter(|c| c.has_tag_name("Cell"))
                    .map(|c| {
                        (
                            c.attribute("N").unwrap().to_string(),
                            (
                                c.attribute("V").unwrap().to_string(),
                                c.attribute("U").map(str::to_string),
                            ),
                        )
                    })
                    .collect()
            };
        let fw = shape_with("EDGE-FW1");
        let name = row_cells(fw, "0");
        assert_eq!(
            name.get("Font").map(|v| v.0.as_str()),
            Some("Times New Roman")
        );
        assert_eq!(name.get("Color").map(|v| v.0.as_str()), Some("#112233"));
        assert_eq!(
            name.get("Style").map(|v| v.0.as_str()),
            Some("3"),
            "bold and italic"
        );
        // 24px is a quarter of an inch, shown as 18pt.
        assert_eq!(
            name.get("Size"),
            Some(&("0.25".to_string(), Some("PT".to_string())))
        );
        assert!(
            row_cells(fw, "1").is_empty(),
            "the address under the name keeps the default"
        );
        assert!(
            page.contains("<cp IX=\"0\"/>EDGE-FW1\n<cp IX=\"1\"/>192.0.2.1</Text>"),
            "{page}"
        );

        let note = shape_with("Change window");
        let cells = row_cells(note, "0");
        assert_eq!(cells.get("Font").map(|v| v.0.as_str()), Some("Consolas"));
        assert_eq!(cells.get("Size").map(|v| v.0.as_str()), Some("0.1875"));
        assert!(!cells.contains_key("Style"), "neither bold nor italic");

        // Every face named is in the document's table of faces.
        let document = part(&bytes, "visio/document.xml");
        for (face, _) in FACES {
            assert!(
                document.contains(&format!("<FaceName NameU=\"{face}\"")),
                "{face} in {document}"
            );
        }

        let read = corelens_formats::visio_import::import_vsdx(&bytes).expect("reads back");
        let fw = read.pages[0]
            .devices
            .iter()
            .find(|d| d.label == "EDGE-FW1")
            .expect("the firewall, by its name");
        assert_eq!(
            fw.addresses,
            vec!["192.0.2.1".to_string()],
            "the caption still reads as the address"
        );
    }

    /// A link's ports are written in their style and its label under them
    /// in its own, each in a run of its own, and the text still reads back
    /// as the two ports and the label.
    #[test]
    fn a_styled_link_label_is_written_in_its_font() {
        let mut d = full();
        d.pages[0].links[0].port_font = Some(VisioFont {
            face: "Consolas".into(),
            bold: true,
            ..Default::default()
        });
        d.pages[0].links[0].label_font = Some(VisioFont {
            face: "Times New Roman".into(),
            size: 16.0,
            color: "#112233".into(),
            ..Default::default()
        });
        // Only the label styled, on a link with no ports.
        d.pages[0].links[1].source_port = String::new();
        d.pages[0].links[1].target_port = String::new();
        d.pages[0].links[1].label = "Air".into();
        d.pages[0].links[1].label_font = Some(VisioFont {
            face: "Arial".into(),
            ..Default::default()
        });
        let bytes = to_vsdx(&d).expect("vsdx");
        assert_consistent(&bytes);
        let page = part(&bytes, "visio/pages/page1.xml");
        let doc = roxmltree::Document::parse(&page).expect("the page is well-formed XML");
        let shape_with = |text: &str| {
            doc.descendants()
                .find(|n| {
                    n.has_tag_name("Shape")
                        && n.children().any(|t| {
                            t.has_tag_name("Text")
                                && t.descendants()
                                    .filter(|x| x.is_text())
                                    .any(|x| x.text().is_some_and(|x| x.contains(text)))
                        })
                })
                .unwrap_or_else(|| panic!("a shape with {text}"))
        };
        let row = |shape: roxmltree::Node, ix: &str| -> BTreeMap<String, String> {
            let section = shape
                .children()
                .find(|c| c.has_tag_name("Section") && c.attribute("N") == Some("Character"))
                .expect("a Character section");
            let row = section
                .children()
                .find(|r| r.has_tag_name("Row") && r.attribute("IX") == Some(ix))
                .expect("the row");
            row.children()
                .filter(|c| c.has_tag_name("Cell"))
                .map(|c| {
                    (
                        c.attribute("N").unwrap().to_string(),
                        c.attribute("V").unwrap().to_string(),
                    )
                })
                .collect()
        };
        let uplink = shape_with("Uplink");
        let ports = row(uplink, "0");
        assert_eq!(ports.get("Font").map(String::as_str), Some("Consolas"));
        assert_eq!(ports.get("Style").map(String::as_str), Some("1"));
        let label = row(uplink, "1");
        assert_eq!(
            label.get("Font").map(String::as_str),
            Some("Times New Roman")
        );
        assert_eq!(label.get("Color").map(String::as_str), Some("#112233"));
        assert!(
            page.contains("<cp IX=\"0\"/>Gi0/1 &lt;&gt; Te1/0/1\n<cp IX=\"1\"/>Uplink</Text>"),
            "{page}"
        );
        let air = shape_with("Air");
        assert_eq!(row(air, "0").get("Font").map(String::as_str), Some("Arial"));
        assert!(page.contains("<Text>Air</Text>"), "{page}");

        let read = corelens_formats::visio_import::import_vsdx(&bytes).expect("reads back");
        let uplink = read.pages[0]
            .links
            .iter()
            .find(|l| l.source_port == "Gi0/1")
            .expect("the uplink, by its port");
        assert_eq!(uplink.target_port, "Te1/0/1");
    }

    /// A link without a style is written as it always was.
    #[test]
    fn an_unstyled_link_has_no_character_section() {
        let page = part(&to_vsdx(&full()).expect("vsdx"), "visio/pages/page1.xml");
        assert!(
            page.contains("<Text>Gi0/1 &lt;&gt; Te1/0/1\nUplink</Text>"),
            "{page}"
        );
    }

    /// A face not on the list, a colour that is not one and a size of
    /// nothing set nothing, and the text is written as it always was.
    #[test]
    fn a_font_outside_the_list_changes_nothing() {
        let plain = part(&to_vsdx(&lab()).expect("vsdx"), "visio/pages/page1.xml");
        let mut d = lab();
        d.pages[0].shapes[0].font = Some(VisioFont {
            face: "Comic Sans MS\" onload=\"x".into(),
            size: 0.0,
            bold: false,
            italic: false,
            color: "red".into(),
        });
        let page = part(&to_vsdx(&d).expect("vsdx"), "visio/pages/page1.xml");
        assert_eq!(page, plain);
        assert!(!page.contains("Comic Sans"));
    }
}
