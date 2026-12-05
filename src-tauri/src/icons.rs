//! Local icon library.
//!
//! Corelens ships 26 self-drawn glyphs and no vendor artwork. This module lets
//! an operator point the app at a folder of their own icons — SVG, PNG or JPG,
//! a licensed vendor set, a corporate kit — which is indexed at runtime. The artwork is never
//! bundled into the binary and never committed to the repository.
//!
//! Two independent defences against a hostile SVG:
//!
//! 1. The frontend renders library icons through `<img src="data:image/svg+xml">`.
//!    A browser does not execute script in an SVG loaded as an image, so even a
//!    malicious file cannot run in the app's origin. This is the real barrier.
//! 2. `sanitise` below strips the obvious vectors anyway — script elements,
//!    event-handler attributes, and non-fragment hrefs — so the stored text is
//!    also clean. Defence in depth, not the only line.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// Refuse anything implausibly large for a glyph. 512 KB refused a
/// real multi-shape icon sheet (a whole pack exported as
/// one SVG file, not a single glyph) — this guards against a runaway or
/// corrupt file, not against how much legitimate artwork one icon carries.
const MAX_SVG_BYTES: u64 = 8 * 1024 * 1024;
/// Refuse a runaway directory.
const MAX_ICONS: usize = 2000;
/// A PNG or JPG icon is carried inside its SVG as base64, a third larger
/// again, and inlined into every device drawn with it: a picture past this
/// is a photograph, not an icon.
const MAX_RASTER_BYTES: u64 = 2 * 1024 * 1024;
/// The widest or tallest a PNG or JPG icon may say it is. Every place that
/// draws the icon (the palette, each device, the PDF) decodes it to its
/// full size in pixels, and a file of a few hundred kilobytes can declare
/// a picture that decodes to gigabytes: the size it declares is checked,
/// not only its bytes.
const MAX_RASTER_SIDE: u32 = 4096;

/// The kind of bitmap a file holds, read from its first bytes rather than
/// trusted from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Raster {
    Png,
    Jpeg,
}

impl Raster {
    fn mime(self) -> &'static str {
        match self {
            Raster::Png => "image/png",
            Raster::Jpeg => "image/jpeg",
        }
    }
}

/// A PNG's width and height, from its header.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

/// A JPEG's width and height, from its first start-of-frame segment.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        let marker = bytes[i + 1];
        // Fill bytes before a marker.
        if marker == 0xFF {
            i += 1;
            continue;
        }
        // Markers that stand alone, with no length after them.
        if (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 {
            return None;
        }
        // Every start of frame except the three markers in its range that
        // are something else (DHT, JPG, DAC).
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            if i + 9 > bytes.len() {
                return None;
            }
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            return (w > 0 && h > 0).then_some((w, h));
        }
        // The image data begins: no frame was declared before it.
        if marker == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// A PNG or JPG wrapped as an SVG holding the picture, at its own size, so
/// the palette, the canvas and every export take it exactly as they take a
/// drawn icon. The picture travels inside as a data URI, which an image
/// cannot use to reach anything.
fn raster_svg(bytes: &[u8]) -> Result<String, String> {
    use base64::Engine as _;
    let (kind, size) = if let Some(size) = png_size(bytes) {
        (Raster::Png, size)
    } else if let Some(size) = jpeg_size(bytes) {
        (Raster::Jpeg, size)
    } else {
        return Err("not a PNG or JPEG picture".to_string());
    };
    let (w, h) = size;
    if w > MAX_RASTER_SIDE || h > MAX_RASTER_SIDE {
        return Err(format!("{w} × {h} pixels, larger than {MAX_RASTER_SIDE} × {MAX_RASTER_SIDE} for an icon"));
    }
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}"><image width="{w}" height="{h}" preserveAspectRatio="xMidYMid meet" href="data:{};base64,{data}"/></svg>"#,
        kind.mime()
    ))
}

/// Gives every shape an id no other shape has.
///
/// A shape's id is its file's name, which is what a project remembers a
/// shape by. A library kept in a folder a vendor holds the same file name
/// in each (`Arista/switch.svg`, `Cisco/switch.svg`), and the palette finds
/// a shape by its id: every `switch` was the first one. Where a name is one
/// shape's alone it stays as it is; where several share it, each takes the
/// folder it is filed under in front of it, and a number after that if two
/// still agree.
fn own_ids(icons: &mut [IconEntry]) {
    let mut count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for icon in icons.iter() {
        *count.entry(icon.id.clone()).or_default() += 1;
    }
    let mut taken: std::collections::HashSet<String> = count.iter().filter(|(_, n)| **n == 1).map(|(id, _)| id.clone()).collect();
    for icon in icons.iter_mut().filter(|i| count.get(&i.id).copied().unwrap_or(0) > 1) {
        let folder: String = icon.category.split('/').map(|part| part.trim().replace(' ', "-")).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("/");
        let base = if folder.is_empty() { icon.id.clone() } else { format!("{folder}/{}", icon.id) };
        let mut id = base.clone();
        let mut n = 2;
        while !taken.insert(id.clone()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        icon.id = id;
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IconEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    /// Sanitised SVG source.
    pub svg: String,
    /// What the folder's `corelens-stencils.json` says this shape is, and
    /// under what licence. Absent when there is no manifest or it
    /// does not list this file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<crate::stencil_manifest::StencilMeta>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IconLibrary {
    pub dir: String,
    pub icons: Vec<IconEntry>,
    /// Files that were skipped, with the reason, so the UI can be honest
    /// instead of silently showing fewer icons than the folder contains.
    pub skipped: Vec<String>,
}

/// How deep to walk. A shape library is organised in folders by vendor and
/// family; it is not organised twenty levels deep, and a bound is what stops
/// a symlink loop or a home directory chosen by mistake from hanging the app.
const MAX_DEPTH: usize = 6;

/// Whether a file is a library's own paperwork rather than a shape.
fn is_paperwork(path: &Path, ext: &str) -> bool {
    // .html: the browsable contact sheet the import scripts write next to a
    // converted set — a way to eyeball what was converted, not a shape that
    // failed to load. (Vendor sets are no longer shipped.)
    if ["txt", "md", "json", "yml", "yaml", "toml", "html"].iter().any(|e| ext.eq_ignore_ascii_case(e))
    {
        return true;
    }
    path.file_name()
        .and_then(|f| f.to_str())
        .is_some_and(|f| f.starts_with('.'))
}

/// The palette group for a shape with no entry in `index.json`: the folder it
/// is in, relative to whichever of `roots` actually contains it. Nested
/// folders are joined so a set organised by vendor and family keeps both.
/// More than one root exists because a zip's contents are extracted
/// to a scratch directory, not the library folder itself, but the shapes
/// inside it should be grouped the same way a real subfolder would be —
/// by the zip's own name, then whatever was nested inside it.
fn folder_category(roots: &[&Path], path: &Path) -> String {
    let Some(parent) = path.parent() else {
        return "Custom".to_string();
    };
    let Some(rel) = roots.iter().find_map(|r| parent.strip_prefix(r).ok()) else {
        return "Custom".to_string();
    };
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .filter(|c| !c.is_empty())
        .map(humanise)
        .collect();
    if parts.is_empty() {
        "Custom".to_string()
    } else {
        parts.join(" / ")
    }
}

/// What a walk of the library folder found, sorted by what can be done
/// with it.
#[derive(Default)]
struct Found {
    svgs: Vec<PathBuf>,
    /// PNG and JPG pictures, each wrapped as an SVG holding it.
    rasters: Vec<PathBuf>,
    /// EMF and WMF — convertible here, through LibreOffice.
    convertible: Vec<PathBuf>,
    /// Visio files — stencils and drawings, read through libvisio.
    visio: Vec<PathBuf>,
    /// Lucidchart stencils, named so the report can be specific.
    lucid: Vec<PathBuf>,
    /// Zip archives — opened and read through like a folder.
    zips: Vec<PathBuf>,
    /// Everything else this cannot read directly (a .pptx and the like).
    other_formats: Vec<PathBuf>,
}

/// Every shape file under a folder, including its subfolders.
///
/// Flat-only was the bug behind "1 icon" on a library of a thousand: shape
/// sets arrive as folders of folders, and only the top level was read.
fn collect(dir: &Path, depth: usize, found: &mut Found, skip: &[String]) -> Result<(), String> {
    if depth > MAX_DEPTH || found.svgs.len() >= MAX_ICONS {
        return Ok(());
    }
    let listing = match std::fs::read_dir(dir) {
        Ok(l) => l,
        // A folder that cannot be read is not fatal at depth: the rest of the
        // library is still worth having.
        Err(_) if depth > 0 => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    for entry in listing.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            // A pack the operator removed. Skipped at the top level only: it
            // names a pack, not any folder that happens to share the name.
            if depth == 0
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| skip.iter().any(|s| s == n))
            {
                continue;
            }
            collect(&path, depth + 1, found, skip)?;
            continue;
        }
        match path.extension().and_then(|x| x.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("svg") => found.svgs.push(path),
            Some(ext)
                if ["png", "jpg", "jpeg"].iter().any(|e| ext.eq_ignore_ascii_case(e)) =>
            {
                found.rasters.push(path)
            }
            // An EMF is a shape, not a refusal. Converted below.
            Some(ext) if ext.eq_ignore_ascii_case("emf") || ext.eq_ignore_ascii_case("wmf") => {
                found.convertible.push(path)
            }
            // Visio stencils and drawings, old and new.
            Some(ext) if crate::shapeconv::visio_tool_for(ext).is_some() => {
                found.visio.push(path)
            }
            Some(ext) if ext.eq_ignore_ascii_case("lcsl") => found.lucid.push(path),
            // A My Shapes folder is full of these — opened and
            // walked like a folder, not refused.
            Some(ext) if ext.eq_ignore_ascii_case("zip") => found.zips.push(path),
            // A library's own paperwork — the name and category index, a
            // licence, a readme — is not a shape that failed to load, and
            // counting it as one made a perfectly good folder report a
            // problem it did not have.
            Some(ext) if is_paperwork(&path, ext) => {}
            // Anything else is a shape file this cannot read directly, such
            // as a .pptx. Counted so the interface can say so rather than
            // silently showing an almost empty library.
            Some(_) => found.other_formats.push(path),
            None => {}
        }
    }
    Ok(())
}

