//! EMF/WMF → SVG for the icon library.
//!
//! A vendor shape arrives as an EMF more often than as an SVG. LibreOffice
//! can draw it, so when a library folder contains EMF or WMF files they are
//! converted through `soffice` at scan time instead of being counted and
//! refused. The conversion has the same two problems the PPTX pipeline
//! (scripts/import-pptx-stencils.mjs) solved, and this module is a port of
//! its answers: LibreOffice puts the artwork in the corner of a full A4 page
//! (the "Untitled Drawing" speck), so the viewBox is cropped to the real
//! content; and it writes embedded bitmaps with a negative height, which is
//! invalid SVG drawn upside down, so those are rewritten as positive
//! geometry plus an explicit mirror. Change one port and change the other.

use base64::Engine as _;
use corelens_diagnose::report::counted;
use std::path::{Path, PathBuf};

/// Every point a path's commands touch, control points included — enough for
/// a bounding box, which is all the crop needs.
pub fn path_points(d: &str) -> Vec<(f64, f64)> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            tokens.push(ch.to_string());
        } else if ch.is_ascii_digit() || ch == '.' || ch == 'e' || ch == 'E' {
            cur.push(ch);
        } else if ch == '-' {
            // A minus both separates numbers and signs the next one: "10-20"
            // is two tokens, "1e-5" is one.
            if cur.ends_with('e') || cur.ends_with('E') || cur.is_empty() {
                cur.push(ch);
            } else {
                tokens.push(std::mem::take(&mut cur));
                cur.push(ch);
            }
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }

    let mut out = Vec::new();
    let (mut x, mut y, mut sx, mut sy) = (0f64, 0f64, 0f64, 0f64);
    let mut i = 0usize;
    let mut cmd = ' ';
    let num = |i: &mut usize, tokens: &[String]| -> f64 {
        let v = tokens.get(*i).and_then(|t| t.parse().ok()).unwrap_or(0.0);
        *i += 1;
        v
    };
    while i < tokens.len() {
        if tokens[i].len() == 1 && tokens[i].chars().next().unwrap().is_ascii_alphabetic() {
            cmd = tokens[i].chars().next().unwrap();
            i += 1;
        }
        let rel = cmd.is_ascii_lowercase() && cmd != 'z';
        match cmd.to_ascii_uppercase() {
            'M' | 'L' | 'T' => {
                let (nx, ny) = (num(&mut i, &tokens), num(&mut i, &tokens));
                x = if rel { x + nx } else { nx };
                y = if rel { y + ny } else { ny };
                if cmd.eq_ignore_ascii_case(&'M') {
                    sx = x;
                    sy = y;
                }
                out.push((x, y));
            }
            'H' => {
                let n = num(&mut i, &tokens);
                x = if rel { x + n } else { n };
                out.push((x, y));
            }
            'V' => {
                let n = num(&mut i, &tokens);
                y = if rel { y + n } else { n };
                out.push((x, y));
            }
            'C' => {
                for _ in 0..2 {
                    let (cx, cy) = (num(&mut i, &tokens), num(&mut i, &tokens));
                    out.push((if rel { x + cx } else { cx }, if rel { y + cy } else { cy }));
                }
                let (nx, ny) = (num(&mut i, &tokens), num(&mut i, &tokens));
                x = if rel { x + nx } else { nx };
                y = if rel { y + ny } else { ny };
                out.push((x, y));
            }
            'S' | 'Q' => {
                let (cx, cy) = (num(&mut i, &tokens), num(&mut i, &tokens));
                out.push((if rel { x + cx } else { cx }, if rel { y + cy } else { cy }));
                let (nx, ny) = (num(&mut i, &tokens), num(&mut i, &tokens));
                x = if rel { x + nx } else { nx };
                y = if rel { y + ny } else { ny };
                out.push((x, y));
            }
            'A' => {
                i += 5;
                let (nx, ny) = (num(&mut i, &tokens), num(&mut i, &tokens));
                x = if rel { x + nx } else { nx };
                y = if rel { y + ny } else { ny };
                out.push((x, y));
            }
            'Z' => {
                x = sx;
                y = sy;
            }
            _ => i += 1,
        }
    }
    out
}

/// The value of `name="..."` inside one tag's text, if present.
fn attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let mut from = 0usize;
    while let Some(rel) = tag[from..].find(&needle) {
        let at = from + rel;
        // Must be a whole attribute name, not the tail of a longer one.
        let ok = at == 0
            || !tag.as_bytes()[at - 1].is_ascii_alphanumeric()
                && tag.as_bytes()[at - 1] != b'-'
                && tag.as_bytes()[at - 1] != b':';
        let start = at + needle.len();
        let end = tag[start..].find('"')?;
        if ok {
            return Some(tag[start..start + end].to_string());
        }
        from = start + end + 1;
    }
    None
}

/// Every `<tag ...>` occurrence, as the tag's own text.
fn tags<'a>(svg: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(rel) = svg[i..].find(&open) {
        let start = i + rel;
        // "<path" must not match "<pattern".
        let after = svg
            .as_bytes()
            .get(start + open.len())
            .copied()
            .unwrap_or(b'>');
        if after.is_ascii_alphanumeric() {
            i = start + open.len();
            continue;
        }
        let end = svg[start..]
            .find('>')
            .map(|p| start + p + 1)
            .unwrap_or(svg.len());
        out.push(&svg[start..end]);
        i = end;
    }
    out
}

fn parse(v: Option<String>) -> Option<f64> {
    v.and_then(|s| s.parse().ok())
}

