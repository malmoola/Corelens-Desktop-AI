//! A diagnosis as a PDF: the Markdown report laid out on A4 pages, with
//! the same SVG-to-PDF writer the diagram export uses, so text stays text.
//! Headings are larger, evidence and commands monospace, long lines wrapped
//! by the widths of the widest face they can be drawn in; nothing in the report is read as markup.
//! Where the page sends the report's map, the drawing of the page that
//! holds it with the diagnosis over it, that is the last page, at its own
//! size.

const W: f64 = 595.0;
const H: f64 = 842.0;
const MARGIN: f64 = 48.0;

struct Line {
    text: String,
    size: f64,
    bold: bool,
    mono: bool,
    indent: f64,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// How wide each character from the space to the tilde is, in thousandths
/// of the size, regular and bold: DejaVu Sans, the widest of the faces the
/// PDF writer binds `sans-serif` to. What fits in it fits in the others.
const REGULAR: [u16; 95] = [
    318, 401, 460, 838, 636, 950, 780, 275, 390, 390, 500, 838, 318, 361, 318, 337, 636, 636, 636,
    636, 636, 636, 636, 636, 636, 636, 337, 337, 838, 838, 838, 531, 1000, 684, 686, 698, 770, 632,
    575, 775, 752, 295, 295, 656, 557, 863, 748, 787, 603, 787, 695, 635, 611, 732, 684, 989, 685,
    611, 685, 390, 337, 390, 838, 500, 500, 613, 635, 550, 635, 615, 352, 635, 634, 278, 278, 579,
    278, 974, 634, 612, 635, 635, 411, 521, 392, 634, 592, 818, 592, 592, 525, 636, 337, 636, 838,
];
const BOLD: [u16; 95] = [
    348, 456, 521, 838, 696, 1002, 872, 306, 457, 457, 523, 838, 380, 415, 380, 365, 696, 696, 696,
    696, 696, 696, 696, 696, 696, 696, 400, 400, 838, 838, 838, 580, 1000, 774, 762, 734, 830, 683,
    683, 821, 837, 372, 372, 775, 637, 995, 837, 850, 733, 850, 770, 720, 682, 812, 774, 1103, 771,
    724, 725, 457, 365, 457, 838, 500, 500, 675, 716, 593, 716, 678, 435, 716, 712, 343, 343, 665,
    343, 1042, 712, 687, 716, 716, 493, 595, 478, 712, 652, 924, 645, 652, 582, 712, 365, 712, 838,
];

/// How wide a character is at size 1, never less than it is drawn. One the
/// tables do not have (an arrow, a dash, a letter of another script) counts
/// as a whole em.
fn wide(c: char, bold: bool, mono: bool) -> f64 {
    let at = (c as usize).checked_sub(32).filter(|i| *i < REGULAR.len());
    match at {
        Some(_) if mono => 0.603,
        Some(i) => f64::from(if bold { BOLD[i] } else { REGULAR[i] }) / 1000.0,
        None => 1.0,
    }
}

/// Breaks `text` so that no piece is wider than `room`, on spaces where it
/// can.
fn wrap(text: &str, room: f64, width: &dyn Fn(char) -> f64) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    let of = |s: &str| s.chars().map(width).sum::<f64>();
    for word in text.split(' ') {
        let mut word = word.to_string();
        while of(&word) > room {
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            let mut taken = 0.0;
            let fits = word
                .chars()
                .take_while(|c| {
                    taken += width(*c);
                    taken <= room
                })
                .count()
                .max(1);
            let head: String = word.chars().take(fits).collect();
            word = word.chars().skip(fits).collect();
            out.push(head);
        }
        if of(&line) + width(' ') + of(&word) > room && !line.is_empty() {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    out.push(line);
    out
}

fn lines(md: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut fenced = false;
    for raw in md.lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let (text, size, bold, mono, indent) = if fenced {
            (raw.trim_end().to_string(), 8.0, false, true, 14.0)
        } else if let Some(t) = raw.strip_prefix("# ") {
            (t.to_string(), 18.0, true, false, 0.0)
        } else if let Some(t) = raw.strip_prefix("## ") {
            (t.to_string(), 14.0, true, false, 0.0)
        } else if let Some(t) = raw.strip_prefix("### ") {
            (t.to_string(), 11.0, true, false, 0.0)
        } else if raw.trim() == "---" {
            (String::new(), 9.0, false, false, 0.0)
        } else {
            let depth = (raw.len() - trimmed.len()) as f64;
            (
                trimmed.replace("**", "").replace('`', ""),
                9.5,
                false,
                false,
                depth * 4.0,
            )
        };
        let room = (W - 2.0 * MARGIN - indent).max(100.0);
        for piece in wrap(&text, room, &|c| size * wide(c, bold, mono)) {
            out.push(Line {
                text: piece,
                size,
                bold,
                mono,
                indent,
            });
        }
    }
    out
}

/// The pages as SVG documents.
pub fn pages(md: &str) -> Vec<String> {
    pages_for(md, "diagnosis")
}

/// The pages as SVG documents, each footed with what the document is.
pub fn pages_for(md: &str, what: &str) -> Vec<String> {
    let mut pages = Vec::new();
    let mut body = String::new();
    let mut y = MARGIN;
    let mut n = 1;
    let footer = |n: usize| {
        format!(
            r##"<text x="{}" y="{}" font-family="sans-serif" font-size="8" fill="#666" text-anchor="end">Corelens Desktop AI · {what} · page {n}</text>"##,
            W - MARGIN,
            H - 24.0
        )
    };
    for l in lines(md) {
        let step = l.size * 1.45 + if l.bold { 4.0 } else { 0.0 };
        if y + step > H - MARGIN {
            pages.push(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}"><rect width="100%" height="100%" fill="#fff"/>{body}{}</svg>"##, footer(n)));
            body.clear();
            y = MARGIN;
            n += 1;
        }
        y += step;
        if l.text.is_empty() {
            continue;
        }
        body.push_str(&format!(
            r##"<text x="{}" y="{y:.1}" font-family="{}" font-size="{}" font-weight="{}" fill="#111" xml:space="preserve">{}</text>"##,
            MARGIN + l.indent,
            if l.mono { "monospace" } else { "sans-serif" },
            l.size,
            if l.bold { "bold" } else { "normal" },
            esc(&l.text)
        ));
    }
    pages.push(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}"><rect width="100%" height="100%" fill="#fff"/>{body}{}</svg>"##, footer(n)));
    pages
}

/// The largest map drawing taken: a page of a few thousand devices with
/// their labels is well under it, and a drawing past it is not a map.
pub const MAP_SVG_MAX: usize = 32 * 1024 * 1024;

/// The report's pages, then its map page where there is one. The map is the
/// page's own drawing, an SVG document; anything else is refused in words
/// rather than written into the PDF.
pub fn report_pdf(md: &str, map_svg: Option<&str>) -> Result<Vec<u8>, String> {
    let mut all = pages(md);
    if let Some(svg) = map_svg.map(str::trim).filter(|s| !s.is_empty()) {
        if svg.len() > MAP_SVG_MAX {
            return Err("The map page is too large to put in the PDF.".into());
        }
        if !(svg.starts_with("<?xml") || svg.starts_with("<svg")) || !svg.contains("<svg") {
            return Err("The map page is not a drawing Corelens made.".into());
        }
        all.push(svg.to_string());
    }
    crate::pdf::svgs_to_pdf(&all)
        .map_err(|e| format!("The diagnosis could not be written as a PDF: {e}"))
}

/// [`markdown_pdf`] for another kind of document, named in each page's foot.
pub fn markdown_pdf_for(md: &str, what: &str) -> Result<Vec<u8>, String> {
    crate::pdf::svgs_to_pdf(&pages_for(md, what))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_report_breaks_into_pages_and_escapes_what_the_network_said() {
        let mut md = String::from(
            "# Diagnosis — <Lab>\n\n## Findings\n\n```text\nGi0/1 description <script>&\"\n```\n",
        );
        for i in 0..200 {
            md.push_str(&format!("- finding {i} with a sentence long enough to need wrapping across the width of an A4 page at this size, twice over\n"));
        }
        let p = pages(&md);
        assert!(p.len() > 3, "{} pages", p.len());
        assert!(p[0].contains("&lt;script&gt;&amp;&quot;") && !p[0].contains("<script>"));
        assert!(p.last().unwrap().contains(&format!("page {}", p.len())));
        let pdf = report_pdf(&md, None).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
    }

    /// A step's heading ran past the right margin to the edge of the page:
    /// bold capitals and digits are far wider than the average the lines
    /// were broken by. Each line of every size is laid out here with the
    /// machine's own font and must end inside the margin.
    #[test]
    fn no_line_runs_past_the_right_margin() {
        let md = "# Diagnosis — EXAMPLE WAREHOUSE MANAGEMENT AND WMS NETWORK MIGRATION, WEEK 48\n\n\
## WHAT COULD NOT BE CHECKED ON THE WWW GATEWAY MEMBERS OF MOMBASA AND WARMINGHAM\n\n\
### Step 1 — Allow VLAN 30 on Po13 of DIST-1 on DIST-1 (proposed, waiting for approval in Corelens (change ee1e2562))\n\n\
WWW MMMM WWWW MMMM WAN GATEWAY WWWW MMMM WWWW MMMM WAN GATEWAY WWWW MMMM WWWW MMMM WAN GATEWAY WWWW\n\n\
- **CORE-1** — a line of an ordinary sentence, long enough to be broken once at the least, as the findings of a report are\n\n\
```text\nMMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW MMMMWWWW\n```\n";
        let mut options = svg2pdf::usvg::Options::default();
        options.fontdb_mut().load_system_fonts();
        crate::pdf::resolve_generic_families(&mut options);
        let mut lines = 0;
        for svg in pages(md) {
            let tree = svg2pdf::usvg::Tree::from_str(&svg, &options).unwrap();
            for node in tree.root().children() {
                if let svg2pdf::usvg::Node::Text(t) = node {
                    lines += 1;
                    let right = f64::from(t.abs_bounding_box().right());
                    assert!(
                        right <= W - MARGIN + 1.0,
                        "a line ends at {right:.0}, past the margin at {:.0}: {:?}",
                        W - MARGIN,
                        t.chunks().iter().map(|c| c.text()).collect::<String>()
                    );
                }
            }
        }
        assert!(lines > 10, "{lines} lines were laid out");
    }

    fn page_count(pdf: &[u8]) -> usize {
        let text = String::from_utf8_lossy(pdf);
        text.matches("/Type /Page\n").count()
            + text.matches("/Type /Page\r").count()
            + text.matches("/Type /Page/").count()
            + text.matches("/Type /Page ").count()
    }

    /// A map drawn as the export draws it: a title block, two devices, the
    /// path between them and a device name with markup in it, escaped.
    const MAP: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="842" height="595" viewBox="0 0 842 595" font-family="ui-sans-serif, Segoe UI, Roboto, sans-serif">
  <rect width="100%" height="100%" fill="#ffffff"/>
  <text x="18" y="30" font-size="18" font-weight="600" fill="#0d1722">Example project — diagnosis d1 on Page 1</text>
  <rect x="100" y="200" width="176" height="96" fill="none" stroke="#3b4a5e"/>
  <text x="120" y="250" font-size="14" fill="#0d1722">EXAMPLE-SW1</text>
  <rect x="500" y="200" width="176" height="96" fill="none" stroke="#3b4a5e"/>
  <text x="520" y="250" font-size="14" fill="#0d1722">EXAMPLE-SW2 &lt;b&gt;</text>
  <g class="cv-diag" data-run="d1" data-kind="path">
    <path d="M276,248L500,248" fill="none" stroke="#4a7300" stroke-width="7" stroke-opacity="0.6"/>
    <rect x="492" y="192" width="192" height="112" rx="56" fill="none" stroke="#c0392b" stroke-width="4"/>
  </g>
</svg>"##;

    #[test]
    fn a_map_is_the_last_page_and_its_device_names_can_be_read() {
        let md = "# Diagnosis — Example project\n\n## Path\n\n- EXAMPLE-SW1 → EXAMPLE-SW2\n";
        let without = report_pdf(md, None).unwrap();
        let with = report_pdf(md, Some(MAP)).unwrap();
        assert_eq!(page_count(&without) + 1, page_count(&with), "one more page");
        assert!(
            String::from_utf8_lossy(&with).contains("/MediaBox [0 0 842 595]"),
            "the map keeps its own size"
        );
        let text = pdf_extract::extract_text_from_mem(&with).expect("the PDF's text can be read");
        // The extractor spaces each glyph apart; compared without spaces,
        // what follows the map's title is the map page.
        let squashed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let at = squashed
            .find("diagnosisd1onPage1")
            .expect("the map page's title is read");
        let map_page = &squashed[at..];
        assert!(
            map_page.contains("EXAMPLE-SW1") && map_page.contains("EXAMPLE-SW2"),
            "the device names are on the map page: {map_page:?}"
        );
        assert!(
            map_page.contains("EXAMPLE-SW2<b>"),
            "a name is shown as written: {map_page:?}"
        );
        // An empty map is no map.
        assert_eq!(
            page_count(&report_pdf(md, Some("  ")).unwrap()),
            page_count(&without)
        );
    }

    #[test]
    fn a_map_that_is_not_a_drawing_is_refused() {
        let md = "# Diagnosis\n";
        assert!(report_pdf(md, Some("<html><body>no</body></html>"))
            .unwrap_err()
            .contains("not a drawing"));
        assert!(report_pdf(
            md,
            Some("<svg xmlns=\"http://www.w3.org/2000/svg\"><unclosed")
        )
        .is_err());
        let huge = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\">{}</svg>",
            " ".repeat(MAP_SVG_MAX)
        );
        assert!(report_pdf(md, Some(&huge))
            .unwrap_err()
            .contains("too large"));
    }
}