/// Extract every zip in `found.zips` into its own folder under `scratch`,
/// named after the zip the way a real subfolder would be, then walk what
/// came out through `collect` the same as anything else in the library
/// ("run scripts/import-shapes.mjs on them first" was the answer
/// even for a zip that held nothing but ordinary SVGs). A zip that will not
/// open, or an entry a path-traversal check refuses, is skipped by name
/// rather than silently dropped. Returns the scratch root so callers can
/// resolve categories against it alongside the library root.
fn expand_zips(root: &Path, found: &mut Found, skipped: &mut Vec<String>) -> Option<PathBuf> {
    let zips = std::mem::take(&mut found.zips);
    if zips.is_empty() {
        return None;
    }
    let scratch = std::env::temp_dir().join(format!("corelens-zip-{}", uuid::Uuid::new_v4()));
    for zip_path in &zips {
        let file_name = zip_path.file_name().and_then(|f| f.to_str()).unwrap_or("?").to_string();
        let file = match std::fs::File::open(zip_path) {
            Ok(f) => f,
            Err(e) => {
                skipped.push(format!("{file_name}: {e}"));
                continue;
            }
        };
        let mut archive = match zip::ZipArchive::new(file) {
            Ok(a) => a,
            Err(e) => {
                skipped.push(format!("{file_name}: {e}"));
                continue;
            }
        };
        // Extract to <scratch>/<the zip's own path relative to root, minus
        // ".zip"> — so a zip nested three folders deep keeps that context,
        // and folder_category sees it exactly as it would a real subfolder.
        let rel = zip_path.strip_prefix(root).unwrap_or(zip_path).with_extension("");
        let dest_root = scratch.join(&rel);
        let mut extracted_any = false;
        for i in 0..archive.len() {
            let Ok(mut entry) = archive.by_index(i) else { continue };
            if entry.is_dir() {
                continue;
            }
            // `enclosed_name` refuses anything with `..` or an absolute
            // path — a zip that tried to write outside its own folder.
            let Some(enclosed) = entry.enclosed_name() else { continue };
            let dest = dest_root.join(enclosed);
            if let Some(parent) = dest.parent() {
                if std::fs::create_dir_all(parent).is_err() {
                    continue;
                }
            }
            let mut buf = Vec::new();
            if std::io::Read::read_to_end(&mut entry, &mut buf).is_err() {
                continue;
            }
            if std::fs::write(&dest, &buf).is_ok() {
                extracted_any = true;
            }
        }
        if !extracted_any {
            skipped.push(format!("{file_name}: nothing in it could be extracted"));
        }
    }
    let _ = collect(&scratch, 0, found, &[]);
    Some(scratch)
}

/// The name an icon shows in the palette. The chain:
/// the index entry, else the de-slugified filename, else the raw
/// filename, and "Untitled" only when there is genuinely nothing to use.
fn display_name(given: &str, id: &str) -> String {
    let given = given.trim();
    if !given.is_empty() {
        return given.to_string();
    }
    let h = humanise(id);
    if !h.is_empty() {
        return h;
    }
    if !id.is_empty() {
        return id.to_string();
    }
    "Untitled".to_string()
}

/// Strip script, event handlers and external references.
///
/// Deliberately conservative: anything it is unsure about is removed. It works
/// on the raw text rather than a DOM because the output is never executed —
/// see the module note.
pub fn sanitise(input: &str) -> String {
    let mut s = strip_elements(input, "script");
    s = strip_elements(&s, "foreignObject");
    s = strip_attributes(&s);
    s
}

fn strip_elements(input: &str, tag: &str) -> String {
    // Both needles are lowercased because the haystack is. Without this only
    // all-lowercase tag names ever matched, which quietly excused the one tag
    // in the list that has a capital in it: `foreignObject` was searched for
    // as "<foreignObject" inside text that had already been lowercased, so it
    // was never found and everything it wrapped — an <iframe>, in the test
    // that caught this — was kept.
    let open = format!("<{}", tag.to_lowercase());
    let close = format!("</{}>", tag.to_lowercase());
    let lower = input.to_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while let Some(rel) = lower[i..].find(&open) {
        let start = i + rel;
        out.push_str(&input[i..start]);
        // Self-closing or paired?
        let after = &lower[start..];
        let end_of_open = after.find('>').map(|p| start + p + 1);
        let paired = after.find(&close).map(|p| start + p + close.len());
        i = match (end_of_open, paired) {
            (Some(eo), Some(p)) => {
                // If the open tag self-closes before the paired close, drop just it.
                if input[start..eo].trim_end().ends_with("/>") {
                    eo
                } else {
                    p
                }
            }
            (Some(eo), None) => eo,
            _ => input.len(),
        };
    }
    out.push_str(&input[i.min(input.len())..]);
    out
}

/// Remove `on*="..."` handlers and any href that is neither a local
/// `#fragment` nor an inline `data:image/...` — the two reference kinds that
/// cannot reach the network. Embedded bitmaps ride in as data URIs, and an
/// icon that arrives with its raster stripped out is the "scrambled object"
fn strip_attributes(input: &str) -> String {
    // Built as bytes and re-validated at the end: the first version pushed
    // each non-ASCII byte through `as char`, which re-encoded it — every
    // multi-byte glyph in an imported SVG came out as mojibake ("Décor" as
    // "DÃ©cor" in the palette).
    let mut out: Vec<u8> = Vec::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        // Find the start of an attribute name candidate.
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b':' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_' | b':'))
            {
                i += 1;
            }
            let name = &input[start..i];
            let local = name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase();

            // Look ahead for = "value"
            let mut j = i;
            while j < bytes.len() && (bytes[j] as char).is_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                let mut k = j + 1;
                while k < bytes.len() && (bytes[k] as char).is_whitespace() {
                    k += 1;
                }
                if k < bytes.len() && (bytes[k] == b'"' || bytes[k] == b'\'') {
                    let quote = bytes[k];
                    let vstart = k + 1;
                    let mut vend = vstart;
                    while vend < bytes.len() && bytes[vend] != quote {
                        vend += 1;
                    }
                    let value = &input[vstart..vend.min(input.len())];
                    let v = value.trim_start();
                    let drop = local.starts_with("on")
                        || (local == "href"
                            && !v.starts_with('#')
                            && !v.starts_with("data:image/"));
                    if drop {
                        i = (vend + 1).min(bytes.len());
                        continue; // emit nothing for this attribute
                    }
                    out.extend_from_slice(&bytes[start..(vend + 1).min(bytes.len())]);
                    i = (vend + 1).min(bytes.len());
                    continue;
                }
            }
            out.extend_from_slice(name.as_bytes());
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    // Only whole input slices and ASCII went in, so this cannot fail; the
    // fallback keeps a hostile edge case from panicking the scan.
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("icon")
        .to_string()
}