/// Rewrites the viewBox to the drawn content plus ~2% padding, and drops
/// width/height so the icon scales to its container. `None` when nothing
/// drawable was found.
pub fn crop_to_content(svg: &str) -> Option<String> {
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for t in tags(svg, "path") {
        if let Some(d) = attr(t, "d") {
            pts.extend(path_points(&d));
        }
    }
    for t in tags(svg, "rect") {
        if let (Some(x), Some(y), Some(w), Some(h)) = (
            parse(attr(t, "x")),
            parse(attr(t, "y")),
            parse(attr(t, "width")),
            parse(attr(t, "height")),
        ) {
            pts.push((x, y));
            pts.push((x + w, y + h));
        }
    }
    for name in ["circle", "ellipse"] {
        for t in tags(svg, name) {
            let r = parse(attr(t, "r"))
                .or_else(|| parse(attr(t, "rx")))
                .or_else(|| parse(attr(t, "ry")));
            if let (Some(cx), Some(cy), Some(r)) = (parse(attr(t, "cx")), parse(attr(t, "cy")), r) {
                pts.push((cx - r, cy - r));
                pts.push((cx + r, cy + r));
            }
        }
    }
    for t in tags(svg, "image") {
        if let (Some(x), Some(y), Some(w), Some(h)) = (
            parse(attr(t, "x")),
            parse(attr(t, "y")),
            parse(attr(t, "width")),
            parse(attr(t, "height")),
        ) {
            pts.push((x, y));
            pts.push((x + w, y + h));
        }
    }
    if pts.is_empty() {
        return None;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for (x, y) in pts {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let w = (max_x - min_x).max(1.0);
    let h = (max_y - min_y).max(1.0);
    let pad = w.max(h) * 0.02;
    let r2 = |n: f64| (n * 100.0).round() / 100.0;
    let vb = format!(
        "{} {} {} {}",
        r2(min_x - pad),
        r2(min_y - pad),
        r2(w + pad * 2.0),
        r2(h + pad * 2.0)
    );

    // Rewrite the root <svg> tag alone: drop viewBox/width/height, add ours.
    let start = svg.find("<svg")?;
    let end = svg[start..].find('>')? + start;
    let mut root = svg[start..=end].to_string();
    for name in ["viewBox", "width", "height"] {
        if let Some(v) = attr(&root, name) {
            root = root.replace(&format!(" {name}=\"{v}\""), "");
        }
    }
    root = root.replacen("<svg", &format!("<svg viewBox=\"{vb}\""), 1);
    Some(format!("{}{}{}", &svg[..start], root, &svg[end + 1..]))
}

/// LibreOffice writes EMF bitmaps bottom-up and leans on a negative height to
/// flip them — invalid SVG, drawn upside down where drawn at all, and
/// invisible to the crop. Positive geometry plus an explicit mirror says the
/// same thing legally.
pub fn normalize_images(svg: &str) -> String {
    let mut out = svg.to_string();
    for t in tags(svg, "image") {
        let (Some(x), Some(y), Some(w), Some(h)) = (
            parse(attr(t, "x")),
            parse(attr(t, "y")),
            parse(attr(t, "width")),
            parse(attr(t, "height")),
        ) else {
            continue;
        };
        if w >= 0.0 && h >= 0.0 {
            continue;
        }
        let (mut x, mut y, mut w, mut h) = (x, y, w, h);
        let mut flip = String::new();
        if h < 0.0 {
            y += h;
            h = -h;
            flip = format!(" transform=\"matrix(1 0 0 -1 0 {})\"", 2.0 * y + h);
        }
        if w < 0.0 {
            x += w;
            w = -w;
        }
        let mut fixed = t.to_string();
        for (name, v) in [("x", x), ("y", y), ("width", w), ("height", h)] {
            if let Some(old) = attr(&fixed, name) {
                fixed = fixed.replace(&format!("{name}=\"{old}\""), &format!("{name}=\"{v}\""));
            }
        }
        fixed = fixed.replacen("<image", &format!("<image{flip}"), 1);
        out = out.replace(t, &fixed);
    }
    out
}

/// Drop the XML prolog, DOCTYPE, LibreOffice's boilerplate defs and the
/// page-sized clip wrappers — everything that is about the A4 page rather
/// than the drawing.
pub fn strip_cruft(svg: &str) -> String {
    let mut s = svg.to_string();
    for open in ["<?xml", "<!DOCTYPE"] {
        while let Some(start) = s.find(open) {
            let end = s[start..]
                .find('>')
                .map(|p| start + p + 1)
                .unwrap_or(s.len());
            s.replace_range(start..end, "");
        }
    }
    // <defs class="...ClipPathGroup..."> ... </defs> and friends.
    loop {
        let mut removed = false;
        let mut i = 0usize;
        while let Some(rel) = s[i..].find("<defs") {
            let start = i + rel;
            let open_end = s[start..]
                .find('>')
                .map(|p| start + p + 1)
                .unwrap_or(s.len());
            let head = &s[start..open_end];
            let boiler = [
                "ClipPathGroup",
                "EmbeddedBulletChars",
                "TextShapeIndex",
                "BackgroundShapes",
            ]
            .iter()
            .any(|k| attr(head, "class").is_some_and(|c| c.contains(k)));
            if boiler {
                // A self-closing `<defs .../>` (soffice writes one
                // per page, content or not) has no `</defs>` of its own —
                // searching for one anyway finds the next *unrelated*
                // block's close and deletes everything in between,
                // orphaning any `<g>` that opened inside that range.
                let close = if head.ends_with("/>") {
                    open_end
                } else {
                    s[start..]
                        .find("</defs>")
                        .map(|p| start + p + "</defs>".len())
                        .unwrap_or(s.len())
                };
                s.replace_range(start..close, "");
                removed = true;
                break;
            }
            i = open_end;
        }
        if !removed {
            break;
        }
    }
    // A <g> that only carried the page clip contributes nothing without it.
    // A self-closing `<g clip-path="..."/>` was replaced wholesale
    // with a plain `<g>` — turning an already-empty, self-terminating tag
    // into an open one with nothing to ever close it, which is exactly the
    // "unclosed <g>" symptom another bug also produced from a different cause.
    // Self-closing collapses to nothing at all; only a real, non-empty
    // `<g clip-path="...">...</g>` loses just its clip-path.
    let mut i = 0usize;
    while let Some(rel) = s[i..].find("<g ") {
        let start = i + rel;
        let end = s[start..]
            .find('>')
            .map(|p| start + p + 1)
            .unwrap_or(s.len());
        let tag = &s[start..end];
        if attr(tag, "clip-path").is_some() && !tag.contains("id=") {
            let replacement = if tag.ends_with("/>") { "" } else { "<g>" };
            s.replace_range(start..end, replacement);
            i = start + replacement.len();
        } else {
            i = end;
        }
    }
    for _ in 0..3 {
        while let Some(p) = s.find("<g></g>") {
            s.replace_range(p..p + "<g></g>".len(), "");
        }
        let mut changed = false;
        let mut j = 0usize;
        while let Some(rel) = s[j..].find("<g>") {
            let start = j + rel;
            let after = start + 3;
            let rest = s[after..].trim_start();
            if rest.starts_with("</g>") {
                let close = s[after..].find("</g>").unwrap() + after + 4;
                s.replace_range(start..close, "");
                changed = true;
            } else {
                j = after;
            }
        }
        if !changed {
            break;
        }
    }
    s
}

/// The systems that put a converter in different places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Mac,
    Windows,
    Other,
}

impl System {
    /// The one this was built for.
    pub fn this() -> System {
        if cfg!(target_os = "macos") {
            System::Mac
        } else if cfg!(windows) {
            System::Windows
        } else {
            System::Other
        }
    }
}

/// Where a converter is installed on a system that does not put it where
/// programs are looked for by name. A Mac gives an application opened from
/// Finder a short `PATH` with neither LibreOffice's folder nor Homebrew's
/// in it, and LibreOffice's installer for Windows adds nothing to `PATH`:
/// asked for by bare name, an installed converter was reported missing.
fn usual_places(
    system: System,
    name: &str,
    home: Option<&Path>,
    program_folders: &[PathBuf],
) -> Vec<PathBuf> {
    let mut places = Vec::new();
    match system {
        System::Mac => {
            if name == "soffice" {
                places.push(PathBuf::from(
                    "/Applications/LibreOffice.app/Contents/MacOS/soffice",
                ));
                if let Some(home) = home {
                    places.push(home.join("Applications/LibreOffice.app/Contents/MacOS/soffice"));
                }
            }
            // Homebrew's two homes: Apple silicon's, then Intel's.
            places.push(Path::new("/opt/homebrew/bin").join(name));
            places.push(Path::new("/usr/local/bin").join(name));
        }
        System::Windows => {
            if name == "soffice" {
                for folder in program_folders {
                    places.push(
                        folder
                            .join("LibreOffice")
                            .join("program")
                            .join("soffice.exe"),
                    );
                }
            }
        }
        System::Other => {}
    }
    places
}

/// What to start for `name`: the name itself where the system finds it by
/// name, else the first of its usual places that holds it, else the name
/// again, so that what failed to start is said by the name a person knows.
fn choose_program(
    name: &str,
    found_by_name: bool,
    places: &[PathBuf],
    holds: &dyn Fn(&Path) -> bool,
) -> PathBuf {
    if found_by_name {
        return PathBuf::from(name);
    }
    places
        .iter()
        .find(|p| holds(p))
        .cloned()
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Whether a program of this name is in one of the folders of `PATH`.
fn found_by_name(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    // What `Command` would start for a bare name: on Windows that is
    // `name.exe` and nothing else, so a file called just `name` there (a
    // shell wrapper for another shell) is not it and must not hide the
    // installed program.
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(&path).any(|folder| folder.join(&file).is_file())
}

/// The folder beside the executable that the Windows installer lays
/// libvisio's converter in (scripts/windows-libvisio.mjs, shipped by
/// tauri.visio.conf.json).
pub const BUNDLED_VISIO_FOLDER: &str = "visio";

/// Where a converter that ships with Corelens itself sits: on Windows,
/// libvisio's tools in the `visio` folder beside the executable. Nothing
/// elsewhere, where the system's package manager provides them.
fn bundled_place(system: System, name: &str, exe_dir: Option<&Path>) -> Option<PathBuf> {
    let exe_dir = exe_dir?;
    match system {
        System::Windows if visio_tool_name(name) => Some(
            exe_dir
                .join(BUNDLED_VISIO_FOLDER)
                .join(format!("{name}.exe")),
        ),
        _ => None,
    }
}

/// Whether `name` is one of libvisio's converters.
fn visio_tool_name(name: &str) -> bool {
    matches!(name, "vss2xhtml" | "vsd2xhtml")
}

/// The converter `name`, as it is to be started on this system: the copy
/// that ships with Corelens where there is one, else the one the system
/// finds by name, else one in its usual places.
pub fn program(name: &str) -> PathBuf {
    let system = System::this();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    if let Some(bundled) = bundled_place(system, name, exe_dir.as_deref()).filter(|p| p.is_file()) {
        return bundled;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let folders: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    choose_program(
        name,
        found_by_name(name),
        &usual_places(system, name, home.as_deref(), &folders),
        &|p| p.is_file(),
    )
}

/// A command for a converter that opens no window of its own: a console
/// program started from a windowed one on Windows otherwise flashes a
/// console for every stencil converted.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// What a person is told to do about a converter that is not there. The
/// page words each one (`iconLibrary.advice.*` in the catalogue).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Advice {
    /// Linux: the distribution's package.
    InstallLibreofficeDraw,
    /// Mac and Windows: LibreOffice's own installer.
    InstallLibreoffice,
    /// Linux: the distribution's libvisio-tools.
    InstallLibvisioTools,
    /// Mac: Homebrew's libvisio.
    BrewLibvisio,
    /// Windows: the converter ships with Corelens, so one that is missing
    /// is a damaged installation, not something to go and find.
    ReinstallCorelens,
}

/// What a person is told to do where LibreOffice is not found.
pub fn libreoffice_advice(system: System) -> Advice {
    match system {
        System::Other => Advice::InstallLibreofficeDraw,
        System::Mac | System::Windows => Advice::InstallLibreoffice,
    }
}

/// What a person is told to do where libvisio's tools are not found. On
/// Windows they come with Corelens, beside the executable.
pub fn libvisio_advice(system: System) -> Advice {
    match system {
        System::Other => Advice::InstallLibvisioTools,
        System::Mac => Advice::BrewLibvisio,
        System::Windows => Advice::ReinstallCorelens,
    }
}

/// Which libvisio CLI reads a Visio file of this extension: stencils through
/// vss2xhtml, drawings through vsd2xhtml. `None` when it is not a Visio file.
pub fn visio_tool_for(ext: &str) -> Option<&'static str> {
    if ext.eq_ignore_ascii_case("vss") || ext.eq_ignore_ascii_case("vssx") {
        Some("vss2xhtml")
    } else if ext.eq_ignore_ascii_case("vsd") || ext.eq_ignore_ascii_case("vsdx") {
        Some("vsd2xhtml")
    } else {
        None
    }
}

/// Whether the libvisio CLIs are installed.
pub fn libvisio_available() -> bool {
    quiet_command(program("vss2xhtml"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
}

/// Where `name` would be started from: the program [`program`] chooses,
/// looked up in `PATH` when that is a bare name. None when it is nowhere.
fn located(name: &str) -> Option<PathBuf> {
    let chosen = program(name);
    if chosen.is_file() {
        return Some(chosen);
    }
    if chosen.parent().is_some_and(|p| !p.as_os_str().is_empty()) {
        return None;
    }
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|folder| folder.join(&file))
        .find(|p| p.is_file())
}

/// Who converts a Visio file here, as a string that changes whenever what
/// a conversion produces could: this build of Corelens, and each program
/// [`convert_visio`] may start (libvisio's two tools and LibreOffice, for
/// the pictures inside a stencil) by where it is, its size and its
/// modified time, or that it is not there.
pub fn visio_converter_identity() -> String {
    let mut id = format!("corelens {}", env!("CARGO_PKG_VERSION"));
    for name in ["vss2xhtml", "vsd2xhtml", "soffice"] {
        let found = located(name).and_then(|p| {
            let m = std::fs::metadata(&p).ok()?;
            let at = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            Some(format!("{}:{}:{at}", p.display(), m.len()))
        });
        id.push_str(&format!(
            "; {name}={}",
            found.as_deref().unwrap_or("absent")
        ));
    }
    id
}

/// Split a `vss2xhtml`/`vsd2xhtml` document into standalone SVGs — one per
/// stencil master (or drawing page). The tools write every element with an
/// `svg:` prefix and no default namespace; browsers want the opposite, so
/// the prefix comes off and the namespace becomes the default. Attributes
/// arrive unprefixed already.
pub fn split_visio_xhtml(xhtml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(rel) = xhtml[i..].find("<svg:svg") {
        let start = i + rel;
        let Some(endrel) = xhtml[start..].find("</svg:svg>") else {
            break;
        };
        let end = start + endrel + "</svg:svg>".len();
        let block = &xhtml[start..end];
        out.push(
            block
                .replace("<svg:", "<")
                .replace("</svg:", "</")
                .replace("xmlns:svg=", "xmlns="),
        );
        i = end;
    }
    out
}

/// What converting one Visio file gave.
#[derive(Debug, Clone, PartialEq)]
pub struct VisioDrawings {
    /// One standalone SVG per master or page.
    pub svgs: Vec<String>,
    /// Whether converting it again here could give anything else: false
    /// when a picture inside it was left undrawn while LibreOffice is
    /// installed, which a LibreOffice that failed or was stopped this once
    /// would also leave, so the result is not one to keep.
    pub whole: bool,
}

/// Run the right libvisio CLI on one Visio file and return one standalone
/// SVG per master or page, and whether that result is whole. The tools
/// write XHTML to stdout.
pub fn convert_visio(path: &Path) -> Result<VisioDrawings, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let tool = visio_tool_for(ext).ok_or_else(|| format!("not a Visio file: {ext}"))?;
    // The Windows tools read their argument in the system's ANSI code page,
    // where a name in another script does not survive; such a file is read
    // from a copy under a plain name instead.
    let copy = (cfg!(windows) && !path.to_string_lossy().is_ascii()).then(|| {
        let dir = unique_work_dir("corelens-visio");
        let _ = std::fs::create_dir_all(&dir);
        (
            dir.clone(),
            dir.join(format!("stencil.{}", ext.to_ascii_lowercase())),
        )
    });
    if let Some((_, plain)) = &copy {
        std::fs::copy(path, plain).map_err(|e| format!("could not be copied to be read: {e}"))?;
    }
    let read = copy
        .as_ref()
        .map(|(_, plain)| plain.as_path())
        .unwrap_or(path);
    let out = quiet_command(program(tool))
        .arg(read)
        .stdin(std::process::Stdio::null())
        .output();
    if let Some((dir, _)) = &copy {
        let _ = std::fs::remove_dir_all(dir);
    }
    let out = out.map_err(|e| format!("{tool} failed to start: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{tool}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let xhtml = String::from_utf8_lossy(&out.stdout);
    let svgs = split_visio_xhtml(&xhtml);
    if svgs.is_empty() {
        return Err(format!("{tool} produced no drawings"));
    }
    let (svgs, whole) = resolve_embedded_metafiles(svgs);
    Ok(VisioDrawings { svgs, whole })
}

/// Whether a stencil's pictures came out as they always would here:
/// every picture LibreOffice was given came back drawn, or LibreOffice
/// is not on this computer at all (its arrival changes the converter's
/// identity). A LibreOffice that is there but did not answer, or one that
/// left a picture undrawn, may do otherwise the next time.
fn pictures_whole(pending: usize, drawn: usize, soffice_runs: bool, soffice_present: bool) -> bool {
    if pending == 0 {
        return true;
    }
    if !soffice_runs {
        return !soffice_present;
    }
    drawn == pending
}

/// One `<image>` found inside a master's SVG whose picture is an inline EMF
/// or WMF payload, pending conversion.
struct EmbeddedImage {
    master: usize,
    tag: String,
    href: String,
    ext: &'static str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    bytes: Vec<u8>,
}

/// The slice of `s` up to and including its first `<svg ...>` open tag.
fn svg_open_tag(s: &str) -> &str {
    &s[..s.find('>').map(|p| p + 1).unwrap_or(s.len())]
}

/// Libvisio hands a stencil master back as an `<image>` pointing at
/// an inline `data:image/emf` or `data:image/wmf` payload — real Visio
/// artwork, but not something any webview rasterises from an SVG `<image>`
/// tag, so the master renders as a blank tile. Every embedded picture across
/// every master is decoded and run through `soffice` in one batched call —
/// the same conversion already done for a standalone EMF file on
/// disk — then spliced back in as vector content, scaled onto the image's
/// original box. A picture soffice cannot draw keeps its `<image>` tag,
/// which stays a blank tile rather than failing the whole stencil. On
/// Windows each picture is first drawn by Windows itself into a PNG in the
/// same box (metafile.rs), and only one it cannot draw goes to soffice.
///
/// The second value says whether the result is whole: see [`pictures_whole`].
fn resolve_embedded_metafiles(svgs: Vec<String>) -> (Vec<String>, bool) {
    let mut found = Vec::new();
    for (master, svg) in svgs.iter().enumerate() {
        for t in tags(svg, "image") {
            let Some(href) = attr(t, "xlink:href").or_else(|| attr(t, "href")) else {
                continue;
            };
            let ext = if href.starts_with("data:image/emf;base64,") {
                "emf"
            } else if href.starts_with("data:image/wmf;base64,") {
                "wmf"
            } else {
                continue;
            };
            let Some((_, b64)) = href.split_once("base64,") else {
                continue;
            };
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
                continue;
            };
            let (Some(x), Some(y), Some(width), Some(height)) = (
                parse(attr(t, "x")),
                parse(attr(t, "y")),
                parse(attr(t, "width")),
                parse(attr(t, "height")),
            ) else {
                continue;
            };
            found.push(EmbeddedImage {
                master,
                tag: t.to_string(),
                href: href.clone(),
                ext,
                x,
                y,
                width,
                height,
                bytes,
            });
        }
    }
    // Windows draws a metafile itself: each becomes a PNG in the same box,
    // which every webview draws, and only what it cannot draw is left for
    // LibreOffice.
    let mut svgs = svgs;
    let found: Vec<EmbeddedImage> = found
        .into_iter()
        .filter_map(|item| {
            let (w, h) = crate::metafile::pixel_size(item.width, item.height);
            match crate::metafile::render_png(&item.bytes, item.ext, w, h) {
                Some(png) => {
                    let picture = format!(
                        "data:image/png;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(png)
                    );
                    let drawn = item.tag.replacen(&item.href, &picture, 1);
                    svgs[item.master] = svgs[item.master].replacen(&item.tag, &drawn, 1);
                    None
                }
                None => Some(item),
            }
        })
        .collect();
    if found.is_empty() {
        return (svgs, true);
    }
    if !soffice_available() {
        let present = located("soffice").is_some();
        return (svgs, pictures_whole(found.len(), 0, false, present));
    }
    let dir = unique_profile_dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut files = Vec::new();
    for (i, item) in found.iter().enumerate() {
        let src = dir.join(format!("m{i}.{}", item.ext));
        if std::fs::write(&src, &item.bytes).is_ok() {
            files.push(src);
        }
    }
    let produced = convert_batch(&files, &dir).unwrap_or_default();
    let mut drawn = 0usize;
    let mut out = svgs;
    for (i, item) in found.iter().enumerate() {
        let stem = format!("m{i}");
        let Some(svg_path) = produced
            .iter()
            .find(|p| p.file_stem().and_then(|s| s.to_str()) == Some(stem.as_str()))
        else {
            continue;
        };
        let Ok(raw) = std::fs::read_to_string(svg_path) else {
            continue;
        };
        let Some(tidied) = tidy_converted(&raw) else {
            continue;
        };
        let Some(vb) = attr(svg_open_tag(&tidied), "viewBox") else {
            continue;
        };
        let nums: Vec<f64> = vb
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        if nums.len() != 4 || nums[2] == 0.0 || nums[3] == 0.0 {
            continue;
        }
        let (vx, vy, vw, vh) = (nums[0], nums[1], nums[2], nums[3]);
        let (sx, sy) = (item.width / vw, item.height / vh);
        let (tx, ty) = (item.x - vx * sx, item.y - vy * sy);
        let open_end = tidied.find('>').map(|p| p + 1).unwrap_or(0);
        let inner = tidied[open_end..]
            .strip_suffix("</svg>")
            .unwrap_or(&tidied[open_end..]);
        // The scale and offset are baked into every coordinate rather than
        // left as a wrapping `<g transform>`: crop_to_content, which runs on
        // this master again right after, reads path/rect/image coordinates
        // raw and does not follow a transform — a wrapped group would be
        // invisible to it and the master would crop to the picture's
        // original, unscaled extent.
        let wrapped = format!("<g>{}</g>", affine_transform(inner, sx, sy, tx, ty));
        out[item.master] = out[item.master].replacen(&item.tag, &wrapped, 1);
        drawn += 1;
    }
    let _ = std::fs::remove_dir_all(&dir);
    let whole = pictures_whole(found.len(), drawn, true, true);
    (out, whole)
}

/// Rewrite one numeric attribute by a linear map `v' = v*scale + shift`,
/// tolerating a trailing CSS unit like the `px` on libvisio/soffice's own
/// `font-size`. `None` when the tag has no such attribute.
fn map_attr(tag: &str, name: &str, scale: f64, shift: f64) -> Option<(String, String)> {
    let raw = attr(tag, name)?;
    let split = raw
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(raw.len());
    let (num, unit) = raw.split_at(split);
    let v: f64 = num.parse().ok()?;
    Some((raw.clone(), format!("{}{unit}", v * scale + shift)))
}

/// Bake `x' = x*sx + tx, y' = y*sy + ty` into every coordinate of a fragment
/// of already-converted SVG content: `<path d>`, and the point/size
/// attributes of `<rect>`, `<image>`, `<tspan>`, `<circle>` and `<ellipse>`.
/// Widths, radii and font sizes scale without translating. Written for
/// `resolve_embedded_metafiles`, which needs an embedded picture's geometry
/// already in the master's own coordinate space — see the note at its call
/// site for why a wrapping transform will not do.
type AttrScale = (&'static str, f64, f64);

fn affine_transform(svg: &str, sx: f64, sy: f64, tx: f64, ty: f64) -> String {
    let mut out = svg.to_string();
    for t in tags(svg, "path") {
        if let Some(d) = attr(t, "d") {
            let scaled = scale_path_d(&d, sx, sy, tx, ty);
            let fixed = t.replacen(&format!("d=\"{d}\""), &format!("d=\"{scaled}\""), 1);
            out = out.replace(t, &fixed);
        }
    }
    let by_tag: &[(&str, &[AttrScale])] = &[
        (
            "rect",
            &[
                ("x", sx, tx),
                ("y", sy, ty),
                ("width", sx, 0.0),
                ("height", sy, 0.0),
            ],
        ),
        (
            "image",
            &[
                ("x", sx, tx),
                ("y", sy, ty),
                ("width", sx, 0.0),
                ("height", sy, 0.0),
            ],
        ),
        (
            "tspan",
            &[
                ("x", sx, tx),
                ("y", sy, ty),
                ("font-size", (sx + sy) / 2.0, 0.0),
                ("textLength", sx, 0.0),
            ],
        ),
        (
            "circle",
            &[("cx", sx, tx), ("cy", sy, ty), ("r", (sx + sy) / 2.0, 0.0)],
        ),
        (
            "ellipse",
            &[
                ("cx", sx, tx),
                ("cy", sy, ty),
                ("rx", sx, 0.0),
                ("ry", sy, 0.0),
            ],
        ),
    ];
    for (tagname, attrs) in by_tag {
        let snapshot = out.clone();
        for t in tags(&snapshot, tagname) {
            let mut fixed = t.to_string();
            for (name, scale, shift) in *attrs {
                if let Some((old, new)) = map_attr(t, name, *scale, *shift) {
                    fixed =
                        fixed.replace(&format!("{name}=\"{old}\""), &format!("{name}=\"{new}\""));
                }
            }
            out = out.replace(t, &fixed);
        }
    }
    out
}

/// Rewrite a path's `d` attribute by the same linear map `affine_transform`
/// applies elsewhere: absolute coordinates get the full affine; a relative
/// command's deltas get only the scale, since a translate cancels out of
/// the difference between two already-translated points. The tokeniser and
/// command table are `path_points`'s, copied rather than shared, because the
/// two walk the same syntax for different reasons — one measures, one
/// rewrites — and a change to how one reads a command letter must change
/// the other identically.
fn scale_path_d(d: &str, sx: f64, sy: f64, tx: f64, ty: f64) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            tokens.push(ch.to_string());
        } else if ch.is_ascii_digit() || ch == '.' || ch == 'e' || ch == 'E' {
            cur.push(ch);
        } else if ch == '-' {
            if cur.ends_with('e') || cur.ends_with('E') || cur.is_empty() {
                cur.push(ch);
            } else {
                tokens.push(std::mem::take(&mut cur));
                cur.push(ch);
            }
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }

    let mut out = String::new();
    let mut i = 0usize;
    let mut cmd = ' ';
    let num = |i: &mut usize, tokens: &[String]| -> f64 {
        let v = tokens.get(*i).and_then(|t| t.parse().ok()).unwrap_or(0.0);
        *i += 1;
        v
    };
    while i < tokens.len() {
        if tokens[i].len() == 1 && tokens[i].chars().next().unwrap().is_ascii_alphabetic() {
            cmd = tokens[i].chars().next().unwrap();
            out.push(cmd);
            i += 1;
        }
        let rel = cmd.is_ascii_lowercase() && cmd != 'z';
        let (ox, oy) = if rel { (0.0, 0.0) } else { (tx, ty) };
        match cmd.to_ascii_uppercase() {
            'M' | 'L' | 'T' => {
                let x = num(&mut i, &tokens) * sx + ox;
                let y = num(&mut i, &tokens) * sy + oy;
                out.push_str(&format!(" {x} {y}"));
            }
            'H' => {
                let x = num(&mut i, &tokens) * sx + ox;
                out.push_str(&format!(" {x}"));
            }
            'V' => {
                let y = num(&mut i, &tokens) * sy + oy;
                out.push_str(&format!(" {y}"));
            }
            'C' => {
                for _ in 0..3 {
                    let x = num(&mut i, &tokens) * sx + ox;
                    let y = num(&mut i, &tokens) * sy + oy;
                    out.push_str(&format!(" {x} {y}"));
                }
            }
            'S' | 'Q' => {
                for _ in 0..2 {
                    let x = num(&mut i, &tokens) * sx + ox;
                    let y = num(&mut i, &tokens) * sy + oy;
                    out.push_str(&format!(" {x} {y}"));
                }
            }
            'A' => {
                let rx = num(&mut i, &tokens) * sx;
                let ry = num(&mut i, &tokens) * sy;
                let rot = num(&mut i, &tokens);
                let large = num(&mut i, &tokens);
                let sweep = num(&mut i, &tokens);
                let x = num(&mut i, &tokens) * sx + ox;
                let y = num(&mut i, &tokens) * sy + oy;
                out.push_str(&format!(" {rx} {ry} {rot} {large} {sweep} {x} {y}"));
            }
            'Z' => {}
            _ => i += 1,
        }
        out.push(' ');
    }
    out
}

/// Whether `soffice` is runnable here.
///
/// A yes is remembered; a no is asked again the next time, so LibreOffice
/// installed since ("install LibreOffice and reload") is found without the
/// application being restarted. Asked by one thread at a time. This is the other half of the
/// race `convert_batch` already fixed. `soffice --version` is a soffice, and it
/// was starting against the *default* user profile, so three tests asking at
/// once on parallel threads fought over one lock — and a probe that loses that
/// fight reports LibreOffice as missing on a machine that has it. It gets its
/// own profile for the same reason the conversion does.
pub fn soffice_available() -> bool {
    static FOUND: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    // Held across the probe: those who ask at once get the one answer.
    let mut found = FOUND
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *found = remembering_a_yes(*found, || {
        let profile = unique_profile_dir();
        let _ = std::fs::create_dir_all(&profile);
        let ok = quiet_command(program("soffice"))
            .arg(profile_arg(&profile))
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let _ = std::fs::remove_dir_all(&profile);
        ok
    });
    *found
}

/// The answer to "is it there", where only a yes is kept: one already
/// found is not looked for again, and one not found is.
fn remembering_a_yes(found_before: bool, look: impl FnOnce() -> bool) -> bool {
    found_before || look()
}

/// The argument that hands soffice a profile of its own.
///
/// It takes a URL, not a path, and gets it wrong silently: a plain path is
/// accepted and ignored, which puts the process back on the shared profile with
/// nothing said.
fn profile_arg(profile: &Path) -> String {
    format!("-env:UserInstallation={}", file_url(profile))
}

/// A folder's address as a file URL: `file:///tmp/x` here, and on Windows
/// `file:///C:/Users/x`, where the drive is not a host and the separators
/// are not backslashes. A character a URL cannot hold as it is, a space in
/// a user's name for one, is written in its percent form.
fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut url = String::from("file://");
    if !text.starts_with('/') {
        // `C:/Users/...`: an empty host, then the drive.
        url.push('/');
    }
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => {
                url.push(byte as char)
            }
            other => url.push_str(&format!("%{other:02X}")),
        }
    }
    url
}

