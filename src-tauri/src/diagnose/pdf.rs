//! A diagnosis as a PDF: the Markdown report laid out on A4 pages, with
//! the same SVG-to-PDF writer the diagram export uses, so text stays text.
//! Headings are larger, evidence and commands monospace, long lines wrapped
//! by an estimate of their width; nothing in the report is read as markup.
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

/// Breaks `text` so each piece fits `chars` characters, on spaces where it can.
fn wrap(text: &str, chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let mut word = word.to_string();
        while word.chars().count() > chars {
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            let head: String = word.chars().take(chars).collect();
            word = word.chars().skip(chars).collect();
            out.push(head);
        }
        if line.chars().count() + word.chars().count() + 1 > chars && !line.is_empty() {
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
        let per_char = if mono { size * 0.6 } else { size * 0.52 };
        let chars = (((W - 2.0 * MARGIN - indent) / per_char) as usize).max(20);
        for piece in wrap(&text, chars) {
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