/// Title-case a slug for display when there is no index.json entry.
fn humanise(id: &str) -> String {
    id.split(['-', '_'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Index a directory of SVGs. Optional `index.json` supplies names/categories:
/// `{"icons":[{"id","name","category","file"}]}`. The app itself goes through
/// `scan_watched`, so it can be stopped; this is the tests' plain way in.
#[cfg(test)]
pub fn scan(dir: &str) -> Result<IconLibrary, String> {
    scan_excluding(dir, &[])
}

/// The same scan, without the packs the operator has removed.
///
/// Removing a pack has to work on an install whose files cannot be deleted —
/// an app under /Applications or Program Files is not writable by the person
/// running it — so what a pack *is* to the palette is decided here rather than
/// by whether its folder still exists.
pub fn scan_excluding(dir: &str, skip: &[String]) -> Result<IconLibrary, String> {
    scan_watched(dir, skip, &|_, _, _| {}, &|| false)
}

/// What a scan says as it goes: a phase, how many files are read, and how
/// many there are once that is known.
pub type ScanProgress<'a> = &'a (dyn Fn(&str, u64, Option<u64>) + Sync);

/// The same scan, reporting as it goes and stopping when asked.
///
/// Stopped means refused, not shortened: a palette drawn from half a folder
/// would look like the whole folder, so a stopped scan hands back an error
/// and the palette keeps what it had. Whatever was converted on the way is
/// cleaned up as it would have been.
pub fn scan_watched(
    dir: &str,
    skip: &[String],
    progress: ScanProgress<'_>,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Result<IconLibrary, String> {
    let root = PathBuf::from(dir);
    if !root.is_dir() {
        return Err(format!("{dir} is not a directory"));
    }

    let mut meta: std::collections::HashMap<String, (String, String)> = Default::default();
    if let Ok(text) = std::fs::read_to_string(root.join("index.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(list) = v.get("icons").and_then(|i| i.as_array()) {
                for e in list {
                    let file = e.get("file").and_then(|x| x.as_str()).unwrap_or_default();
                    let name = e.get("name").and_then(|x| x.as_str()).unwrap_or_default();
                    let cat = e.get("category").and_then(|x| x.as_str()).unwrap_or("Custom");
                    if !file.is_empty() {
                        meta.insert(file.to_string(), (name.to_string(), cat.to_string()));
                    }
                }
            }
        }
    }

    let mut icons = Vec::new();
    let mut skipped = Vec::new();
    // A manifest that is refused is reported and ignored — the shapes
    // still load, only undescribed.
    let manifest = match crate::stencil_manifest::load(&root) {
        Ok(m) => m.unwrap_or_default(),
        Err(e) => {
            skipped.push(e);
            Default::default()
        }
    };
    // The manifest's name and category win over index.json's; its description
    // travels with the icon.
    let describe = |file_name: &str, name: String, category: String| {
        let entry = manifest.get(file_name);
        (
            entry.and_then(|e| e.name.clone()).unwrap_or(name),
            entry.and_then(|e| e.category.clone()).unwrap_or(category),
            entry.map(|e| e.meta.clone()),
        )
    };
    let mut found = Found::default();
    progress("Listing files", 0, None);
    collect(&root, 0, &mut found, skip)?;
    // A zip is opened and walked like a folder, not refused —
    // whatever it holds joins the same svgs/convertible/visio/lucid lists a
    // real subfolder would have filled. Its contents categorise against
    // this scratch root, alongside the library root itself.
    let zip_root = expand_zips(&root, &mut found, &mut skipped);
    let roots: Vec<&Path> = std::iter::once(root.as_path()).chain(zip_root.as_deref()).collect();
    if !found.zips.is_empty() {
        skipped.push(format!(
            "{} zip archive(s) nested inside another zip were not opened",
            found.zips.len()
        ));
    }
    found.svgs.sort();
    found.rasters.sort();
    found.convertible.sort();
    // A folder of Visio stencils and PPTX decks found one loose SVG and
    // reported "1 icon", which reads as an empty library rather than as a
    // library of files this cannot open. Say what was there — by the
    // extensions actually seen, not a guess at what a My Shapes folder
    // usually holds (that guess once named `.vssx`, which this same
    // scan already reads, and `.zip`, which it now opens instead of
    // refusing).
    if !found.other_formats.is_empty() {
        let mut exts: Vec<String> = found
            .other_formats
            .iter()
            .filter_map(|p| p.extension().and_then(|e| e.to_str()))
            .map(|e| format!(".{}", e.to_lowercase()))
            .collect();
        exts.sort();
        exts.dedup();
        skipped.push(format!(
            "{} file(s) are in formats Corelens cannot read directly ({}) — run scripts/import-shapes.mjs on them first",
            found.other_formats.len(),
            exts.join(", ")
        ));
    }
    for path in &found.lucid {
        let n = path.file_name().and_then(|f| f.to_str()).unwrap_or("?");
        skipped.push(format!("{n}: a Lucidchart stencil — its converter is not built yet"));
    }
    let entries = std::mem::take(&mut found.svgs);
    // One count for the whole scan, so the header's "n of total" does not
    // start over at each kind of file.
    let total =
        (entries.len() + found.rasters.len() + found.visio.len() + found.convertible.len()) as u64;
    let mut read: u64 = 0;
    progress("Reading SVGs", read, Some(total));
    let mut halted = false;

    for path in entries {
        if stopped() {
            halted = true;
            break;
        }
        read += 1;
        progress("Reading SVGs", read, Some(total));
        if icons.len() >= MAX_ICONS {
            skipped.push(format!("stopped at {MAX_ICONS} icons"));
            break;
        }
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
        match std::fs::metadata(&path) {
            Ok(m) if m.len() > MAX_SVG_BYTES => {
                skipped.push(format!("{file_name}: larger than {} KB", MAX_SVG_BYTES / 1024));
                continue;
            }
            Err(e) => {
                skipped.push(format!("{file_name}: {e}"));
                continue;
            }
            _ => {}
        }
        let raw = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                skipped.push(format!("{file_name}: {e}"));
                continue;
            }
        };
        if !raw.to_lowercase().contains("<svg") {
            skipped.push(format!("{file_name}: not an SVG"));
            continue;
        }
        let id = stem(&path);
        let (name, category) = meta
            .get(&file_name)
            .cloned()
            // The folder a shape sits in is what it is: Fortinet, Nexus 9000,
            // Wireless. Calling a thousand icons "Custom" is a list nobody can
            // find anything in.
            .unwrap_or_else(|| (String::new(), folder_category(&roots, &path)));
        let (name, category, meta) = describe(&file_name, name, category);
        icons.push(IconEntry {
            name: display_name(&name, &id),
            id,
            category,
            svg: sanitise(&raw),
            meta,
        });
    }

    // A PNG or JPG — the form a vendor's icon download often comes in — is
    // wrapped as an SVG holding the picture, and from there on it is an
    // icon like any other.
    if !halted {
        for path in std::mem::take(&mut found.rasters) {
            if stopped() {
                halted = true;
                break;
            }
            read += 1;
            progress("Reading pictures", read, Some(total));
            if icons.len() >= MAX_ICONS {
                skipped.push(format!("stopped at {MAX_ICONS} icons"));
                break;
            }
            let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            match std::fs::metadata(&path) {
                Ok(m) if m.len() > MAX_RASTER_BYTES => {
                    skipped.push(format!("{file_name}: larger than {} KB", MAX_RASTER_BYTES / 1024));
                    continue;
                }
                Err(e) => {
                    skipped.push(format!("{file_name}: {e}"));
                    continue;
                }
                _ => {}
            }
            let svg = match std::fs::read(&path) {
                Ok(bytes) => match raster_svg(&bytes) {
                    Ok(svg) => svg,
                    Err(why) => {
                        skipped.push(format!("{file_name}: {why}"));
                        continue;
                    }
                },
                Err(e) => {
                    skipped.push(format!("{file_name}: {e}"));
                    continue;
                }
            };
            let id = stem(&path);
            let (name, category) = meta
                .get(&file_name)
                .cloned()
                .unwrap_or_else(|| (String::new(), folder_category(&roots, &path)));
            let (name, category, meta) = describe(&file_name, name, category);
            icons.push(IconEntry { name: display_name(&name, &id), id, category, svg, meta });
        }
    }

    // A Visio file — a My Shapes folder full of .vss and
    // .vssx, or a loose .vsd — converts through libvisio. A stencil's
    // masters each become their own icon; a drawing's pages likewise.
    if !halted && !found.visio.is_empty() {
        if !crate::shapeconv::libvisio_available() {
            skipped.push(format!(
                "{} Visio file(s) need libvisio's tools to convert — {}",
                found.visio.len(),
                crate::edition::converter_advice(crate::shapeconv::libvisio_advice(crate::shapeconv::System::this()))
            ));
        } else {
            found.visio.sort();
            'files: for src in &found.visio {
                if stopped() {
                    halted = true;
                    break;
                }
                let file_name =
                    src.file_name().and_then(|f| f.to_str()).unwrap_or("?").to_string();
                read += 1;
                progress(&format!("Converting {file_name}"), read, Some(total));
                let svgs = match crate::shapeconv::convert_visio(src) {
                    Ok(v) => v,
                    Err(e) => {
                        skipped.push(format!("{file_name}: {e}"));
                        continue;
                    }
                };
                let many = svgs.len() > 1;
                let base = stem(src);
                let (given_name, category, meta) =
                    describe(&file_name, String::new(), folder_category(&roots, src));
                // A manifest names the stencil; each master is numbered under it.
                let base_name = if given_name.is_empty() { display_name("", &base) } else { given_name };
                for (n, svg) in svgs.iter().enumerate() {
                    if icons.len() >= MAX_ICONS {
                        skipped.push(format!("stopped at {MAX_ICONS} icons"));
                        break 'files;
                    }
                    let Some(tidied) = crate::shapeconv::tidy_converted(svg) else {
                        // An empty master — stencils often carry one.
                        continue;
                    };
                    let id = if many { format!("{base}-{}", n + 1) } else { base.clone() };
                    let name = if many { format!("{base_name} {}", n + 1) } else { base_name.clone() };
                    icons.push(IconEntry {
                        id,
                        name,
                        category: category.clone(),
                        svg: sanitise(&tidied),
                        meta: meta.clone(),
                    });
                }
            }
        }
    }

    // EMF and WMF convert here rather than being refused with a
    // count. LibreOffice draws them; the tidy pass is the same one the PPTX
    // pipeline needed — crop the A4 page away, make the bitmaps legal.
    if !halted && !found.convertible.is_empty() {
        if !crate::shapeconv::soffice_available() {
            skipped.push(format!(
                "{} EMF/WMF file(s) need LibreOffice to convert — {}",
                found.convertible.len(),
                crate::edition::converter_advice(crate::shapeconv::libreoffice_advice(crate::shapeconv::System::this()))
            ));
        } else {
            // Unique per *invocation*, not per process. Named by pid
            // alone, two scans running at once shared one directory — and the
            // first to finish deleted it at the end, taking the other's
            // freshly converted SVGs with it between the conversion and the
            // read. LibreOffice said it had written the file and the file was
            // not there, which is exactly what the flake looked like.
            let work = crate::shapeconv::unique_work_dir("corelens-conv");
            let _ = std::fs::create_dir_all(&work);
            for batch in found.convertible.chunks(25) {
                if stopped() {
                    halted = true;
                    break;
                }
                if icons.len() >= MAX_ICONS {
                    skipped.push(format!("stopped at {MAX_ICONS} icons"));
                    break;
                }
                progress("Converting EMF/WMF", read, Some(total));
                read += batch.len() as u64;
                let produced = match crate::shapeconv::convert_batch(batch, &work) {
                    Ok(p) => p,
                    Err(e) => {
                        skipped.push(e);
                        continue;
                    }
                };
                for src in batch {
                    let file_name =
                        src.file_name().and_then(|f| f.to_str()).unwrap_or("?").to_string();
                    let out = work.join(src.file_stem().unwrap_or_default()).with_extension("svg");
                    if !produced.contains(&out) {
                        skipped.push(format!("{file_name}: LibreOffice could not draw it"));
                        continue;
                    }
                    let raw = match std::fs::read_to_string(&out) {
                        Ok(t) => t,
                        Err(e) => {
                            skipped.push(format!("{file_name}: {e}"));
                            continue;
                        }
                    };
                    let Some(tidied) = crate::shapeconv::tidy_converted(&raw) else {
                        skipped.push(format!("{file_name}: converted, but nothing was drawn"));
                        continue;
                    };
                    let id = stem(src);
                    let (name, category) = meta
                        .get(&file_name)
                        .cloned()
                        .unwrap_or_else(|| (String::new(), folder_category(&roots, src)));
                    let (name, category, meta) = describe(&file_name, name, category);
                    icons.push(IconEntry {
                        name: display_name(&name, &id),
                        id,
                        category,
                        svg: sanitise(&tidied),
                        meta,
                    });
                }
            }
            let _ = std::fs::remove_dir_all(&work);
        }
    }

    if let Some(scratch) = zip_root {
        let _ = std::fs::remove_dir_all(scratch);
    }
    if halted {
        return Err("The icon-library scan was stopped; the palette keeps what it had.".into());
    }
    own_ids(&mut icons);

    Ok(IconLibrary {
        dir: dir.to_string(),
        icons,
        skipped,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StencilPack {
    pub name: String,
}

/// The stencil packs bundled under the app's `stencils/` resource — each an
/// immediate subdirectory, the same unit once removed by hand for the
/// Tripp Lite pack. Lets a pack be removed from the app itself instead.
/// No bundled stencils in this build (dir missing) is an empty
/// list, not an error — the browser build has nothing here at all.
/// The packs still installed, without the ones the operator has removed.
pub fn list_packs_excluding(dir: &str, skip: &[String]) -> Result<Vec<StencilPack>, String> {
    let root = PathBuf::from(dir);
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut packs = Vec::new();
    for entry in std::fs::read_dir(&root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            if let Some(name) = entry.file_name().to_str() {
                if skip.iter().any(|s| s == name) {
                    continue;
                }
                packs.push(StencilPack { name: name.to_string() });
            }
        }
    }
    packs.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(packs)
}

/// What happened when a pack was removed.
///
/// Two outcomes, and the difference matters to what the operator is told: the
/// files were deleted and the space is back, or the pack is hidden and the
/// files are still there because the install is read-only. Saying "freed the
/// space it uses" in the second case would be a lie.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PackRemoval {
    pub deleted: bool,
    /// Why the files could not be deleted, when they could not.
    pub reason: Option<String>,
}