/// Convert a batch of EMF/WMF files to SVG in `out_dir`, one soffice call for
/// the lot. Returns the paths written. soffice exits non-zero when any single
/// file will not load, even with the rest converted fine, so the exit code is
/// not the verdict — a file with no output is the failure, and the caller
/// reports those by name. Only a soffice that cannot start at all is an error.
/// The argument list, with every file as an absolute path so that
/// none can begin with `-` and be read as an option. Absolute rather than a
/// `--` separator, because this LibreOffice could not be shown to honour one
/// and a flag that is not honoured is a file that is silently not converted.
pub fn soffice_args(profile: &Path, out_dir: &Path, files: &[PathBuf]) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = vec![
        profile_arg(profile).into(),
        "--headless".into(),
        "--convert-to".into(),
        "svg".into(),
        "--outdir".into(),
        out_dir.as_os_str().to_owned(),
    ];
    for f in files {
        let absolute = if f.is_absolute() {
            f.clone()
        } else {
            std::env::current_dir()
                .map(|d| d.join(f))
                .unwrap_or_else(|_| f.clone())
        };
        args.push(absolute.into_os_string());
    }
    args
}

pub fn convert_batch(files: &[PathBuf], out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    // Soffice serialises on a shared user profile, so two conversions
    // at once — cargo's parallel tests, or a user who already has LibreOffice
    // open — collided and one silently produced nothing. A private profile
    // per invocation removes the lock entirely.
    let profile = unique_profile_dir();
    let _ = std::fs::create_dir_all(&profile);
    let mut cmd = quiet_command(program("soffice"));
    cmd.args(soffice_args(&profile, out_dir, files));
    let result = cmd
        .output()
        .map_err(|e| format!("soffice failed to start: {e}"));
    let produced: Vec<PathBuf> = files
        .iter()
        .filter_map(|f| {
            let candidate = out_dir.join(f.file_stem()?).with_extension("svg");
            candidate.exists().then_some(candidate)
        })
        .collect();
    let _ = std::fs::remove_dir_all(&profile);
    let output = result?;

    // A batch that produced nothing is LibreOffice failing, not the
    // files being undrawable, and it has always been reported as the latter —
    // "could not draw it", once per file, with no cause. Whatever soffice said
    // was read and thrown away. It is the only witness there is, so it travels
    // with the failure.
    if produced.is_empty() && !files.is_empty() {
        let said = complaint(&output);
        return Err(match said {
            Some(said) => format!(
                "LibreOffice converted none of {}: {said}",
                counted(files.len(), "file", "files")
            ),
            None => format!(
                "LibreOffice converted none of {} and said nothing about why",
                counted(files.len(), "file", "files")
            ),
        });
    }
    Ok(produced)
}