/// Removes one bundled stencil pack from disk — permanent, restored
/// only by reinstalling the app. `name` must be a single path segment naming
/// an existing immediate subdirectory of `dir`; a parent reference, a
/// separator, or an unknown name is refused rather than resolved, so this
/// can never be pointed outside the stencils folder.
pub fn remove_pack(dir: &str, name: &str) -> Result<PackRemoval, String> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return Err(format!("'{name}' is not a valid stencil pack name"));
    }
    let root = PathBuf::from(dir)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let target = root.join(name);
    // A name that is not there is still refused, so a typo cannot be recorded
    // as a removal. The caller knows which packs it has already removed and
    // does not ask again.
    let target = target
        .canonicalize()
        .map_err(|_| format!("'{name}' does not exist"))?;
    if !target.starts_with(&root) || !target.is_dir() {
        return Err(format!("'{name}' is not a stencil pack"));
    }
    match std::fs::remove_dir_all(&target) {
        Ok(()) => Ok(PackRemoval { deleted: true, reason: None }),
        // The install is read-only, which is the normal case rather than an
        // exotic one: an app in /Applications or under Program Files is not
        // writable by the person running it, and on macOS editing a signed
        // bundle would break its signature. Hiding the pack is still the right
        // outcome — it is what was asked for — so this reports what happened
        // instead of failing, and the caller says so rather than claiming
        // space was freed.
        Err(e) => Ok(PackRemoval { deleted: false, reason: Some(e.to_string()) }),
    }
}

#[cfg(test)]
mod pack_tests {
    use super::*;

    /// A scan says where it is, and a stopped one is refused rather
    /// than handed back short.
    #[test]
    fn a_scan_reports_as_it_goes_and_a_stopped_one_keeps_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["a.svg", "b.svg", "c.svg"] {
            std::fs::write(dir.path().join(name), "<svg xmlns='http://www.w3.org/2000/svg'><rect/></svg>").unwrap();
        }
        let root = dir.path().to_str().unwrap();
        let heard: std::sync::Mutex<Vec<(String, u64, Option<u64>)>> = Default::default();
        let whole = scan_watched(root, &[], &|phase, done, total| heard.lock().unwrap().push((phase.to_string(), done, total)), &|| false).unwrap();
        assert_eq!(whole.icons.len(), 3);
        let heard = heard.into_inner().unwrap();
        assert_eq!(heard[0], ("Listing files".to_string(), 0, None));
        assert_eq!(heard[1], ("Reading SVGs".to_string(), 0, Some(3)));
        assert_eq!(heard.last().unwrap(), &("Reading SVGs".to_string(), 3, Some(3)));