/// What soffice complained about, short enough to put in front of a person.
///
/// It writes to both streams depending on what went wrong, and pads its output
/// with blank lines and a banner; what is wanted is the last thing it actually
/// said.
fn complaint(output: &std::process::Output) -> Option<String> {
    let mut said = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if said.is_empty() {
        said = String::from_utf8_lossy(&output.stdout).trim().to_string();
    }
    let last = said.lines().rev().find(|l| !l.trim().is_empty())?.trim();
    if last.is_empty() {
        return None;
    }
    Some(last.chars().take(300).collect())
}

/// A temp directory unique to this invocation of anything.
///
/// The profile has needed one; the *output* directory turned out
/// to need one for the same reason and did not have it.
pub fn unique_work_dir(prefix: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("{prefix}-{}-{}-{}", std::process::id(), n, nanos))
}

/// A temp directory unique to this invocation, for a soffice profile that no
/// other soffice shares. Process id plus a monotonic counter and the clock is
/// enough for the concurrency this sees.
fn unique_profile_dir() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "corelens-soffice-{}-{}-{}",
        std::process::id(),
        n,
        nanos
    ))
}

/// The full treatment for one LibreOffice-made SVG: cruft off, bitmaps made
/// legal, viewBox cropped to the drawing. `None` when there is nothing drawn.
pub fn tidy_converted(svg: &str) -> Option<String> {
    crop_to_content(&normalize_images(&strip_cruft(svg)))
}

#[cfg(test)]
mod tests {
    /// A file whose name begins with `-` reaches soffice as an
    /// absolute path, never as something that looks like an option.
    #[test]
    fn a_file_named_like_an_option_is_passed_as_an_absolute_path() {
        // A path that is absolute on *this* host — `/abs/x` is not one on
        // Windows, where the CI leg found the first version of this test
        // asserting a Unix shape.
        let already = std::env::temp_dir().join("--other.wmf");
        let out = std::env::temp_dir().join("out");
        let args = super::soffice_args(
            std::path::Path::new("profile"),
            &out,
            &["--odd.emf".into(), already.clone()],
        );
        let files: Vec<PathBuf> = args[6..].iter().map(PathBuf::from).collect();
        assert_eq!(files.len(), 2);
        assert!(files[0].is_absolute(), "{files:?}");
        assert!(files[0].ends_with("--odd.emf"), "{files:?}");
        assert_eq!(
            files[1], already,
            "an absolute path is passed through unchanged"
        );
        assert!(files.iter().all(|f| !f.to_string_lossy().starts_with('-')));
        let flags: Vec<String> = args[1..6]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            flags[..4],
            ["--headless", "--convert-to", "svg", "--outdir"]
        );
        assert_eq!(PathBuf::from(&flags[4]), out);
    }

    use super::*;

    /// A stencil's pictures are whole only when they would come out the
    /// same next time: none to draw, all drawn, or no LibreOffice to draw
    /// them. A LibreOffice that is installed but failed, did not answer or
    /// drew only some of them is not whole.
    #[test]
    fn pictures_are_whole_only_when_another_try_could_not_differ() {
        assert!(pictures_whole(0, 0, true, true));
        assert!(pictures_whole(0, 0, false, true));
        assert!(pictures_whole(3, 3, true, true));
        assert!(pictures_whole(3, 0, false, false), "no LibreOffice here");
        assert!(!pictures_whole(3, 0, true, true), "the batch failed");
        assert!(!pictures_whole(3, 2, true, true), "one left undrawn");
        assert!(
            !pictures_whole(3, 0, false, true),
            "installed, but it did not answer"
        );
    }

    /// (bug): three tests shelling out to LibreOffice at once.
    ///
    /// The conversion had been given a private profile; the *probe* had not,
    /// and `soffice --version` is a soffice. Eight threads asking at once is
    /// the shape `cargo test --workspace` produces, and before the fix they
    /// could disagree — one gets the profile lock, the others are refused and
    /// report LibreOffice as absent, which then empties an icon library and
    /// fails an assertion about counting.
    ///
    /// The answer has to be the same for all of them whether soffice is
    /// installed here or not, so this runs everywhere rather than skipping.
    #[test]
    fn asking_whether_soffice_exists_from_many_threads_gives_one_answer() {
        let answers: Vec<bool> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8).map(|_| scope.spawn(soffice_available)).collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("thread"))
                .collect()
        });
        assert_eq!(answers.len(), 8);
        assert!(
            answers.iter().all(|&a| a == answers[0]),
            "the probe disagreed with itself across threads: {answers:?}",
        );
    }

    /// What a batch that converted nothing reports.
    ///
    /// It used to report nothing at all — `Ok(vec![])` — and the caller turned
    /// that into "could not draw it" once per file, which blames the file. The
    /// cause is LibreOffice's to explain, and this is the check that it is
    /// asked to.
    #[test]
    fn a_batch_that_converted_nothing_says_libreoffice_failed_not_the_files() {
        if !soffice_available() {
            eprintln!("skipping: soffice not installed here");
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        // A file that is not a drawing at all. soffice either refuses it or
        // writes nothing; either way no SVG appears.
        let junk = dir.path().join("not-a-drawing.emf");
        std::fs::write(&junk, b"this is not an enhanced metafile").expect("write");
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).expect("outdir");

        match convert_batch(&[junk], &out) {
            Ok(produced) => {
                // If this LibreOffice does draw something from it, the batch
                // did not fail and there is nothing to report.
                assert!(
                    !produced.is_empty(),
                    "an empty batch must not come back as success"
                );
            }
            Err(why) => {
                assert!(
                    why.contains("LibreOffice"),
                    "the failure must name who failed: {why}"
                );
                assert!(
                    !why.contains("could not draw it"),
                    "that blames the file: {why}"
                );
            }
        }
    }

    #[test]
    fn a_complaint_is_the_last_thing_soffice_actually_said() {
        let out = |err: &str, stdout: &str| std::process::Output {
            status: std::process::Command::new("true").status().expect("true"),
            stdout: stdout.as_bytes().to_vec(),
            stderr: err.as_bytes().to_vec(),
        };
        assert_eq!(
            complaint(&out("\nError: source file could not be loaded\n\n", "")).as_deref(),
            Some("Error: source file could not be loaded"),
        );
        // It uses whichever stream it felt like.
        assert_eq!(
            complaint(&out("", "convert failed")).as_deref(),
            Some("convert failed")
        );
        assert_eq!(complaint(&out("   \n\n", "  ")), None);
    }

    /// The actual cause — found while validating something else, and
    /// not a test artifact.
    ///
    /// `scan()` named its conversion directory by process id alone and removed
    /// it when it finished. Two scans at once therefore shared one directory,
    /// and whichever ended first deleted the other's converted files between
    /// the conversion and the read. In the app that is two library scans; in
    /// the suite it is two tests, which is why it only ever failed under a
    /// full parallel run.
    ///
    /// This is the shape of it, without needing LibreOffice: two directories
    /// handed out for the same purpose must not be the same directory, or one
    /// caller's cleanup destroys the other's work.
    #[test]
    fn two_conversions_at_once_do_not_share_a_working_directory() {
        let a = unique_work_dir("corelens-conv");
        let b = unique_work_dir("corelens-conv");
        assert_ne!(
            a, b,
            "two scans would share one directory and delete each other's output"
        );

        std::fs::create_dir_all(&a).expect("a");
        std::fs::create_dir_all(&b).expect("b");
        std::fs::write(a.join("icon.svg"), "<svg/>").expect("write");

        // What the loser of the race used to do to the winner.
        let _ = std::fs::remove_dir_all(&b);
        assert!(
            a.join("icon.svg").exists(),
            "one scan's cleanup removed another scan's converted file",
        );
        let _ = std::fs::remove_dir_all(&a);
    }

    /// And the same from several threads, which is how it actually happens.
    #[test]
    fn working_directories_are_distinct_across_threads() {
        let dirs: Vec<std::path::PathBuf> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..16)
                .map(|_| scope.spawn(|| unique_work_dir("corelens-conv")))
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("thread"))
                .collect()
        });
        let mut unique = dirs.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            unique.len(),
            dirs.len(),
            "two threads were handed the same directory"
        );
    }

    #[test]
    fn every_soffice_gets_a_profile_of_its_own() {
        // Two invocations must not share a directory, or they share the lock
        // that was the whole problem.
        let (a, b) = (unique_profile_dir(), unique_profile_dir());
        assert_ne!(a, b);
        // And soffice wants a URL. A plain path is accepted and ignored, which
        // silently puts it back on the shared profile.
        let arg = profile_arg(&a);
        assert!(arg.starts_with("-env:UserInstallation=file:///"), "{arg}");
        // The folder's own name closes it, on a system of either separator.
        assert!(
            arg.ends_with(a.file_name().and_then(|n| n.to_str()).expect("a name")),
            "{arg}"
        );
        assert!(!arg.contains('\\'), "a URL has no backslash: {arg}");
    }

    #[test]
    fn a_converter_not_found_is_looked_for_again_and_one_found_is_not() {
        let looked = std::cell::Cell::new(0);
        let look = |there: bool| {
            let looked = &looked;
            move || {
                looked.set(looked.get() + 1);
                there
            }
        };
        // Not there, then installed: the second look finds it.
        let first = remembering_a_yes(false, look(false));
        let second = remembering_a_yes(first, look(true));
        assert!(!first && second);
        assert_eq!(looked.get(), 2, "a no is not remembered");
        // Found: not looked for again.
        assert!(remembering_a_yes(second, look(false)));
        assert_eq!(looked.get(), 2, "a yes is");
    }

    #[test]
    fn a_profile_folder_is_given_as_a_file_url_on_every_system() {
        assert_eq!(
            file_url(Path::new("/tmp/corelens-soffice-1-2-3")),
            "file:///tmp/corelens-soffice-1-2-3"
        );
        // Windows: the drive is not a host, and the separators are slashes.
        assert_eq!(
            file_url(Path::new(
                r"C:\Users\example\AppData\Local\Temp\corelens-soffice-1-2-3"
            )),
            "file:///C:/Users/example/AppData/Local/Temp/corelens-soffice-1-2-3"
        );
        // A space in a name is written in its percent form.
        assert_eq!(
            file_url(Path::new(r"C:\Users\Example User\Temp\x")),
            "file:///C:/Users/Example%20User/Temp/x"
        );
        assert_eq!(
            file_url(Path::new("/Users/Example User/x")),
            "file:///Users/Example%20User/x"
        );
    }

    /// (bug): found in the same investigation, against the
    /// same real master — a second, unrelated way to end up with an
    /// unclosed `<g>`. The "a `<g>` that only carried the page clip
    /// contributes nothing without it" simplification replaced
    /// `<g clip-path="...">...</g>` with `<g>...</g>`, correct for a normal
    /// tag — but for an already self-closing `<g clip-path="..."/>` (which
    /// soffice writes for a clip applied to an empty group), the same
    /// wholesale replacement produced a bare `<g>` with no body and no
    /// closing tag ever coming, since a self-closing tag never has one.
    #[test]
    fn a_self_closing_clip_group_is_not_reopened() {
        let svg = r#"<svg viewBox="0 0 100 100">
 <g clip-path="url(#clip_path_1)"/>
 <g clip-path="url(#p)">
  <path d="M0 0 L1 1 Z"/>
 </g>
</svg>"#;
        let out = strip_cruft(svg);
        let opens = tags(&out, "g")
            .iter()
            .filter(|t| !t.ends_with("/>"))
            .count();
        let closes = out.matches("</g>").count();
        assert_eq!(
            opens, closes,
            "unbalanced <g>: {opens} opens, {closes} closes in {out:?}"
        );
        assert!(out.contains("M0 0 L1 1"), "real content was lost: {out:?}");
    }

    /// (bug): found converting the operator's own Tripp Lite stencil
    /// — one of its 18 masters (an embedded EMF, converted through soffice
    /// the way the importer does it) came out with an unclosed `<g>`, which
    /// Inkscape reported as "Opening and ending tag mismatch: g ... and
    /// svg". Bisected by running `strip_cruft`/`normalize_images`/
    /// `crop_to_content` one at a time and counting open vs close `<g>`
    /// tags after each: balanced in, unbalanced straight out of
    /// `strip_cruft`.
    ///
    /// The cause: a self-closing `<defs class="TextShapeIndex"/>` — real
    /// soffice output, one `<defs>` per page whether it has content or not
    /// — is boilerplate, so the removal loop marks it for deletion and then
    /// searches for `</defs>` to know where the boilerplate ends. A
    /// self-closing tag has no such closing tag; the search finds the
    /// *next* `</defs>` in the document instead — the close of a whole
    /// unrelated later block — and deletes everything between them,
    /// swallowing real content and orphaning any `<g>` that opened inside
    /// the swallowed range but closed outside it.
    #[test]
    fn a_self_closing_defs_does_not_swallow_the_next_one() {
        let svg = r#"<svg viewBox="0 0 100 100">
 <defs class="ClipPathGroup"><clipPath id="p"><rect width="100" height="100"/></clipPath></defs>
 <defs class="TextShapeIndex"/>
 <g class="SlideGroup">
  <g>
   <defs class="EmbeddedBulletChars"><g id="bullet1"><path d="M0 0 L1 1 Z"/></g></defs>
   <g class="Page">
    <path d="M2 2 L3 3 Z"/>
   </g>
  </g>
 </g>
</svg>"#;
        let out = strip_cruft(svg);
        let opens = tags(&out, "g")
            .iter()
            .filter(|t| !t.ends_with("/>"))
            .count();
        let closes = out.matches("</g>").count();
        assert_eq!(
            opens, closes,
            "unbalanced <g>: {opens} opens, {closes} closes in {out:?}"
        );
        assert!(
            out.contains("class=\"Page\""),
            "real content was swallowed: {out:?}"
        );
        assert!(
            out.contains("M2 2 L3 3"),
            "real content was swallowed: {out:?}"
        );
    }

    const LO_STYLE_SVG: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "svg11.dtd">