        // Stopped after the first file: an error, not a two-icon library.
        let seen = std::sync::atomic::AtomicUsize::new(0);
        let stopped = scan_watched(
            root,
            &[],
            &|_, _, _| {},
            &|| seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1,
        );
        assert!(stopped.unwrap_err().contains("stopped"));
    }

    #[test]
    fn a_removed_pack_is_gone_from_the_palette_even_when_its_files_remain() {
        // The case that made the button look broken: an app installed
        // read-only cannot delete its own resources, so what counts as removed
        // has to be a decision rather than a fact about the disk.
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("cisco")).unwrap();
        std::fs::create_dir(dir.path().join("tripp-lite")).unwrap();
        let root = dir.path().to_str().unwrap();
        let removed = vec!["tripp-lite".to_string()];
        assert_eq!(
            list_packs_excluding(root, &removed)
                .unwrap()
                .into_iter()
                .map(|p| p.name)
                .collect::<Vec<_>>(),
            vec!["cisco"],
        );
    }

    #[test]
    fn a_removed_packs_shapes_leave_the_library_with_it() {
        // Hiding the pack but still indexing its icons would take the pack out
        // of the list and leave every one of its shapes in the palette.
        let dir = tempfile::tempdir().expect("tempdir");
        for pack in ["cisco", "tripp-lite"] {
            std::fs::create_dir(dir.path().join(pack)).unwrap();
            std::fs::write(
                dir.path().join(pack).join("a.svg"),
                "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1 1'></svg>",
            )
            .unwrap();
        }
        let root = dir.path().to_str().unwrap();
        assert_eq!(scan(root).unwrap().icons.len(), 2, "precondition");
        let left = scan_excluding(root, &["tripp-lite".to_string()]).unwrap();
        assert_eq!(left.icons.len(), 1);
        assert!(left.icons.iter().all(|i| !i.id.contains("tripp")), "{:?}", left.icons);
    }

    #[test]
    fn a_deleted_pack_reports_that_the_space_came_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("cisco")).unwrap();
        // Removing a pack twice is the same shape as an install where the
        // files were never deletable: the second call finds nothing there.
        let root = dir.path().to_str().unwrap();
        assert!(remove_pack(root, "cisco").unwrap().deleted);
        // And a name that is not there is still refused, so a typo cannot be
        // recorded as a removed pack.
        assert!(remove_pack(root, "cisco").is_err());
    }

    #[test]
    fn lists_each_immediate_subdirectory_as_a_pack() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("cisco")).unwrap();
        std::fs::create_dir(dir.path().join("aruba")).unwrap();
        std::fs::write(dir.path().join("readme.txt"), "not a pack").unwrap();
        let packs = list_packs_excluding(dir.path().to_str().unwrap(), &[]).unwrap();
        assert_eq!(
            packs.into_iter().map(|p| p.name).collect::<Vec<_>>(),
            vec!["aruba", "cisco"],
        );
    }

    #[test]
    fn a_missing_stencils_dir_is_no_packs_not_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("does-not-exist");
        assert_eq!(list_packs_excluding(missing.to_str().unwrap(), &[]).unwrap(), vec![]);
    }

    #[test]
    fn removes_a_named_pack() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pack = dir.path().join("cisco");
        std::fs::create_dir(&pack).unwrap();
        std::fs::write(pack.join("router.svg"), "<svg/>").unwrap();
        remove_pack(dir.path().to_str().unwrap(), "cisco").unwrap();
        assert!(!pack.exists());
    }

    #[test]
    fn refuses_a_name_that_tries_to_leave_the_stencils_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        for bad in ["..", "../elsewhere", "a/b", "a\\b", ""] {
            let err = remove_pack(dir.path().to_str().unwrap(), bad).unwrap_err();
            assert!(!err.is_empty(), "expected an error for {bad:?}");
        }
    }

    #[test]
    fn refuses_a_name_that_is_not_an_existing_pack() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("notapack.txt"), "x").unwrap();
        assert!(remove_pack(dir.path().to_str().unwrap(), "notapack.txt").is_err());
        assert!(remove_pack(dir.path().to_str().unwrap(), "never-existed").is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_script_elements() {
        let s = sanitise(r#"<svg><script>alert(1)</script><path d="M0 0"/></svg>"#);
        assert!(!s.to_lowercase().contains("<script"));
        assert!(!s.contains("alert(1)"));
        assert!(s.contains("<path"), "vector content must survive: {s}");
    }

    #[test]
    fn strips_event_handlers() {
        let s = sanitise(r#"<svg><circle onload="steal()" onclick="x()" r="4"/></svg>"#);
        assert!(!s.contains("onload"), "{s}");
        assert!(!s.contains("onclick"), "{s}");
        assert!(s.contains("r=\"4\""), "harmless attributes must survive: {s}");
    }

    #[test]
    fn strips_external_href_but_keeps_fragments() {
        // r##..##: the body contains `"#`, which would close an r#".."# literal.
        let s = sanitise(
            r##"<svg><use href="https://evil.test/x.svg#a"/><use href="#local"/></svg>"##,
        );
        assert!(!s.contains("evil.test"), "{s}");
        assert!(s.contains("#local"), "internal references must survive: {s}");
    }

    /// The tag whose name is not all lowercase. There was no test for it, and
    /// it was the one the stripper silently ignored.
    #[test]
    fn strips_foreign_objects_whatever_their_casing() {
        for tag in ["foreignObject", "foreignobject", "FOREIGNOBJECT", "ForeignObject"] {
            let svg = format!(
                r#"<svg><{tag}><iframe src="http://evil.example"></iframe></{tag}><circle r="8"/></svg>"#
            );
            let s = sanitise(&svg).to_lowercase();
            assert!(!s.contains("foreignobject"), "{tag} survived: {s}");
            assert!(!s.contains("<iframe"), "an iframe survived inside {tag}: {s}");
            assert!(s.contains("<circle"), "the drawing must survive: {s}");
        }
    }

    /// Changed the spec here: an `<image>` used to be deleted
    /// wholesale, which blanked the artwork out of every icon that carries
    /// an embedded bitmap. Now the element stays and only a fetching href is
    /// removed — a data URI cannot reach the network.
    #[test]
    fn keeps_embedded_bitmaps_but_not_fetching_ones() {
        let s = sanitise(r#"<svg><image href="http://x/y.png" x="0"/><path d="M1 1"/></svg>"#);
        assert!(!s.contains("http://x"), "an external image href survived: {s}");
        assert!(s.contains("<path"), "{s}");

        let s = sanitise(r#"<svg><image href="data:image/png;base64,iVBOR" width="8"/></svg>"#);
        assert!(s.contains("data:image/png;base64,iVBOR"), "an inline bitmap was stripped: {s}");

        let s = sanitise(r#"<svg><image href="data:text/html,<script>x</script>" width="8"/></svg>"#);
        assert!(!s.contains("data:text"), "only image data URIs may stay: {s}");
    }

    #[test]
    fn leaves_clean_svg_essentially_intact() {
        let clean = r#"<svg viewBox="0 0 24 24"><path d="M2 2 L20 20" stroke="currentColor"/></svg>"#;
        let s = sanitise(clean);
        assert!(s.contains("viewBox"));
        assert!(s.contains("M2 2 L20 20"));
        assert!(s.contains("currentColor"));
    }

    /// A multi-element SVG must come through whole — sibling groups
    /// and paths intact, nested transforms kept as written, text unmangled.
    /// The palette renders the sanitised text verbatim, so anything sanitise
    /// bends here is what the operator sees scrambled on the canvas.
    #[test]
    fn a_multi_element_svg_survives_sanitising_whole() {
        let svg = r##"<svg viewBox="0 0 100 100">
  <g transform="translate(10,20)">
    <g transform="scale(2)"><path d="M0 0 L10 0" stroke="currentColor"/></g>
    <path d="M5 5 L5 15"/>
  </g>
  <path d="M50 50 L60 60"/>
  <text x="1" y="2">Décor — étage</text>
</svg>"##;
        let s = sanitise(svg);
        assert_eq!(s.matches("<path").count(), 3, "a sibling path was lost: {s}");
        assert_eq!(s.matches("transform=").count(), 2, "a transform was dropped: {s}");
        assert!(s.contains("translate(10,20)"), "{s}");
        assert!(s.contains("scale(2)"), "{s}");
        assert!(s.contains("Décor — étage"), "non-ASCII text was mangled: {s}");
    }

    #[test]
    fn humanises_slugs() {
        assert_eq!(humanise("asr-9000"), "Asr 9000");
        assert_eq!(humanise("l2_switch"), "L2 Switch");
    }

    #[test]
    fn scan_rejects_a_non_directory() {
        assert!(scan("/definitely/not/here").is_err());
    }

    /// `sanitise` being correct is worth nothing if `scan` forgets to call it.
    /// This walks a real folder, which is the path the app actually takes.
    #[test]
    fn a_scanned_folder_comes_back_sanitised_and_honest_about_what_it_skipped() {
        let dir = std::env::temp_dir().join(format!("corelens-icons-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(
            dir.join("hostile.svg"),
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" onload="steal()">
                 <script>fetch('http://evil.example')</script>
                 <image href="http://evil.example/t.png"/>
                 <foreignObject><iframe src="http://evil.example"></iframe></foreignObject>
                 <circle cx="12" cy="12" r="8"/>
               </svg>"#,
        )
        .unwrap();
        std::fs::write(dir.join("clean.svg"), r#"<svg viewBox="0 0 24 24"><path d="M0 0h24"/></svg>"#).unwrap();
        // Over MAX_SVG_BYTES, so it must be reported rather than silently dropped.
        std::fs::write(dir.join("huge.svg"), "x".repeat((MAX_SVG_BYTES + 1) as usize)).unwrap();
        // Not a candidate at all.
        std::fs::write(dir.join("notes.txt"), "not an icon").unwrap();
        std::fs::write(
            dir.join("index.json"),
            r#"{"icons":[{"file":"clean.svg","name":"Load balancer","category":"Data centre"}]}"#,
        )
        .unwrap();

        let lib = scan(dir.to_str().unwrap()).expect("the folder should scan");

        assert_eq!(lib.icons.len(), 2, "clean.svg and hostile.svg: {:?}", lib.icons);
        let hostile = lib.icons.iter().find(|i| i.id.contains("hostile")).expect("hostile.svg");
        let lower = hostile.svg.to_lowercase();
        for bad in ["<script", "onload", "<foreignobject", "<iframe", "evil.example"] {
            assert!(!lower.contains(bad), "{bad} survived scan: {}", hostile.svg);
        }
        assert!(hostile.svg.contains("<circle"), "the drawing must survive: {}", hostile.svg);

        // Names and categories come from index.json where it has an entry.
        let clean = lib.icons.iter().find(|i| i.id.contains("clean")).unwrap();
        assert_eq!(clean.name, "Load balancer");
        assert_eq!(clean.category, "Data centre");

        assert!(
            lib.skipped.iter().any(|s| s.contains("huge.svg")),
            "an oversized file must be reported, not silently dropped: {:?}",
            lib.skipped
        );
        assert!(
            !lib.skipped.iter().any(|s| s.contains("notes.txt")),
            "a non-SVG is not a skipped icon: {:?}",
            lib.skipped
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    /// "Unmaintained-Design-Icons_v2.0(2).svg" is a real file — a
    /// whole icon pack exported as one SVG, past the old
    /// 512 KB guard — refused with "larger than 512 KB" alongside files that
    /// really were runaway. The guard is meant to catch those, not to cap
    /// how much legitimate artwork one icon file may hold.
    #[test]
    fn a_large_but_legitimate_icon_sheet_still_loads() {
        let dir = std::env::temp_dir().join(format!("corelens-icons-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut body = String::new();
        for i in 0..11000 {
            body.push_str(&format!("<path id=\"icon-{i}\" d=\"M{i} {i} l10 0 l0 10 l-10 0 z\"/>"));
        }
        let svg =
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 6100 6100\">{body}</svg>");
        assert!(
            svg.len() as u64 > 512 * 1024,
            "fixture must exceed the old 512 KB cap: {} bytes",
            svg.len()
        );
        std::fs::write(dir.join("Unmaintained-Design-Icons_v2.0(2).svg"), &svg).unwrap();

        let lib = scan(dir.to_str().unwrap()).expect("the folder should scan");
        assert!(
            lib.icons.iter().any(|i| i.id.to_lowercase().contains("unmaintained")),
            "the icon sheet was refused: {:?}",
            lib.skipped
        );
        assert!(
            !lib.skipped.iter().any(|s| s.contains("larger than")),
            "still rejected for size: {:?}",
            lib.skipped
        );

        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod imported_library_tests {
    /// A folder produced by `scripts/shapes-from-pptx.mjs`, scanned the way
    /// the app scans one. Set CV_ICON_DIR to check a real import.
    #[test]
    fn an_imported_folder_scans() {
        let Ok(dir) = std::env::var("CV_ICON_DIR") else {
            return;
        };
        let lib = super::scan(&dir).expect("the folder should scan");
        println!(
            "scanned {} icons, {} skipped; first: {:?}",
            lib.icons.len(),
            lib.skipped.len(),
            lib.icons.first().map(|i| (&i.name, &i.category))
        );
        for s in lib.skipped.iter().take(5) {
            println!("  skipped: {s}");
        }
        assert!(!lib.icons.is_empty(), "nothing was indexed");
    }
}

#[cfg(test)]
mod folder_tests {
    use std::fs;

    fn write(path: &std::path::Path, body: &str) {
        fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        fs::write(path, body).expect("write");
    }

    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0h4v4z"/></svg>"#;

    fn library() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write(&root.join("loose.svg"), SVG);
        write(&root.join("Fortinet/fortigate.svg"), SVG);
        write(&root.join("Fortinet/fortiswitch.svg"), SVG);
        write(&root.join("Cisco/Nexus 9000/n9k-c93180.svg"), SVG);
        // The formats a real shape folder is actually full of.
        write(&root.join("Switches_Cisco_Nexus_9000.vss"), "binary-ish");
        write(&root.join("Deck.pptx"), "PK\u{3}\u{4}not-really-a-pptx");
        write(&root.join("Affinity-Native.lcsl"), "{}");
        dir
    }

    /// A PNG whose header says it is `w` by `h`: an invented picture, made
    /// here, carrying nothing but the header and an end marker.
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b.extend_from_slice(&[0, 0, 0, 0]);
        b.extend_from_slice(b"IEND");
        b
    }

    /// A JPEG whose frame says it is `w` by `h`, after an APP0 segment.
    fn jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16];
        b.extend_from_slice(b"JFIF\0");
        b.extend_from_slice(&[1, 1, 0, 0, 1, 0, 1, 0, 0]);
        b.extend_from_slice(&[0xFF, 0xC0, 0, 11, 8]);
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&[1, 1, 0x11, 0]);
        b.extend_from_slice(&[0xFF, 0xD9]);
        b
    }

    #[test]
    fn a_png_or_jpg_in_the_folder_is_an_icon() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::create_dir_all(root.join("Example Set")).unwrap();
        fs::write(root.join("Example Set/box-switch.png"), png(64, 48)).unwrap();
        fs::write(root.join("Example Set/round-router.JPG"), jpeg(40, 40)).unwrap();
        fs::write(root.join("not-a-picture.png"), "hello").unwrap();
        let lib = super::scan(root.to_str().expect("path")).expect("scan");
        let ids: Vec<&str> = lib.icons.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(lib.icons.len(), 2, "{ids:?} skipped {:?}", lib.skipped);

        let sw = lib.icons.iter().find(|i| i.id == "box-switch").expect("the PNG is an icon");
        assert_eq!(sw.category, "Example Set");
        assert_eq!(sw.name, "Box Switch");
        assert!(sw.svg.starts_with("<svg") && sw.svg.contains(r#"viewBox="0 0 64 48""#), "{}", sw.svg);
        assert!(sw.svg.contains("href=\"data:image/png;base64,iVBORw0KGgo"), "{}", sw.svg);
        let rt = lib.icons.iter().find(|i| i.id == "round-router").expect("the JPG is an icon");
        assert!(rt.svg.contains(r#"viewBox="0 0 40 40""#) && rt.svg.contains("data:image/jpeg;base64,/9j/"), "{}", rt.svg);

        // A file named .png that holds no picture is reported by name, and
        // none of the pictures is counted among the formats it cannot read.
        assert!(lib.skipped.iter().any(|s| s.contains("not-a-picture.png")), "{:?}", lib.skipped);
        assert!(!lib.skipped.iter().any(|s| s.contains("cannot read directly")), "{:?}", lib.skipped);
    }

    #[test]
    fn a_picture_too_large_for_an_icon_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut big = png(4000, 3000);
        big.resize(super::MAX_RASTER_BYTES as usize + 1, 0);
        fs::write(dir.path().join("photo.png"), big).unwrap();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert!(lib.icons.is_empty());
        assert!(lib.skipped.iter().any(|s| s.contains("photo.png") && s.contains("larger than")), "{:?}", lib.skipped);
    }

    /// A small file whose header declares a huge picture would be decoded
    /// to gigabytes of pixels by every place that draws the icon: refused by
    /// the size it declares, not only by its bytes.
    #[test]
    fn a_picture_whose_header_declares_a_huge_size_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("huge.png"), png(40000, 40000)).unwrap();
        fs::write(dir.path().join("wide.jpg"), jpeg(65535, 16)).unwrap();
        fs::write(dir.path().join("fine.png"), png(512, 512)).unwrap();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        let ids: Vec<&str> = lib.icons.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["fine"], "skipped {:?}", lib.skipped);
        for name in ["huge.png", "wide.jpg"] {
            assert!(lib.skipped.iter().any(|s| s.contains(name) && s.contains("pixels")), "{name}: {:?}", lib.skipped);
        }
    }

    #[test]
    fn a_pictures_size_is_read_from_its_header() {
        assert_eq!(super::png_size(&png(17, 9)), Some((17, 9)));
        assert_eq!(super::jpeg_size(&jpeg(320, 200)), Some((320, 200)));
        assert_eq!(super::png_size(b"not a png at all, not at all"), None);
        assert_eq!(super::jpeg_size(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]), None);
        assert_eq!(super::png_size(&png(0, 9)), None);
    }

    #[test]
    fn finds_shapes_in_subfolders() {
        // The bug behind "1 icon" on a library of a thousand: shape sets
        // arrive as folders of folders and only the top level was read.
        let dir = library();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert_eq!(lib.icons.len(), 4, "found {:?}", lib.icons.iter().map(|i| &i.id).collect::<Vec<_>>());
    }

    /// A shape is known to the palette by its id, and the id was the
    /// file's name alone. A library kept in a folder per vendor has a
    /// `switch.svg` in each: every one had the id `switch`, and dragging
    /// any of them put the first one's artwork on the diagram, with the
    /// first one's vendor and licence recorded on the device.
    #[test]
    fn two_shapes_with_one_file_name_are_two_shapes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let svg = |fill: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="{fill}"/></svg>"#);
        for (folder, fill) in [("Arista", "#111111"), ("Cisco", "#222222"), ("Cisco/Nexus", "#333333")] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
            std::fs::write(dir.path().join(folder).join("switch.svg"), svg(fill)).unwrap();
        }
        std::fs::write(dir.path().join("Arista").join("router.svg"), svg("#444444")).unwrap();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        let ids: std::collections::BTreeSet<&str> = lib.icons.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids.len(), lib.icons.len(), "every shape has an id of its own: {:?}", lib.icons.iter().map(|i| (&i.id, &i.category)).collect::<Vec<_>>());
        assert_eq!(lib.icons.len(), 4);
        // Each id finds its own artwork.
        let cisco = lib.icons.iter().find(|i| i.category == "Cisco" && i.svg.contains("#222222")).expect("Cisco's switch");
        assert_eq!(lib.icons.iter().filter(|i| i.id == cisco.id).count(), 1);
        // A name only one shape has stays as it was, and so does what a shape is called.
        assert!(ids.contains("router"));
        assert!(lib.icons.iter().filter(|i| i.svg.contains("rect")).all(|i| !i.name.contains('/')), "{:?}", lib.icons.iter().map(|i| &i.name).collect::<Vec<_>>());
    }

    #[test]
    fn names_the_group_after_the_folder() {
        // "Custom" for a thousand icons is a list nobody can find anything in.
        let dir = library();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        let of = |id: &str| {
            lib.icons.iter().find(|i| i.id == id).map(|i| i.category.clone()).unwrap_or_default()
        };
        assert_eq!(of("fortigate"), "Fortinet");
        assert_eq!(of("n9k-c93180"), "Cisco / Nexus 9000");
        assert_eq!(of("loose"), "Custom");
    }

    #[test]
    fn says_when_a_folder_is_full_of_things_it_cannot_read() {
        // Silently reporting one icon reads as an empty library rather than
        // as a library of stencils that need converting first.
        let dir = library();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert!(
            lib.skipped.iter().any(|s| s.contains("cannot read directly")),
            "skipped: {:?}",
            lib.skipped
        );
        // A Lucid stencil is named, not folded into a count.
        assert!(
            lib.skipped.iter().any(|s| s.contains("Affinity-Native.lcsl") && s.contains("Lucid")),
            "skipped: {:?}",
            lib.skipped
        );
    }

    /// An EMF routes to the converter instead of the refusal count —
    /// and when it cannot be converted, the report names the file or names
    /// the missing tool, never "N file(s) are not SVG".
    #[test]
    fn an_emf_is_routed_to_the_converter_not_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(&dir.path().join("router.emf"), "not really an emf");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert!(
            !lib.skipped.iter().any(|s| s.contains("cannot read directly")),
            "an EMF fell into the generic refusal: {:?}",
            lib.skipped
        );
        assert!(
            lib.skipped
                .iter()
                .any(|s| s.contains("router.emf") || s.contains("LibreOffice")),
            "a failed EMF must be reported by name or by missing tool: {:?}",
            lib.skipped
        );
    }

    /// Run against a real EMF from the Cisco deck (a committed
    /// fixture). Skips where LibreOffice is not installed — the
    /// CI runners — because the soffice-missing branch is covered above;
    /// this one proves an actual conversion lands in the palette as a real,
    /// cropped icon.
    #[test]
    fn a_real_emf_becomes_a_palette_icon() {
        if !crate::shapeconv::soffice_available() {
            eprintln!("skipping: soffice not installed here");
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/sample.emf");
        std::fs::copy(&fixture, dir.path().join("edge-router.emf")).expect("copy fixture");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert_eq!(lib.icons.len(), 1, "skipped: {:?}", lib.skipped);
        let icon = &lib.icons[0];
        assert_eq!(icon.name, "Edge Router", "named from the file: {}", icon.name);
        assert!(icon.svg.contains("viewBox"), "{}", &icon.svg[..icon.svg.len().min(200)]);
        // The crop must have replaced the A4 page: LibreOffice's page is
        // 21000x29700 hundredths of a millimetre, and an uncropped speck
        // would still carry it.
        let vb = icon.svg.split("viewBox=\"").nth(1).and_then(|r| r.split('"').next()).expect("vb");
        let n: Vec<f64> = vb.split(' ').filter_map(|v| v.parse().ok()).collect();
        assert!(n[2] < 21000.0 * 0.9, "not cropped: viewBox {vb}");
        assert!(icon.svg.contains("<path") || icon.svg.contains("<image"), "nothing drawn");
    }

    /// The repo's `stencils/` folder is still
    /// bundled as a resource, and it must carry no artwork — no vendor's icons,
    /// logos or stencil packs, in the repository or the installer. This scans
    /// that exact folder, so artwork reappearing fails CI rather than shipping.
    /// A manifest in the folder describes the shapes it lists, and a
    /// refused one is reported by name while the shapes still load.
    #[test]
    fn a_manifest_describes_its_shapes_and_a_bad_one_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><rect width="4" height="4"/></svg>"#;
        std::fs::write(dir.path().join("edge.svg"), svg).unwrap();
        std::fs::write(dir.path().join("other.svg"), svg).unwrap();
        std::fs::write(
            dir.path().join(crate::stencil_manifest::MANIFEST_FILE),
            r#"{"corelensStencils":1,"licence":"Drawn for the test","shapes":[
                {"file":"edge.svg","name":"Edge router","category":"Routing","class":"router","vendor":"Example Networks","ports":8,"portNaming":"Port {n}","rackUnits":1}
            ]}"#,
        )
        .unwrap();
        let lib = super::scan(dir.path().to_str().unwrap()).expect("scan");
        assert!(lib.skipped.is_empty(), "{:?}", lib.skipped);
        assert_eq!(lib.icons.len(), 2, "the manifest is paperwork, not a shape");
        let edge = lib.icons.iter().find(|i| i.id == "edge").expect("edge");
        assert_eq!(edge.name, "Edge router");
        assert_eq!(edge.category, "Routing");
        let meta = edge.meta.as_ref().expect("described");
        assert_eq!(meta.class.as_deref(), Some("router"));
        assert_eq!(meta.licence, "Drawn for the test");
        let json = serde_json::to_value(edge).unwrap();
        assert_eq!(json["meta"]["portNaming"], "Port {n}");
        let other = lib.icons.iter().find(|i| i.id == "other").expect("other");
        assert!(other.meta.is_none());
        assert!(serde_json::to_value(other).unwrap().get("meta").is_none());

        std::fs::write(
            dir.path().join(crate::stencil_manifest::MANIFEST_FILE),
            r#"{"corelensStencils":1,"licence":"x","shapes":[{"file":"edge.svg","class":"toaster"}]}"#,
        )
        .unwrap();
        let lib = super::scan(dir.path().to_str().unwrap()).expect("scan");
        assert_eq!(lib.icons.len(), 2, "a refused manifest still leaves the shapes");
        assert!(lib.icons.iter().all(|i| i.meta.is_none()));
        assert_eq!(lib.skipped.len(), 1, "{:?}", lib.skipped);
        assert!(lib.skipped[0].starts_with("corelens-stencils.json: shape 1 (edge.svg)"), "{:?}", lib.skipped);
        assert!(lib.skipped[0].contains("toaster"));
    }

    #[test]
    fn the_shipped_stencils_folder_carries_no_artwork() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../stencils");
        let lib = super::scan(dir.to_str().expect("path")).expect("scan");
        assert!(lib.icons.is_empty(), "shipped stencils carry artwork: {:?}",
            lib.icons.iter().map(|i| &i.id).collect::<Vec<_>>());
        assert!(lib.skipped.is_empty(), "shipped stencils carry unreadable files: {:?}", lib.skipped);
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .expect("the stencils folder exists in the repository, holding only its README")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(files, ["README.md"], "only the README belongs in stencils/");
    }

    /// A Visio drawing in the library folder becomes icons at
    /// scan time. Real file from libvisio's test suite; skips where the
    /// tools are missing (CI). A .vss stencil follows the identical path
    /// through vss2xhtml — verified separately against an operator stencil.
    #[test]
    fn a_visio_file_in_the_folder_becomes_icons() {
        if !crate::shapeconv::libvisio_available() {
            eprintln!("skipping: libvisio-tools not installed here");
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/blue-box.vsdx");
        std::fs::copy(&fixture, dir.path().join("blue-box.vsdx")).expect("copy");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert!(!lib.icons.is_empty(), "skipped: {:?}", lib.skipped);
        assert_eq!(lib.icons[0].name, "Blue Box");
        assert!(lib.icons[0].svg.contains("viewBox"));
        assert!(!lib.icons[0].svg.contains("svg:"));
    }

    /// A real `.vss` — a Tripp Lite SmartRack
    /// stencil out of a Windows My Shapes folder — becomes one palette icon
    /// per master, and each icon carries artwork a webview can actually
    /// draw. libvisio hands the masters back as embedded EMF, which no
    /// browser renders: an icon whose only picture is `data:image/emf` is a
    /// blank tile, which is what this stencil produced.
    ///
    /// The stencil is a vendor's artwork, so it is not committed:
    /// it is read from `CORELENS_VSS_FIXTURE` on the local
    /// machine, and the assertions below are about that exact file. It never
    /// ran in CI — CI has no libvisio — so moving it out costs no coverage.
    #[test]
    fn a_real_operator_stencil_becomes_drawable_icons() {
        if !crate::shapeconv::libvisio_available() {
            eprintln!("skipping: libvisio-tools not installed here");
            return;
        }
        let Some(fixture) = std::env::var_os("CORELENS_VSS_FIXTURE")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file())
        else {
            eprintln!(
                "skipping: set CORELENS_VSS_FIXTURE to a local tripp-lite-racks.vss \
                 (vendor stencils are not committed)"
            );
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::copy(&fixture, dir.path().join("Tripp Lite SmartRack Racks.vss"))
            .expect("copy");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert_eq!(lib.icons.len(), 18, "skipped: {:?}", lib.skipped);
        assert!(lib.icons[0].name.starts_with("Tripp Lite SmartRack Racks"));
        for icon in &lib.icons {
            let vb = icon
                .svg
                .find("viewBox=\"")
                .map(|p| &icon.svg[p + 9..])
                .and_then(|s| s.split('"').next())
                .unwrap_or_else(|| panic!("{} has no viewBox", icon.id));
            let nums: Vec<f64> = vb.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            assert_eq!(nums.len(), 4, "{}: malformed viewBox {vb:?}", icon.id);
            // Every master here is a rack, tall and narrow: a few hundred
            // units at most (the masters themselves declare 1-4 inches by
            // up to 11 inches). A viewBox in the thousands means the crop
            // ran on the picture's un-transformed source coordinates rather
            // than its coordinates in the master's own space.
            assert!(
                nums[2] < 1000.0 && nums[3] < 1000.0,
                "{}: viewBox {vb:?} is way past the master's own size — a splice left \
                 untransformed geometry behind for crop_to_content to measure",
                icon.id
            );
            assert!(
                !icon.svg.contains("data:image/emf") && !icon.svg.contains("data:image/wmf"),
                "{} is a blank tile: its artwork is still a metafile",
                icon.id
            );
        }
    }

    /// "can we find a way to import vss" arrived with a My Shapes
    /// folder pasted in the app's own output — a zip full of stencils,
    /// reported as one of "46 file(s) ... Corelens cannot read directly".
    /// It is opened and walked like a folder: an SVG inside becomes an icon,
    /// categorised under the zip's own name the way a real subfolder would
    /// be, and a `.vss` inside converts exactly as a loose one would.
    #[test]
    fn a_zip_of_stencils_is_read_through_like_a_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(&dir.path().join("Vendor/loose.svg"), SVG);
        let zip_bytes = {
            let mut buf = std::io::Cursor::new(Vec::new());
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Racks/switch.svg", opts).unwrap();
            std::io::Write::write_all(&mut zw, SVG.as_bytes()).unwrap();
            zw.finish().unwrap();
            buf.into_inner()
        };
        std::fs::write(dir.path().join("Vendor/Net Equip.zip"), &zip_bytes).unwrap();

        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        let icon = lib
            .icons
            .iter()
            .find(|i| i.id.contains("switch"))
            .unwrap_or_else(|| panic!("the zip's SVG never became an icon: {:?}", lib.skipped));
        assert_eq!(icon.category, "Vendor / Net Equip / Racks", "{:?}", icon.category);
        assert!(lib.icons.iter().any(|i| i.id.contains("loose")), "the real subfolder still scans");
    }

    /// A zip that will not open at all is reported by name, the same way a
    /// broken Visio file is — never folded into a generic count.
    #[test]
    fn a_broken_zip_is_reported_by_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(&dir.path().join("corrupt.zip"), "PK\u{3}\u{4}not really a zip");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert!(lib.icons.is_empty());
        assert!(
            lib.skipped.iter().any(|s| s.contains("corrupt.zip")),
            "skipped: {:?}",
            lib.skipped
        );
    }

    /// The refusal message once named `.vssx` and `.zip` as examples
    /// of what Corelens cannot read — both wrong, since `.vssx` has gone
    /// through the Visio route and `.zip` is opened by the test
    /// above. The message now names only extensions actually left over.
    #[test]
    fn the_refusal_message_never_names_a_format_it_actually_reads() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(&dir.path().join("stencil.vssx"), "binary-ish");
        write(&dir.path().join("Deck.pptx"), "not a real deck");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        let refusal = lib
            .skipped
            .iter()
            .find(|s| s.contains("cannot read directly"))
            .unwrap_or_else(|| panic!("no refusal message at all: {:?}", lib.skipped));
        assert!(refusal.contains(".pptx"), "{refusal}");
        assert!(!refusal.contains(".vssx"), "{refusal}");
        assert!(!refusal.contains(".zip"), "{refusal}");
    }

    /// A Visio file that cannot be read is reported by name (or by the
    /// missing tool), never folded into "N file(s) cannot be read".
    #[test]
    fn a_broken_visio_file_is_reported_by_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(&dir.path().join("corrupt.vss"), "not a stencil");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert!(lib.icons.is_empty());
        assert!(
            !lib.skipped.iter().any(|s| s.contains("cannot read directly")),
            "fell into the generic refusal: {:?}",
            lib.skipped
        );
        assert!(
            lib.skipped
                .iter()
                .any(|s| s.contains("corrupt.vss") || s.contains("libvisio's tools")),
            "skipped: {:?}",
            lib.skipped
        );
    }

    /// The naming chain — index entry, else de-slugified filename,
    /// else the filename itself. "Untitled" is the last resort, not the
    /// default.
    #[test]
    fn an_unnamed_import_is_named_after_its_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(&dir.path().join("asr-9000-edge.svg"), SVG);
        write(&dir.path().join("___.svg"), SVG);
        std::fs::write(
            dir.path().join("index.json"),
            r#"{"icons":[{"file":"asr-9000-edge.svg","name":"","category":"Routers"}]}"#,
        )
        .expect("write index");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        let named = lib.icons.iter().find(|i| i.id == "asr-9000-edge").expect("icon");
        // The index gave an empty name; the filename is better than blank.
        assert_eq!(named.name, "Asr 9000 Edge");
        let odd = lib.icons.iter().find(|i| i.id == "___").expect("icon");
        assert_eq!(odd.name, "___", "a filename with nothing to humanise stays itself");
        assert!(lib.icons.iter().all(|i| !i.name.is_empty()));
    }

    #[test]
    fn a_librarys_own_paperwork_is_not_a_failed_shape() {
        // A folder built by the fetch script carries index.json and a licence
        // file. Counting those as unreadable made a perfectly good library
        // report a problem it did not have.
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write(&root.join("router.svg"), SVG);
        write(&root.join("index.json"), "{}");
        write(&root.join("LICENCES.txt"), "MIT");
        let lib = super::scan(root.to_str().expect("path")).expect("scan");
        assert_eq!(lib.icons.len(), 1);
        assert!(lib.skipped.is_empty(), "skipped: {:?}", lib.skipped);
    }

    #[test]
    fn an_empty_folder_is_not_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert!(lib.icons.is_empty());
    }
}