<svg xmlns="http://www.w3.org/2000/svg" width="210mm" height="297mm" viewBox="0 0 21000 29700">
 <defs class="ClipPathGroup"><clipPath id="p"><rect x="0" y="0" width="21000" height="29700"/></clipPath></defs>
 <g clip-path="url(#p)">
  <g><path d="M 500,400 L 1500,400 L 1500,1200 L 500,1200 Z" fill="#049fd9"/></g>
  <g></g>
 </g>
</svg>"##;

    #[test]
    fn crops_the_page_down_to_the_artwork() {
        // Same fixture and numbers as the JS pipeline's test: a 1000x800 icon
        // on an A4 page must not render as a speck.
        let out = tidy_converted(LO_STYLE_SVG).unwrap();
        let vb = attr(&out[out.find("<svg").unwrap()..], "viewBox").unwrap();
        let n: Vec<f64> = vb.split(' ').map(|v| v.parse().unwrap()).collect();
        assert!((n[0] - 480.0).abs() < 1.0, "{vb}");
        assert!((n[2] - 1040.0).abs() < 1.0, "{vb}");
        assert!((n[3] - 840.0).abs() < 1.0, "{vb}");
        assert!(!out.contains("width=\"210mm\""));
        assert!(!out.contains("height=\"297mm\""));
        assert!(!out.contains("DOCTYPE"));
        assert!(!out.contains("ClipPathGroup"));
        assert!(!out.contains("clip-path="));
    }

    #[test]
    fn follows_relative_path_commands() {
        let svg = r#"<svg viewBox="0 0 21000 29700"><path d="m 100,100 l 50,0 l 0,50 z"/></svg>"#;
        let out = crop_to_content(svg).unwrap();
        let vb = attr(&out, "viewBox").unwrap();
        let n: Vec<f64> = vb.split(' ').map(|v| v.parse().unwrap()).collect();
        assert!(n[0] < 100.0, "{vb}");
        assert!(n[0] + n[2] > 150.0 && n[0] + n[2] < 200.0, "{vb}");
    }

    #[test]
    fn an_image_extent_widens_the_box() {
        let svg = r#"<svg viewBox="0 0 21000 29700"><path d="M 1000,1000 L 1010,1000 L 1010,1010 Z"/><image x="500" y="400" width="1600" height="700" xlink:href="data:image/png;base64,x"/></svg>"#;
        let out = crop_to_content(svg).unwrap();
        let vb = attr(&out, "viewBox").unwrap();
        let n: Vec<f64> = vb.split(' ').map(|v| v.parse().unwrap()).collect();
        assert!(n[0] <= 500.0, "{vb}");
        assert!(n[0] + n[2] >= 2100.0, "{vb}");
    }

    #[test]
    fn a_negative_height_image_becomes_legal_svg() {
        let svg = r#"<svg viewBox="0 0 21000 29700"><image x="10039" y="15301" width="903" height="-903" xlink:href="data:image/png;base64,x"/></svg>"#;
        let out = normalize_images(svg);
        assert!(out.contains("y=\"14398\""), "{out}");
        assert!(out.contains("height=\"903\""), "{out}");
        assert!(out.contains("matrix(1 0 0 -1 0 29699)"), "{out}");
    }

    #[test]
    fn visio_xhtml_splits_into_standalone_svgs() {
        // The shape of vss2xhtml/vsd2xhtml output, reduced: svg:-prefixed
        // elements, unprefixed attributes, one svg:svg per master or page.
        let xhtml = r#"<html xmlns:svg="http://www.w3.org/2000/svg"><body>
<svg:svg version="1.1" xmlns:svg="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
<svg:g><svg:path d="M0 0 L10 10"/></svg:g>
</svg:svg>
<svg:svg version="1.1" xmlns:svg="http://www.w3.org/2000/svg" viewBox="0 0 50 50">
<svg:rect x="1" y="1" width="10" height="10"/>
</svg:svg>
</body></html>"#;
        let svgs = split_visio_xhtml(xhtml);
        assert_eq!(svgs.len(), 2, "one SVG per master");
        assert!(
            svgs[0].starts_with("<svg "),
            "prefix must come off: {}",
            &svgs[0][..40]
        );
        assert!(
            svgs[0].contains(r#"xmlns="http://www.w3.org/2000/svg""#),
            "{}",
            svgs[0]
        );
        assert!(
            svgs[0].contains(r#"<path d="M0 0 L10 10"/>"#),
            "{}",
            svgs[0]
        );
        assert!(
            !svgs[0].contains("svg:"),
            "no prefixes may remain: {}",
            svgs[0]
        );
        assert!(svgs[1].contains("<rect"), "{}", svgs[1]);
    }

    #[test]
    fn the_right_tool_reads_each_visio_extension() {
        assert_eq!(visio_tool_for("vss"), Some("vss2xhtml"));
        assert_eq!(visio_tool_for("VSSX"), Some("vss2xhtml"));
        assert_eq!(visio_tool_for("vsd"), Some("vsd2xhtml"));
        assert_eq!(visio_tool_for("vsdx"), Some("vsd2xhtml"));
        assert_eq!(visio_tool_for("svg"), None);
    }

    #[test]
    fn a_converter_is_found_where_it_is_installed_when_it_is_not_found_by_name() {
        // A Mac opened from Finder: LibreOffice is in /Applications, and
        // nothing on PATH is called soffice.
        let home = Path::new("/Users/example");
        let mac = usual_places(System::Mac, "soffice", Some(home), &[]);
        assert_eq!(
            mac[0],
            Path::new("/Applications/LibreOffice.app/Contents/MacOS/soffice")
        );
        assert!(mac.contains(&PathBuf::from(
            "/Users/example/Applications/LibreOffice.app/Contents/MacOS/soffice"
        )));
        assert!(
            mac.contains(&PathBuf::from("/opt/homebrew/bin/soffice"))
                && mac.contains(&PathBuf::from("/usr/local/bin/soffice"))
        );
        let installed =
            |p: &Path| p == Path::new("/Applications/LibreOffice.app/Contents/MacOS/soffice");
        assert_eq!(
            choose_program("soffice", false, &mac, &installed),
            Path::new("/Applications/LibreOffice.app/Contents/MacOS/soffice")
        );
        // libvisio's tools come from Homebrew, in either of its homes.
        let visio = usual_places(System::Mac, "vss2xhtml", Some(home), &[]);
        assert_eq!(
            visio,
            [
                PathBuf::from("/opt/homebrew/bin/vss2xhtml"),
                PathBuf::from("/usr/local/bin/vss2xhtml")
            ]
        );
        assert_eq!(
            choose_program("vss2xhtml", false, &visio, &|p| p.starts_with("/usr/local")),
            Path::new("/usr/local/bin/vss2xhtml")
        );
        // Windows: under Program Files, which its installer does not add to PATH.
        let folders = [
            PathBuf::from("C:/Program Files"),
            PathBuf::from("C:/Program Files (x86)"),
        ];
        let windows = usual_places(System::Windows, "soffice", None, &folders);
        assert_eq!(
            windows[0],
            Path::new("C:/Program Files")
                .join("LibreOffice")
                .join("program")
                .join("soffice.exe")
        );
        assert_eq!(windows.len(), 2);
        assert!(
            usual_places(System::Windows, "vss2xhtml", None, &folders).is_empty(),
            "not offered for Windows: no place to look"
        );
        // Elsewhere the name is all there is.
        assert!(usual_places(System::Other, "soffice", Some(home), &folders).is_empty());
    }

    #[test]
    fn a_converter_found_by_name_is_started_by_name_and_one_found_nowhere_is_named_as_missing() {
        let places = [PathBuf::from("/opt/homebrew/bin/soffice")];
        assert_eq!(
            choose_program("soffice", true, &places, &|_| true),
            Path::new("soffice"),
            "PATH has it: the system's own choice stands"
        );
        assert_eq!(
            choose_program("soffice", false, &places, &|_| false),
            Path::new("soffice"),
            "nowhere: started by name, so the failure names it"
        );
        assert_eq!(
            choose_program("soffice", false, &[], &|_| true),
            Path::new("soffice")
        );
    }

    #[test]
    fn a_missing_converter_is_explained_for_the_system_it_is_missing_on() {
        assert_eq!(
            libreoffice_advice(System::Other),
            Advice::InstallLibreofficeDraw
        );
        assert_eq!(libreoffice_advice(System::Mac), Advice::InstallLibreoffice);
        assert_eq!(
            libreoffice_advice(System::Windows),
            Advice::InstallLibreoffice
        );
        assert_eq!(libvisio_advice(System::Other), Advice::InstallLibvisioTools);
        assert_eq!(libvisio_advice(System::Mac), Advice::BrewLibvisio);
        // Windows carries its own: a missing one is a damaged install, and
        // nothing is to be fetched from elsewhere.
        assert_eq!(libvisio_advice(System::Windows), Advice::ReinstallCorelens);
    }

    /// On Windows libvisio's tools ship in the `visio` folder beside the
    /// executable, and that copy is the one started, ahead of anything on
    /// PATH; nothing ships beside it anywhere else, nor for another program.
    #[test]
    fn the_windows_converter_is_found_beside_the_executable() {
        let install = tempfile::tempdir().expect("tempdir");
        let exe_dir = install.path();
        let place =
            bundled_place(System::Windows, "vss2xhtml", Some(exe_dir)).expect("a place on Windows");
        assert_eq!(place, exe_dir.join("visio").join("vss2xhtml.exe"));
        assert_eq!(
            bundled_place(System::Windows, "vsd2xhtml", Some(exe_dir)),
            Some(exe_dir.join("visio").join("vsd2xhtml.exe"))
        );
        assert_eq!(
            bundled_place(System::Windows, "soffice", Some(exe_dir)),
            None,
            "LibreOffice is not shipped"
        );
        assert_eq!(bundled_place(System::Mac, "vss2xhtml", Some(exe_dir)), None);
        assert_eq!(
            bundled_place(System::Other, "vss2xhtml", Some(exe_dir)),
            None
        );
        assert_eq!(bundled_place(System::Windows, "vss2xhtml", None), None);
        // Laid as the installer lays it, the file is there to be started.
        std::fs::create_dir_all(place.parent().unwrap()).unwrap();
        std::fs::write(&place, b"MZ").unwrap();
        assert!(place.is_file());
    }

    /// Against a real drawing from libvisio's own test suite (MPL, committed
    /// as a fixture). Skips where libvisio-tools is not installed — the CI
    /// runners — the way the soffice-gated test does.
    #[test]
    fn a_real_visio_drawing_converts() {
        if !libvisio_available() {
            eprintln!("skipping: libvisio-tools not installed here");
            return;
        }
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/blue-box.vsdx");
        let svgs = convert_visio(&fixture).expect("convert").svgs;
        assert!(!svgs.is_empty());
        assert!(
            svgs[0].contains("<svg "),
            "{}",
            &svgs[0][..60.min(svgs[0].len())]
        );
        assert!(!svgs[0].contains("svg:"));
    }

    /// Soffice serialises on a shared user profile, so two
    /// conversions at once (cargo's parallel tests, or a user with
    /// LibreOffice already open) collided and one produced nothing. Each
    /// invocation must now carry its own profile. Skips without soffice.
    #[test]
    fn concurrent_conversions_do_not_collide() {
        if !soffice_available() {
            eprintln!("skipping: soffice not installed here");
            return;
        }
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/sample.emf");
        let dirs: Vec<tempfile::TempDir> = (0..4).map(|_| tempfile::tempdir().unwrap()).collect();
        let handles: Vec<_> = dirs
            .iter()
            .map(|d| {
                let out = d.path().to_path_buf();
                let fx = fixture.clone();
                std::thread::spawn(move || convert_batch(&[fx], &out).map(|v| v.len()))
            })
            .collect();
        for h in handles {
            let n = h.join().unwrap().expect("convert");
            assert_eq!(n, 1, "a concurrent conversion produced nothing");
        }
    }

    #[test]
    fn nothing_drawable_is_not_an_icon() {
        assert!(tidy_converted("<svg viewBox=\"0 0 10 10\"></svg>").is_none());
    }
}
