//! Local icon library.
//!
//! Corelens ships 26 self-drawn glyphs and no vendor artwork. This module lets
//! an operator point the app at a folder of their own SVGs — a licensed vendor
//! set, a corporate kit — which is indexed at runtime. The artwork is never
//! bundled into the binary and never committed to the repository. The folder
//! may also hold PNG, JPEG and GIF pictures, Visio stencils and drawings
//! (converted through libvisio's tools, which the Windows installer carries),
//! EMF and WMF (through LibreOffice), and zip files of any of these.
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
/// Refuse a runaway directory. A My Shapes folder of a hundred and forty
/// vendor stencils is several thousand masters, which is a library and
/// not a runaway.
pub(crate) const MAX_ICONS: usize = 12_000;
/// The most artwork the palette is handed at once. Stencils whose masters
/// carry pictures reach this before they reach the count.
pub(crate) const MAX_LIBRARY_BYTES: usize = 384 * 1024 * 1024;
/// The widest or tallest a PNG, JPEG or GIF icon may say it is. Every
/// place that draws the icon (the palette, each device, the PDF) decodes it
/// to its full size in pixels, and a file of a few hundred kilobytes can declare
/// a picture that decodes to gigabytes: the size it declares is checked,
/// not only its bytes.
const MAX_RASTER_SIDE: u32 = 4096;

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
    let mut taken: std::collections::HashSet<String> = count
        .iter()
        .filter(|(_, n)| **n == 1)
        .map(|(id, _)| id.clone())
        .collect();
    for icon in icons
        .iter_mut()
        .filter(|i| count.get(&i.id).copied().unwrap_or(0) > 1)
    {
        let folder: String = icon
            .category
            .split('/')
            .map(|part| part.trim().replace(' ', "-"))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        let base = if folder.is_empty() {
            icon.id.clone()
        } else {
            format!("{folder}/{}", icon.id)
        };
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
    /// instead of silently showing fewer icons than the folder contains:
    /// `problems` in a line of English each, for the log.
    pub skipped: Vec<String>,
    /// The same, named and with why, for the panel to word.
    pub problems: Vec<Problem>,
    /// What the scan has to say about the folder as a whole.
    pub notes: Vec<ScanNote>,
}

/// How deep to walk. A shape library is organised in folders by vendor and
/// family; it is not organised twenty levels deep, and a bound is what stops
/// a symlink loop or a home directory chosen by mistake from hanging the app.
const MAX_DEPTH: usize = 6;

/// What the scan has to say about the folder as a whole, beside the icons:
/// what it converted, what it opened, and what it could not use and why.
/// The page words each one (`iconLibrary.note.*` in the catalogue), so the
/// counts travel and the sentences do not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ScanNote {
    /// Visio stencils and drawings converted, and the icons they made.
    VisioConverted { files: usize, icons: usize },
    /// Zip archives opened, and the shape files found inside them.
    ZipsOpened { zips: usize, files: usize },
    /// Files in formats that are not shapes (a PDF, a deck, a spreadsheet,
    /// Illustrator or CorelDRAW artwork), by extension.
    NotShapes {
        files: usize,
        extensions: Vec<String>,
    },
    /// Lucidchart stencils, which have no converter yet.
    LucidStencils { files: usize },
    /// Files a converter that is not there would have read.
    ConverterMissing {
        converter: Converter,
        files: usize,
        advice: crate::shapeconv::Advice,
    },
    /// Icons from Visio stencils whose picture is a Windows metafile that
    /// only LibreOffice draws, where LibreOffice is not there.
    MetafilePictures {
        icons: usize,
        advice: crate::shapeconv::Advice,
    },
    /// Zip archives inside zip archives inside zip archives, not opened.
    NestedZips { zips: usize },
    /// The library stopped at this many icons.
    Limit { icons: usize },
}

/// The converters a library leans on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Converter {
    Libvisio,
    Libreoffice,
}

/// One file that did not become an icon, named, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// The file as the person knows it: its path in the folder, or the
    /// archive and the path inside it.
    pub file: String,
    pub why: Why,
    /// What the converter or the system said, where it said something.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Why a file did not become an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    TooLarge,
    NotAnSvg,
    NotAPicture,
    Unreadable,
    ConversionFailed,
    NothingDrawn,
    ArchiveUnreadable,
    ArchiveEntriesRefused,
    ArchiveTooLarge,
    ArchiveTooManyFiles,
    Manifest,
}

impl Problem {
    fn new(file: impl Into<String>, why: Why, detail: Option<String>) -> Problem {
        Problem {
            file: file.into(),
            why,
            detail,
        }
    }

    /// The same in a line of English, for the log and the tests.
    pub fn english(&self) -> String {
        let detail = self.detail.as_deref().unwrap_or("");
        let what = match self.why {
            Why::TooLarge => format!("larger than {detail}"),
            Why::NotAnSvg => "not an SVG".to_string(),
            Why::NotAPicture => "not a PNG, JPEG or GIF picture".to_string(),
            Why::NothingDrawn => "converted, but nothing was drawn".to_string(),
            Why::ArchiveEntriesRefused => {
                format!("{detail} entries naming a place outside the archive were refused")
            }
            Why::ArchiveTooLarge => {
                format!("holds more than {detail} unpacked; the rest was not read")
            }
            Why::ArchiveTooManyFiles => format!("holds more than {detail} files and was not read"),
            Why::Unreadable | Why::ConversionFailed | Why::ArchiveUnreadable | Why::Manifest => {
                detail.to_string()
            }
        };
        format!("{}: {what}", self.file)
    }
}

/// What a file is, by its extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Svg,
    /// A PNG, JPEG or GIF picture, drawn as an icon as it is.
    Picture,
    /// EMF and WMF, converted through LibreOffice.
    Metafile,
    /// Visio stencils and drawings, converted through libvisio.
    Visio,
    Lucid,
    Zip,
    /// A library's own paperwork: an index, a licence, a readme.
    Paperwork,
    /// Anything else, which this cannot read.
    Other,
}

fn kind_of(ext: &str) -> Kind {
    let is = |e: &str| ext.eq_ignore_ascii_case(e);
    if is("svg") {
        Kind::Svg
    } else if is("png") || is("jpg") || is("jpeg") || is("gif") {
        Kind::Picture
    } else if is("emf") || is("wmf") {
        Kind::Metafile
    } else if crate::shapeconv::visio_tool_for(ext).is_some() {
        Kind::Visio
    } else if is("lcsl") {
        Kind::Lucid
    } else if is("zip") {
        Kind::Zip
    } else if [
        "txt", "md", "json", "yml", "yaml", "toml", "html", "db", "ini",
    ]
    .iter()
    .any(|e| is(e))
    {
        // .html: the browsable contact sheet the import scripts write next
        // to a converted set. .db and .ini: Windows' thumbnail cache and
        // folder settings, which a folder copied off Windows carries.
        Kind::Paperwork
    } else {
        Kind::Other
    }
}

/// A file name that is the system's, not the library's: macOS's resource
/// forks and folder settings, and any other hidden file.
fn is_junk(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("Thumbs.db")
        || name.eq_ignore_ascii_case("desktop.ini")
}

/// The palette group for a shape with no entry in `index.json`: the folder it
/// is in, relative to the library folder. Nested folders are joined so a
/// set organised by vendor and family keeps both.
fn folder_category(root: &Path, path: &Path) -> String {
    let Some(parent) = path.parent() else {
        return "Custom".to_string();
    };
    let Ok(rel) = parent.strip_prefix(root) else {
        return "Custom".to_string();
    };
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .filter(|c| !c.is_empty())
        .map(humanise)
        .collect();
    category_of(&parts)
}

fn category_of(parts: &[String]) -> String {
    let parts: Vec<&String> = parts.iter().filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        "Custom".to_string()
    } else {
        parts
            .iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    }
}

/// One file to read, wherever it came from.
struct Item {
    /// Where its bytes are: in the library, or a scratch copy of an archive
    /// entry under a name this chose.
    path: PathBuf,
    /// Its own file name, which names and identifies the icon.
    name: String,
    /// How a problem with it is reported.
    label: String,
    /// The palette group, where it is not the folder the file sits in.
    category: Option<String>,
    /// In the library folder itself, where index.json and the manifest
    /// describe files by name.
    loose: bool,
}

impl Item {
    fn loose(root: &Path, path: PathBuf) -> Item {
        let name = path
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("?")
            .to_string();
        let label = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        Item {
            path,
            name,
            label,
            category: None,
            loose: true,
        }
    }

    fn category(&self, root: &Path) -> String {
        self.category
            .clone()
            .unwrap_or_else(|| folder_category(root, &self.path))
    }

    fn stem(&self) -> String {
        Path::new(&self.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("icon")
            .to_string()
    }
}

/// What a walk of the library folder found, sorted by what can be done
/// with it.
#[derive(Default)]
struct Found {
    svgs: Vec<Item>,
    pictures: Vec<Item>,
    /// EMF and WMF — convertible here, through LibreOffice.
    convertible: Vec<Item>,
    /// Visio files — stencils and drawings, read through libvisio.
    visio: Vec<Item>,
    /// Lucidchart stencils, counted so the report can be specific.
    lucid: usize,
    /// Zip archives — opened and read through like a folder.
    zips: Vec<PathBuf>,
    /// The extension of everything else this cannot read (a .pptx, a .pdf).
    other_formats: Vec<String>,
    zips_opened: usize,
    from_zips: usize,
    nested_zips: usize,
}

impl Found {
    fn push(&mut self, kind: Kind, item: Item, ext: &str) {
        match kind {
            Kind::Svg => self.svgs.push(item),
            Kind::Picture => self.pictures.push(item),
            Kind::Metafile => self.convertible.push(item),
            Kind::Visio => self.visio.push(item),
            Kind::Lucid => self.lucid += 1,
            Kind::Zip => self.zips.push(item.path),
            Kind::Paperwork => {}
            Kind::Other => self.other_formats.push(format!(".{}", ext.to_lowercase())),
        }
    }

    fn shapes(&self) -> usize {
        self.svgs.len() + self.pictures.len() + self.convertible.len() + self.visio.len()
    }
}

/// Every shape file under a folder, including its subfolders.
///
/// Flat-only was the bug behind "1 icon" on a library of a thousand: shape
/// sets arrive as folders of folders, and only the top level was read.
fn collect(
    root: &Path,
    dir: &Path,
    depth: usize,
    found: &mut Found,
    skip: &[String],
) -> Result<(), String> {
    if depth > MAX_DEPTH || found.shapes() >= MAX_ICONS {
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
            collect(root, &path, depth + 1, found, skip)?;
            continue;
        }
        let name = path.file_name().and_then(|f| f.to_str()).unwrap_or("");
        if is_junk(name) {
            continue;
        }
        // A library's own paperwork — the name and category index, a
        // licence, a readme — is not a shape that failed to load. Anything
        // this cannot read at all is counted by extension so the panel can
        // say what it was rather than silently showing an almost empty
        // library.
        if let Some(ext) = path
            .extension()
            .and_then(|x| x.to_str())
            .map(str::to_string)
        {
            found.push(kind_of(&ext), Item::loose(root, path), &ext);
        }
    }
    Ok(())
}

/// The bounds on what an archive may make the scan read: a zip is a file a
/// person was sent, and one built to unpack into far more than it holds, or
/// into a place outside itself, is refused rather than followed.
#[derive(Clone, Copy, Debug)]
struct ZipLimits {
    /// Entries in one archive; more and the archive is not read.
    max_files: usize,
    /// Unpacked bytes in one entry, whatever the entry says its size is.
    max_file_bytes: u64,
    /// Unpacked bytes across every archive in one scan.
    max_total_bytes: u64,
    /// Archives inside archives: the library's own is depth 0.
    max_depth: usize,
}

const ZIP_LIMITS: ZipLimits = ZipLimits {
    max_files: 20_000,
    max_file_bytes: 64 * 1024 * 1024,
    max_total_bytes: 1024 * 1024 * 1024,
    max_depth: 2,
};

/// A size as a person reads it.
fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes / (1024 * 1024))
}

struct Unzip<'a> {
    scratch: PathBuf,
    seq: usize,
    budget: u64,
    limits: ZipLimits,
    found: &'a mut Found,
    problems: &'a mut Vec<Problem>,
}

/// Open every zip in `found.zips` and add the shape files inside them to
/// what was found, as though they were files in a folder named after the
/// archive. Nothing is unpacked to a path read from the archive: each entry
/// this reads is read into memory, bounded, and written under a name this
/// chooses in a scratch folder of its own, which the scan removes. Returns
/// that folder.
fn expand_zips(
    root: &Path,
    found: &mut Found,
    problems: &mut Vec<Problem>,
    limits: ZipLimits,
) -> Option<PathBuf> {
    let zips = std::mem::take(&mut found.zips);
    if zips.is_empty() {
        return None;
    }
    let scratch = crate::shapeconv::unique_work_dir("corelens-zip");
    if let Err(e) = std::fs::create_dir_all(&scratch) {
        for zip in &zips {
            problems.push(Problem::new(
                Item::loose(root, zip.clone()).label,
                Why::ArchiveUnreadable,
                Some(e.to_string()),
            ));
        }
        return None;
    }
    let mut ctx = Unzip {
        scratch: scratch.clone(),
        seq: 0,
        budget: limits.max_total_bytes,
        limits,
        found,
        problems,
    };
    for zip in zips {
        let item = Item::loose(root, zip.clone());
        // Grouped as a real subfolder would be: the folders the archive is
        // in, then the archive's own name.
        let mut parts: Vec<String> = zip
            .parent()
            .and_then(|p| p.strip_prefix(root).ok())
            .map(|rel| {
                rel.components()
                    .filter_map(|c| c.as_os_str().to_str())
                    .map(humanise)
                    .collect()
            })
            .unwrap_or_default();
        parts.push(humanise(&item.stem()));
        match std::fs::File::open(&zip) {
            Ok(file) => read_zip(
                &mut ctx,
                std::io::BufReader::new(file),
                &item.label,
                &parts,
                0,
            ),
            Err(e) => ctx.problems.push(Problem::new(
                item.label,
                Why::ArchiveUnreadable,
                Some(e.to_string()),
            )),
        }
    }
    Some(scratch)
}

fn read_zip<R: std::io::Read + std::io::Seek>(
    ctx: &mut Unzip<'_>,
    reader: R,
    label: &str,
    parts: &[String],
    depth: usize,
) {
    let mut archive = match zip::ZipArchive::new(reader) {
        Ok(a) => a,
        Err(e) => {
            ctx.problems.push(Problem::new(
                label,
                Why::ArchiveUnreadable,
                Some(e.to_string()),
            ));
            return;
        }
    };
    if archive.len() > ctx.limits.max_files {
        ctx.problems.push(Problem::new(
            label,
            Why::ArchiveTooManyFiles,
            Some(ctx.limits.max_files.to_string()),
        ));
        return;
    }
    ctx.found.zips_opened += 1;
    let mut refused = 0usize;
    for i in 0..archive.len() {
        let mut entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(e) => {
                ctx.problems.push(Problem::new(
                    label,
                    Why::ArchiveUnreadable,
                    Some(e.to_string()),
                ));
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(raw) = entry.name().map(|n| n.into_owned()) else {
            refused += 1;
            continue;
        };
        let names: Vec<&str> = raw
            .split(['/', '\\'])
            .filter(|c| !c.is_empty() && *c != ".")
            .collect();
        // A name that climbs out of the archive or starts at a root or a
        // drive is never followed. Nothing here writes to a path made from
        // a name, so it could not land anywhere; it is refused all the same,
        // and said, since an archive that holds one was made to try.
        let escapes = raw.starts_with(['/', '\\'])
            || names.iter().any(|c| *c == ".." || c.contains(':'))
            || entry.enclosed_name().is_none();
        if escapes {
            refused += 1;
            continue;
        }
        let Some((file_name, folders)) = names.split_last() else {
            continue;
        };
        // macOS's resource forks ride along in a zip made on a Mac.
        if folders.iter().any(|f| f.eq_ignore_ascii_case("__MACOSX")) || is_junk(file_name) {
            continue;
        }
        let Some(ext) = Path::new(file_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        let kind = kind_of(&ext);
        match kind {
            Kind::Paperwork => continue,
            Kind::Lucid => {
                ctx.found.lucid += 1;
                continue;
            }
            Kind::Other => {
                ctx.found
                    .other_formats
                    .push(format!(".{}", ext.to_lowercase()));
                continue;
            }
            _ => {}
        }
        let inner = format!("{label} › {}", names.join("/"));
        let mut inner_parts: Vec<String> = parts.to_vec();
        inner_parts.extend(folders.iter().map(|f| humanise(f)));
        if kind == Kind::Zip && depth + 1 > ctx.limits.max_depth {
            ctx.found.nested_zips += 1;
            continue;
        }
        if entry.size() > ctx.limits.max_file_bytes {
            ctx.problems.push(Problem::new(
                inner,
                Why::TooLarge,
                Some(megabytes(ctx.limits.max_file_bytes)),
            ));
            continue;
        }
        if entry.size() > ctx.budget {
            ctx.problems.push(Problem::new(
                label,
                Why::ArchiveTooLarge,
                Some(megabytes(ctx.limits.max_total_bytes)),
            ));
            return;
        }
        // Read no further than the bound, whatever size the entry claimed:
        // the claim is the archive's, and a bomb lies about it.
        let mut bytes = Vec::new();
        let read = std::io::Read::read_to_end(
            &mut std::io::Read::take(&mut entry, ctx.limits.max_file_bytes + 1),
            &mut bytes,
        );
        if let Err(e) = read {
            ctx.problems
                .push(Problem::new(inner, Why::Unreadable, Some(e.to_string())));
            continue;
        }
        if bytes.len() as u64 > ctx.limits.max_file_bytes {
            ctx.problems.push(Problem::new(
                inner,
                Why::TooLarge,
                Some(megabytes(ctx.limits.max_file_bytes)),
            ));
            continue;
        }
        if bytes.len() as u64 > ctx.budget {
            ctx.problems.push(Problem::new(
                label,
                Why::ArchiveTooLarge,
                Some(megabytes(ctx.limits.max_total_bytes)),
            ));
            return;
        }
        ctx.budget -= bytes.len() as u64;
        drop(entry);
        if kind == Kind::Zip {
            inner_parts.push(humanise(
                Path::new(file_name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(""),
            ));
            read_zip(
                ctx,
                std::io::Cursor::new(bytes),
                &inner,
                &inner_parts,
                depth + 1,
            );
            continue;
        }
        ctx.seq += 1;
        // The name is this scan's: a number and the extension, which is
        // one of the few `kind_of` knows.
        let path = ctx
            .scratch
            .join(format!("z{}.{}", ctx.seq, ext.to_ascii_lowercase()));
        if let Err(e) = std::fs::write(&path, &bytes) {
            ctx.problems
                .push(Problem::new(inner, Why::Unreadable, Some(e.to_string())));
            continue;
        }
        ctx.found.from_zips += 1;
        let item = Item {
            path,
            name: file_name.to_string(),
            label: inner,
            category: Some(category_of(&inner_parts)),
            loose: false,
        };
        ctx.found.push(kind, item, &ext);
    }
    if refused > 0 {
        ctx.problems.push(Problem::new(
            label,
            Why::ArchiveEntriesRefused,
            Some(refused.to_string()),
        ));
    }
}

/// A picture as an icon: the picture itself, inside an SVG the size of it,
/// so it is drawn, exported and printed the way any other icon is.
#[cfg(test)]
fn picture_svg(bytes: &[u8]) -> Option<String> {
    picture_svg_checked(bytes).ok()
}

/// Why a file was not made into a picture icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PictureRefusal {
    /// Not a PNG, JPEG or GIF, or one whose header gives no size.
    NotAPicture,
    /// A picture whose header declares more pixels on a side than
    /// `MAX_RASTER_SIDE`, with the size it declares.
    TooManyPixels(u32, u32),
}

/// What kind of picture the bytes hold, read from its first bytes rather
/// than trusted from its name, and the size its header declares.
fn picture_kind(bytes: &[u8]) -> Option<(&'static str, (u32, u32))> {
    if let Some(size) = png_size(bytes) {
        Some(("image/png", size))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        let w = u16::from_le_bytes(bytes.get(6..8)?.try_into().ok()?) as u32;
        let h = u16::from_le_bytes(bytes.get(8..10)?.try_into().ok()?) as u32;
        (w > 0 && h > 0).then_some(("image/gif", (w, h)))
    } else {
        jpeg_size(bytes).map(|size| ("image/jpeg", size))
    }
}

/// The picture wrapped as an SVG at its own size, or why not. Every place
/// that draws an icon decodes its picture whole, so the size the header
/// declares is held to `MAX_RASTER_SIDE` before anything else is done.
/// The picture travels inside as a data URI, which an image cannot use to
/// reach anything.
fn picture_svg_checked(bytes: &[u8]) -> Result<String, PictureRefusal> {
    use base64::Engine as _;
    let (mime, (w, h)) = picture_kind(bytes).ok_or(PictureRefusal::NotAPicture)?;
    if w > MAX_RASTER_SIDE || h > MAX_RASTER_SIDE {
        return Err(PictureRefusal::TooManyPixels(w, h));
    }
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"0 0 {w} {h}\"><image width=\"{w}\" height=\"{h}\" xlink:href=\"data:{mime};base64,{data}\"/></svg>"
    ))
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
    scan_with(dir, skip, progress, stopped, &Converters::system(), None)
}

/// [`scan_watched`], keeping what each Visio, EMF and WMF file in the
/// folder converts to in `cache`, a folder of the data folder: the next
/// scan converts only the files that are new or changed, or all of them if
/// the converter changed.
pub fn scan_cached(
    dir: &str,
    skip: &[String],
    progress: ScanProgress<'_>,
    stopped: &(dyn Fn() -> bool + Sync),
    cache: &Path,
) -> Result<IconLibrary, String> {
    scan_with(
        dir,
        skip,
        progress,
        stopped,
        &Converters::system(),
        Some(cache),
    )
}

/// Converts the files given into the folder given, each as an SVG of the
/// same stem, and names the SVGs it wrote.
pub(crate) type ConvertMetafiles<'a> =
    dyn Fn(&[PathBuf], &Path) -> Result<Vec<PathBuf>, String> + 'a;

/// How a scan converts what is not already a picture: a Visio file through
/// libvisio, an EMF or WMF through LibreOffice. Whether each can, the
/// conversion, and who converts, which a kept conversion must match.
pub(crate) struct Converters<'a> {
    pub visio_available: &'a dyn Fn() -> bool,
    pub convert_visio: &'a dyn Fn(&Path) -> Result<crate::shapeconv::VisioDrawings, String>,
    pub metafiles_available: &'a dyn Fn() -> bool,
    pub convert_metafiles: &'a ConvertMetafiles<'a>,
    pub identity: &'a dyn Fn() -> String,
}

impl Converters<'static> {
    /// libvisio's tools and LibreOffice on this computer. The identity
    /// names this build and each of those programs, LibreOffice included,
    /// so it changes whenever what either kind of conversion gives could.
    fn system() -> Converters<'static> {
        Converters {
            visio_available: &crate::shapeconv::libvisio_available,
            convert_visio: &crate::shapeconv::convert_visio,
            metafiles_available: &crate::shapeconv::soffice_available,
            convert_metafiles: &crate::shapeconv::convert_batch,
            identity: &crate::shapeconv::visio_converter_identity,
        }
    }
}

pub(crate) fn scan_with(
    dir: &str,
    skip: &[String],
    progress: ScanProgress<'_>,
    stopped: &(dyn Fn() -> bool + Sync),
    conv: &Converters<'_>,
    cache: Option<&Path>,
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
                    let cat = e
                        .get("category")
                        .and_then(|x| x.as_str())
                        .unwrap_or("Custom");
                    if !file.is_empty() {
                        meta.insert(file.to_string(), (name.to_string(), cat.to_string()));
                    }
                }
            }
        }
    }

    let mut icons: Vec<IconEntry> = Vec::new();
    let mut problems: Vec<Problem> = Vec::new();
    let mut notes: Vec<ScanNote> = Vec::new();
    // A manifest that is refused is reported and ignored — the shapes
    // still load, only undescribed.
    let manifest = match crate::stencil_manifest::load(&root) {
        Ok(m) => m.unwrap_or_default(),
        Err(e) => {
            let prefix = format!("{}: ", crate::stencil_manifest::MANIFEST_FILE);
            let detail = e.strip_prefix(&prefix).unwrap_or(&e).to_string();
            problems.push(Problem::new(
                crate::stencil_manifest::MANIFEST_FILE,
                Why::Manifest,
                Some(detail),
            ));
            Default::default()
        }
    };
    // What a file is called and filed under: index.json's entry, then the
    // manifest's, which wins and brings a description. Both describe the
    // library folder's own files, by name; a file out of an archive is
    // named and filed by the archive.
    let describe = |item: &Item, fallback_name: String| {
        let category = item.category(&root);
        if !item.loose {
            return (fallback_name, category, None);
        }
        let (name, category) = meta
            .get(&item.name)
            .cloned()
            .unwrap_or((fallback_name, category));
        let entry = manifest.get(&item.name);
        (
            entry.and_then(|e| e.name.clone()).unwrap_or(name),
            entry.and_then(|e| e.category.clone()).unwrap_or(category),
            entry.map(|e| e.meta.clone()),
        )
    };
    let mut found = Found::default();
    progress("Listing files", 0, None);
    collect(&root, &root, 0, &mut found, skip)?;
    // A zip is opened and read through like a folder: a My Shapes folder
    // is full of vendor packs as they were downloaded.
    let zip_root = expand_zips(&root, &mut found, &mut problems, ZIP_LIMITS);
    if found.zips_opened > 0 {
        notes.push(ScanNote::ZipsOpened {
            zips: found.zips_opened,
            files: found.from_zips,
        });
    }
    if found.nested_zips > 0 {
        notes.push(ScanNote::NestedZips {
            zips: found.nested_zips,
        });
    }
    // A folder of decks and PDFs found one loose SVG and reported "1 icon",
    // which reads as an empty library rather than as a library of files
    // this cannot open. Say what was there, by the extensions actually
    // seen.
    if !found.other_formats.is_empty() {
        let mut extensions = found.other_formats.clone();
        extensions.sort();
        extensions.dedup();
        notes.push(ScanNote::NotShapes {
            files: found.other_formats.len(),
            extensions,
        });
    }
    if found.lucid > 0 {
        notes.push(ScanNote::LucidStencils { files: found.lucid });
    }
    for list in [
        &mut found.svgs,
        &mut found.pictures,
        &mut found.convertible,
        &mut found.visio,
    ] {
        list.sort_by(|a, b| a.label.cmp(&b.label));
    }

    // Where the library stops: a count, and the text the page is handed at
    // once, which a folder of stencils full of pictures reaches first.
    let mut held: usize = 0;
    let mut full = false;
    let room =
        |icons: &Vec<IconEntry>, held: usize| icons.len() < MAX_ICONS && held < MAX_LIBRARY_BYTES;

    // One count for the whole scan, so the header's "n of total" does not
    // start over at each kind of file.
    let total = (found.shapes()) as u64;
    let mut read: u64 = 0;
    progress("Reading SVGs", read, Some(total));
    let mut halted = false;

    for item in std::mem::take(&mut found.svgs) {
        if stopped() {
            halted = true;
            break;
        }
        read += 1;
        progress("Reading SVGs", read, Some(total));
        if !room(&icons, held) {
            full = true;
            break;
        }
        match std::fs::metadata(&item.path) {
            Ok(m) if m.len() > MAX_SVG_BYTES => {
                problems.push(Problem::new(
                    item.label,
                    Why::TooLarge,
                    Some(format!("{} KB", MAX_SVG_BYTES / 1024)),
                ));
                continue;
            }
            Err(e) => {
                problems.push(Problem::new(
                    item.label,
                    Why::Unreadable,
                    Some(e.to_string()),
                ));
                continue;
            }
            _ => {}
        }
        let raw = match std::fs::read_to_string(&item.path) {
            Ok(t) => t,
            Err(e) => {
                problems.push(Problem::new(
                    item.label,
                    Why::Unreadable,
                    Some(e.to_string()),
                ));
                continue;
            }
        };
        if !raw.to_lowercase().contains("<svg") {
            problems.push(Problem::new(item.label, Why::NotAnSvg, None));
            continue;
        }
        let id = item.stem();
        // The folder a shape sits in is what it is: Fortinet, Nexus 9000,
        // Wireless. Calling a thousand icons "Custom" is a list nobody can
        // find anything in.
        let (name, category, meta) = describe(&item, String::new());
        let svg = sanitise(&raw);
        held += svg.len();
        icons.push(IconEntry {
            name: display_name(&name, &id),
            id,
            category,
            svg,
            meta,
        });
    }

    // A picture is an icon as it is: a vendor's PNG set, or a photo of
    // the front of a box.
    for item in std::mem::take(&mut found.pictures) {
        if halted || full {
            break;
        }
        if stopped() {
            halted = true;
            break;
        }
        read += 1;
        progress("Reading pictures", read, Some(total));
        if !room(&icons, held) {
            full = true;
            break;
        }
        let bytes = match std::fs::metadata(&item.path) {
            Ok(m) if m.len() > MAX_SVG_BYTES => {
                problems.push(Problem::new(
                    item.label,
                    Why::TooLarge,
                    Some(format!("{} KB", MAX_SVG_BYTES / 1024)),
                ));
                continue;
            }
            Err(e) => {
                problems.push(Problem::new(
                    item.label,
                    Why::Unreadable,
                    Some(e.to_string()),
                ));
                continue;
            }
            _ => match std::fs::read(&item.path) {
                Ok(b) => b,
                Err(e) => {
                    problems.push(Problem::new(
                        item.label,
                        Why::Unreadable,
                        Some(e.to_string()),
                    ));
                    continue;
                }
            },
        };
        let svg = match picture_svg_checked(&bytes) {
            Ok(svg) => svg,
            Err(PictureRefusal::NotAPicture) => {
                problems.push(Problem::new(item.label, Why::NotAPicture, None));
                continue;
            }
            Err(PictureRefusal::TooManyPixels(w, h)) => {
                let detail = format!(
                    "{MAX_RASTER_SIDE} × {MAX_RASTER_SIDE} pixels (it says it is {w} × {h})"
                );
                problems.push(Problem::new(item.label, Why::TooLarge, Some(detail)));
                continue;
            }
        };
        let id = item.stem();
        let (name, category, meta) = describe(&item, String::new());
        held += svg.len();
        icons.push(IconEntry {
            name: display_name(&name, &id),
            id,
            category,
            svg,
            meta,
        });
    }

    // A Visio file — a My Shapes folder full of .vss and .vssx, or a loose
    // .vsd — converts through libvisio. A stencil's masters each become
    // their own icon; a drawing's pages likewise. A stencil that fails is
    // named with what the converter said, and the rest go on.
    let system = crate::shapeconv::System::this();
    // What a file in the folder itself converted to before is kept by its
    // path, size and modified time; one out of an archive has a path of
    // this scan's own and is converted every time. Opened on every scan
    // given a cache, so a file that is gone has its entry dropped even
    // when nothing is left to convert.
    let mut kept = cache.map(|dir| crate::stencil_cache::Cache::open(dir, (conv.identity)()));
    if !halted && !full && !found.visio.is_empty() {
        if !(conv.visio_available)() {
            notes.push(ScanNote::ConverterMissing {
                converter: Converter::Libvisio,
                files: found.visio.len(),
                advice: crate::shapeconv::libvisio_advice(system),
            });
        } else {
            let (mut converted, mut made, mut metafiles) = (0usize, 0usize, 0usize);
            'files: for item in std::mem::take(&mut found.visio) {
                if stopped() {
                    halted = true;
                    break;
                }
                read += 1;
                progress(&format!("Converting {}", item.name), read, Some(total));
                let stamp = if item.loose {
                    crate::stencil_cache::Stamp::of(&item.path)
                } else {
                    None
                };
                let earlier = match (kept.as_mut(), stamp) {
                    (Some(k), Some(st)) => k.get(&item.path, st),
                    _ => None,
                };
                let svgs = match earlier {
                    Some(v) => v,
                    None => {
                        match (conv.convert_visio)(&item.path) {
                            Ok(drawn) => {
                                // Kept as the file was before it was read: one
                                // that changed meanwhile is converted again,
                                // and so is one whose pictures did not all
                                // come out this time.
                                if let (Some(k), Some(st)) = (kept.as_mut(), stamp) {
                                    if drawn.whole
                                        && crate::stencil_cache::Stamp::of(&item.path) == Some(st)
                                    {
                                        k.put(&item.path, st, &drawn.svgs);
                                    } else {
                                        k.forget(&item.path);
                                    }
                                }
                                drawn.svgs
                            }
                            Err(e) => {
                                if let Some(k) = kept.as_mut() {
                                    k.forget(&item.path);
                                }
                                problems.push(Problem::new(
                                    item.label,
                                    Why::ConversionFailed,
                                    Some(e),
                                ));
                                continue;
                            }
                        }
                    }
                };
                converted += 1;
                let many = svgs.len() > 1;
                let base = item.stem();
                let (given_name, category, meta) = describe(&item, String::new());
                // A manifest names the stencil; each master is numbered under it.
                let base_name = if given_name.is_empty() {
                    display_name("", &base)
                } else {
                    given_name
                };
                for (n, svg) in svgs.iter().enumerate() {
                    if !room(&icons, held) {
                        full = true;
                        break 'files;
                    }
                    let Some(tidied) = crate::shapeconv::tidy_converted(svg) else {
                        // An empty master — stencils often carry one.
                        continue;
                    };
                    let svg = sanitise(&tidied);
                    if svg.contains("data:image/emf") || svg.contains("data:image/wmf") {
                        metafiles += 1;
                    }
                    held += svg.len();
                    made += 1;
                    icons.push(IconEntry {
                        id: if many {
                            format!("{base}-{}", n + 1)
                        } else {
                            base.clone()
                        },
                        name: if many {
                            format!("{base_name} {}", n + 1)
                        } else {
                            base_name.clone()
                        },
                        category: category.clone(),
                        svg,
                        meta: meta.clone(),
                    });
                }
            }
            if converted > 0 {
                notes.push(ScanNote::VisioConverted {
                    files: converted,
                    icons: made,
                });
            }
            // A master drawn as a Windows metafile is drawn by LibreOffice;
            // without it the icon is an empty tile, and saying so is the
            // difference between a library that looks broken and one that
            // says what would complete it.
            if metafiles > 0 && !crate::shapeconv::soffice_available() {
                notes.push(ScanNote::MetafilePictures {
                    icons: metafiles,
                    advice: crate::shapeconv::libreoffice_advice(system),
                });
            }
        }
    }

    // EMF and WMF convert here rather than being refused with a
    // count. LibreOffice draws them; the tidy pass is the same one the PPTX
    // pipeline needed — crop the A4 page away, make the bitmaps legal.
    if !halted && !full && !found.convertible.is_empty() {
        if !(conv.metafiles_available)() {
            notes.push(ScanNote::ConverterMissing {
                converter: Converter::Libreoffice,
                files: found.convertible.len(),
                advice: crate::shapeconv::libreoffice_advice(system),
            });
        } else {
            // Unique per *invocation*, not per process. Named by pid
            // alone, two scans running at once shared one directory — and the
            // first to finish deleted it at the end, taking the other's
            // freshly converted SVGs with it between the conversion and the
            // read. LibreOffice said it had written the file and the file was
            // not there, which is exactly what the flake looked like.
            let work = crate::shapeconv::unique_work_dir("corelens-conv");
            let _ = std::fs::create_dir_all(&work);
            let convertible = std::mem::take(&mut found.convertible);
            /// Where one file's drawing comes from this time.
            enum Source {
                /// What it converted to before, as it is now.
                Kept(String),
                /// Its copy under a name of this scan's own, and the file
                /// as it was before it was copied.
                Input(PathBuf, Option<crate::stencil_cache::Stamp>),
                /// It could not be copied; that is reported already.
                Unread,
            }
            for (b, batch) in convertible.chunks(25).enumerate() {
                if stopped() {
                    halted = true;
                    break;
                }
                if !room(&icons, held) {
                    full = true;
                    break;
                }
                progress("Converting EMF/WMF", read, Some(total));
                read += batch.len() as u64;
                // Each under a name of this scan's own: two folders may
                // each hold a router.emf, and a file out of an archive is
                // already a number.
                let mut sources = Vec::with_capacity(batch.len());
                for (i, item) in batch.iter().enumerate() {
                    let stamp = if item.loose {
                        crate::stencil_cache::Stamp::of(&item.path)
                    } else {
                        None
                    };
                    let earlier = match (kept.as_mut(), stamp) {
                        (Some(k), Some(st)) => k.get(&item.path, st),
                        _ => None,
                    };
                    if let Some([raw]) = earlier.as_deref() {
                        sources.push(Source::Kept(raw.clone()));
                        continue;
                    }
                    let ext = item
                        .path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("emf")
                        .to_ascii_lowercase();
                    let input = work.join(format!("in-{b}-{i}.{ext}"));
                    match std::fs::copy(&item.path, &input) {
                        Ok(_) => sources.push(Source::Input(input, stamp)),
                        Err(e) => {
                            problems.push(Problem::new(
                                item.label.clone(),
                                Why::Unreadable,
                                Some(e.to_string()),
                            ));
                            sources.push(Source::Unread);
                        }
                    }
                }
                let present: Vec<PathBuf> = sources
                    .iter()
                    .filter_map(|s| match s {
                        Source::Input(input, _) => Some(input.clone()),
                        _ => None,
                    })
                    .collect();
                // LibreOffice is started only for what was not kept.
                let (produced, failed) = if present.is_empty() {
                    (Vec::new(), None)
                } else {
                    match (conv.convert_metafiles)(&present, &work) {
                        Ok(p) => (p, None),
                        Err(e) => (Vec::new(), Some(e)),
                    }
                };
                for (item, source) in batch.iter().zip(sources) {
                    // The drawing, and the file as it was when it was
                    // converted now; None for one that was kept.
                    let (raw, now) = match source {
                        Source::Unread => continue,
                        Source::Kept(raw) => (raw, None),
                        Source::Input(input, stamp) => {
                            let outcome = if let Some(e) = &failed {
                                Err((Why::ConversionFailed, e.clone()))
                            } else {
                                let out = input.with_extension("svg");
                                if !produced.contains(&out) {
                                    Err((
                                        Why::ConversionFailed,
                                        "LibreOffice could not draw it".to_string(),
                                    ))
                                } else {
                                    std::fs::read_to_string(&out)
                                        .map_err(|e| (Why::Unreadable, e.to_string()))
                                }
                            };
                            match outcome {
                                Ok(raw) => (raw, Some(stamp)),
                                Err((why, detail)) => {
                                    if let Some(k) = kept.as_mut() {
                                        k.forget(&item.path);
                                    }
                                    problems.push(Problem::new(
                                        item.label.clone(),
                                        why,
                                        Some(detail),
                                    ));
                                    continue;
                                }
                            }
                        }
                    };
                    let Some(tidied) = crate::shapeconv::tidy_converted(&raw) else {
                        // Not kept: LibreOffice may draw it the next time.
                        if let (Some(k), Some(_)) = (kept.as_mut(), now) {
                            k.forget(&item.path);
                        }
                        problems.push(Problem::new(item.label.clone(), Why::NothingDrawn, None));
                        continue;
                    };
                    // Kept as the file was before it was copied: one that
                    // changed meanwhile is converted again.
                    if let (Some(k), Some(st)) = (kept.as_mut(), now) {
                        match st {
                            Some(st) if crate::stencil_cache::Stamp::of(&item.path) == Some(st) => {
                                k.put(&item.path, st, std::slice::from_ref(&raw))
                            }
                            _ => k.forget(&item.path),
                        }
                    }
                    let id = item.stem();
                    let (name, category, meta) = describe(item, String::new());
                    let svg = sanitise(&tidied);
                    held += svg.len();
                    icons.push(IconEntry {
                        name: display_name(&name, &id),
                        id,
                        category,
                        svg,
                        meta,
                    });
                }
            }
            let _ = std::fs::remove_dir_all(&work);
        }
    }
    if let Some(k) = kept {
        k.finish();
    }

    if let Some(scratch) = zip_root {
        let _ = std::fs::remove_dir_all(scratch);
    }
    if halted {
        return Err("The icon-library scan was stopped; the palette keeps what it had.".into());
    }
    if full {
        notes.push(ScanNote::Limit { icons: icons.len() });
    }
    own_ids(&mut icons);

    Ok(IconLibrary {
        dir: dir.to_string(),
        icons,
        skipped: problems.iter().map(Problem::english).collect(),
        problems,
        notes,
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
                packs.push(StencilPack {
                    name: name.to_string(),
                });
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
        Ok(()) => Ok(PackRemoval {
            deleted: true,
            reason: None,
        }),
        // The install is read-only, which is the normal case rather than an
        // exotic one: an app in /Applications or under Program Files is not
        // writable by the person running it, and on macOS editing a signed
        // bundle would break its signature. Hiding the pack is still the right
        // outcome — it is what was asked for — so this reports what happened
        // instead of failing, and the caller says so rather than claiming
        // space was freed.
        Err(e) => Ok(PackRemoval {
            deleted: false,
            reason: Some(e.to_string()),
        }),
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
            std::fs::write(
                dir.path().join(name),
                "<svg xmlns='http://www.w3.org/2000/svg'><rect/></svg>",
            )
            .unwrap();
        }
        let root = dir.path().to_str().unwrap();
        let heard: std::sync::Mutex<Vec<(String, u64, Option<u64>)>> = Default::default();
        let whole = scan_watched(
            root,
            &[],
            &|phase, done, total| heard.lock().unwrap().push((phase.to_string(), done, total)),
            &|| false,
        )
        .unwrap();
        assert_eq!(whole.icons.len(), 3);
        let heard = heard.into_inner().unwrap();
        assert_eq!(heard[0], ("Listing files".to_string(), 0, None));
        assert_eq!(heard[1], ("Reading SVGs".to_string(), 0, Some(3)));
        assert_eq!(
            heard.last().unwrap(),
            &("Reading SVGs".to_string(), 3, Some(3))
        );

        // Stopped after the first file: an error, not a two-icon library.
        let seen = std::sync::atomic::AtomicUsize::new(0);
        let stopped = scan_watched(root, &[], &|_, _, _| {}, &|| {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1
        });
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
        assert!(
            left.icons.iter().all(|i| !i.id.contains("tripp")),
            "{:?}",
            left.icons
        );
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
        assert_eq!(
            list_packs_excluding(missing.to_str().unwrap(), &[]).unwrap(),
            vec![]
        );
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
        assert!(
            s.contains("r=\"4\""),
            "harmless attributes must survive: {s}"
        );
    }

    #[test]
    fn strips_external_href_but_keeps_fragments() {
        // r##..##: the body contains `"#`, which would close an r#".."# literal.
        let s =
            sanitise(r##"<svg><use href="https://evil.test/x.svg#a"/><use href="#local"/></svg>"##);
        assert!(!s.contains("evil.test"), "{s}");
        assert!(
            s.contains("#local"),
            "internal references must survive: {s}"
        );
    }

    /// The tag whose name is not all lowercase. There was no test for it, and
    /// it was the one the stripper silently ignored.
    #[test]
    fn strips_foreign_objects_whatever_their_casing() {
        for tag in [
            "foreignObject",
            "foreignobject",
            "FOREIGNOBJECT",
            "ForeignObject",
        ] {
            let svg = format!(
                r#"<svg><{tag}><iframe src="http://evil.example"></iframe></{tag}><circle r="8"/></svg>"#
            );
            let s = sanitise(&svg).to_lowercase();
            assert!(!s.contains("foreignobject"), "{tag} survived: {s}");
            assert!(
                !s.contains("<iframe"),
                "an iframe survived inside {tag}: {s}"
            );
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
        assert!(
            !s.contains("http://x"),
            "an external image href survived: {s}"
        );
        assert!(s.contains("<path"), "{s}");

        let s = sanitise(r#"<svg><image href="data:image/png;base64,iVBOR" width="8"/></svg>"#);
        assert!(
            s.contains("data:image/png;base64,iVBOR"),
            "an inline bitmap was stripped: {s}"
        );

        let s =
            sanitise(r#"<svg><image href="data:text/html,<script>x</script>" width="8"/></svg>"#);
        assert!(
            !s.contains("data:text"),
            "only image data URIs may stay: {s}"
        );
    }

    #[test]
    fn leaves_clean_svg_essentially_intact() {
        let clean =
            r#"<svg viewBox="0 0 24 24"><path d="M2 2 L20 20" stroke="currentColor"/></svg>"#;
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
        assert_eq!(
            s.matches("<path").count(),
            3,
            "a sibling path was lost: {s}"
        );
        assert_eq!(
            s.matches("transform=").count(),
            2,
            "a transform was dropped: {s}"
        );
        assert!(s.contains("translate(10,20)"), "{s}");
        assert!(s.contains("scale(2)"), "{s}");
        assert!(
            s.contains("Décor — étage"),
            "non-ASCII text was mangled: {s}"
        );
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
        std::fs::write(
            dir.join("clean.svg"),
            r#"<svg viewBox="0 0 24 24"><path d="M0 0h24"/></svg>"#,
        )
        .unwrap();
        // Over MAX_SVG_BYTES, so it must be reported rather than silently dropped.
        std::fs::write(
            dir.join("huge.svg"),
            "x".repeat((MAX_SVG_BYTES + 1) as usize),
        )
        .unwrap();
        // Not a candidate at all.
        std::fs::write(dir.join("notes.txt"), "not an icon").unwrap();
        std::fs::write(
            dir.join("index.json"),
            r#"{"icons":[{"file":"clean.svg","name":"Load balancer","category":"Data centre"}]}"#,
        )
        .unwrap();

        let lib = scan(dir.to_str().unwrap()).expect("the folder should scan");

        assert_eq!(
            lib.icons.len(),
            2,
            "clean.svg and hostile.svg: {:?}",
            lib.icons
        );
        let hostile = lib
            .icons
            .iter()
            .find(|i| i.id.contains("hostile"))
            .expect("hostile.svg");
        let lower = hostile.svg.to_lowercase();
        for bad in [
            "<script",
            "onload",
            "<foreignobject",
            "<iframe",
            "evil.example",
        ] {
            assert!(!lower.contains(bad), "{bad} survived scan: {}", hostile.svg);
        }
        assert!(
            hostile.svg.contains("<circle"),
            "the drawing must survive: {}",
            hostile.svg
        );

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
            body.push_str(&format!(
                "<path id=\"icon-{i}\" d=\"M{i} {i} l10 0 l0 10 l-10 0 z\"/>"
            ));
        }
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 6100 6100\">{body}</svg>"
        );
        assert!(
            svg.len() as u64 > 512 * 1024,
            "fixture must exceed the old 512 KB cap: {} bytes",
            svg.len()
        );
        std::fs::write(dir.join("Unmaintained-Design-Icons_v2.0(2).svg"), &svg).unwrap();

        let lib = scan(dir.to_str().unwrap()).expect("the folder should scan");
        assert!(
            lib.icons
                .iter()
                .any(|i| i.id.to_lowercase().contains("unmaintained")),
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

        let sw = lib
            .icons
            .iter()
            .find(|i| i.id == "box-switch")
            .expect("the PNG is an icon");
        assert_eq!(sw.category, "Example Set");
        assert_eq!(sw.name, "Box Switch");
        assert!(
            sw.svg.starts_with("<svg") && sw.svg.contains(r#"viewBox="0 0 64 48""#),
            "{}",
            sw.svg
        );
        assert!(
            sw.svg.contains("href=\"data:image/png;base64,iVBORw0KGgo"),
            "{}",
            sw.svg
        );
        let rt = lib
            .icons
            .iter()
            .find(|i| i.id == "round-router")
            .expect("the JPG is an icon");
        assert!(
            rt.svg.contains(r#"viewBox="0 0 40 40""#)
                && rt.svg.contains("data:image/jpeg;base64,/9j/"),
            "{}",
            rt.svg
        );

        // A file named .png that holds no picture is reported by name, and
        // none of the pictures is counted among the formats it cannot read.
        assert!(
            lib.skipped.iter().any(|s| s.contains("not-a-picture.png")),
            "{:?}",
            lib.skipped
        );
        assert!(
            !lib.skipped
                .iter()
                .any(|s| s.contains("cannot read directly")),
            "{:?}",
            lib.skipped
        );
    }

    #[test]
    fn a_picture_too_large_for_an_icon_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A picture is held to the same byte limit as a drawing.
        let mut big = png(4000, 3000);
        big.resize(super::MAX_SVG_BYTES as usize + 1, 0);
        fs::write(dir.path().join("photo.png"), big).unwrap();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        assert!(lib.icons.is_empty());
        assert!(
            lib.skipped
                .iter()
                .any(|s| s.contains("photo.png") && s.contains("larger than")),
            "{:?}",
            lib.skipped
        );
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
            assert!(
                lib.skipped
                    .iter()
                    .any(|s| s.contains(name) && s.contains("pixels")),
                "{name}: {:?}",
                lib.skipped
            );
        }
    }

    /// A GIF's declared size is held to the same bound as a PNG's or a
    /// JPEG's.
    #[test]
    fn a_gif_whose_header_declares_a_huge_size_is_refused() {
        assert_eq!(
            super::picture_svg_checked(b"GIF89a\xff\xff\x10\x00rest"),
            Err(super::PictureRefusal::TooManyPixels(65535, 16))
        );
        assert!(super::picture_svg_checked(b"GIF89a\x00\x10\x00\x10rest").is_ok());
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
        assert_eq!(
            lib.icons.len(),
            4,
            "found {:?}",
            lib.icons.iter().map(|i| &i.id).collect::<Vec<_>>()
        );
    }

    /// A shape is known to the palette by its id, and the id was the
    /// file's name alone. A library kept in a folder per vendor has a
    /// `switch.svg` in each: every one had the id `switch`, and dragging
    /// any of them put the first one's artwork on the diagram, with the
    /// first one's vendor and licence recorded on the device.
    #[test]
    fn two_shapes_with_one_file_name_are_two_shapes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let svg = |fill: &str| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="{fill}"/></svg>"#
            )
        };
        for (folder, fill) in [
            ("Arista", "#111111"),
            ("Cisco", "#222222"),
            ("Cisco/Nexus", "#333333"),
        ] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
            std::fs::write(dir.path().join(folder).join("switch.svg"), svg(fill)).unwrap();
        }
        std::fs::write(dir.path().join("Arista").join("router.svg"), svg("#444444")).unwrap();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        let ids: std::collections::BTreeSet<&str> =
            lib.icons.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids.len(),
            lib.icons.len(),
            "every shape has an id of its own: {:?}",
            lib.icons
                .iter()
                .map(|i| (&i.id, &i.category))
                .collect::<Vec<_>>()
        );
        assert_eq!(lib.icons.len(), 4);
        // Each id finds its own artwork.
        let cisco = lib
            .icons
            .iter()
            .find(|i| i.category == "Cisco" && i.svg.contains("#222222"))
            .expect("Cisco's switch");
        assert_eq!(lib.icons.iter().filter(|i| i.id == cisco.id).count(), 1);
        // A name only one shape has stays as it was, and so does what a shape is called.
        assert!(ids.contains("router"));
        assert!(
            lib.icons
                .iter()
                .filter(|i| i.svg.contains("rect"))
                .all(|i| !i.name.contains('/')),
            "{:?}",
            lib.icons.iter().map(|i| &i.name).collect::<Vec<_>>()
        );
    }

    #[test]
    fn names_the_group_after_the_folder() {
        // "Custom" for a thousand icons is a list nobody can find anything in.
        let dir = library();
        let lib = super::scan(dir.path().to_str().expect("path")).expect("scan");
        let of = |id: &str| {
            lib.icons
                .iter()
                .find(|i| i.id == id)
                .map(|i| i.category.clone())
                .unwrap_or_default()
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
            lib.notes.contains(&super::ScanNote::NotShapes {
                files: 1,
                extensions: vec![".pptx".into()]
            }),
            "notes: {:?}",
            lib.notes
        );
        // A Lucid stencil is told apart, not folded into the count.
        assert!(
            lib.notes
                .contains(&super::ScanNote::LucidStencils { files: 1 }),
            "notes: {:?}",
            lib.notes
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
            !lib.notes
                .iter()
                .any(|n| matches!(n, super::ScanNote::NotShapes { .. })),
            "an EMF fell into the generic refusal: {:?}",
            lib.notes
        );
        let missing = super::ScanNote::ConverterMissing {
            converter: super::Converter::Libreoffice,
            files: 1,
            advice: crate::shapeconv::libreoffice_advice(crate::shapeconv::System::this()),
        };
        assert!(
            lib.skipped.iter().any(|s| s.contains("router.emf")) || lib.notes.contains(&missing),
            "a failed EMF must be reported by name or by missing tool: {:?} {:?}",
            lib.skipped,
            lib.notes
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
        assert_eq!(
            icon.name, "Edge Router",
            "named from the file: {}",
            icon.name
        );
        assert!(
            icon.svg.contains("viewBox"),
            "{}",
            &icon.svg[..icon.svg.len().min(200)]
        );
        // The crop must have replaced the A4 page: LibreOffice's page is
        // 21000x29700 hundredths of a millimetre, and an uncropped speck
        // would still carry it.
        let vb = icon
            .svg
            .split("viewBox=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .expect("vb");
        let n: Vec<f64> = vb.split(' ').filter_map(|v| v.parse().ok()).collect();
        assert!(n[2] < 21000.0 * 0.9, "not cropped: viewBox {vb}");
        assert!(
            icon.svg.contains("<path") || icon.svg.contains("<image"),
            "nothing drawn"
        );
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
        assert_eq!(
            lib.icons.len(),
            2,
            "a refused manifest still leaves the shapes"
        );
        assert!(lib.icons.iter().all(|i| i.meta.is_none()));
        assert_eq!(lib.skipped.len(), 1, "{:?}", lib.skipped);
        assert!(
            lib.skipped[0].starts_with("corelens-stencils.json: shape 1 (edge.svg)"),
            "{:?}",
            lib.skipped
        );
        assert!(lib.skipped[0].contains("toaster"));
    }

    #[test]
    fn the_shipped_stencils_folder_carries_no_artwork() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../stencils");
        let lib = super::scan(dir.to_str().expect("path")).expect("scan");
        assert!(
            lib.icons.is_empty(),
            "shipped stencils carry artwork: {:?}",
            lib.icons.iter().map(|i| &i.id).collect::<Vec<_>>()
        );
        assert!(
            lib.skipped.is_empty(),
            "shipped stencils carry unreadable files: {:?}",
            lib.skipped
        );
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
        std::fs::copy(&fixture, dir.path().join("Tripp Lite SmartRack Racks.vss")).expect("copy");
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
            let nums: Vec<f64> = vb
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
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
        assert_eq!(
            icon.category, "Vendor / Net Equip / Racks",
            "{:?}",
            icon.category
        );
        assert!(
            lib.icons.iter().any(|i| i.id.contains("loose")),
            "the real subfolder still scans"
        );
    }

    /// A zip that will not open at all is reported by name, the same way a
    /// broken Visio file is — never folded into a generic count.
    #[test]
    fn a_broken_zip_is_reported_by_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(
            &dir.path().join("corrupt.zip"),
            "PK\u{3}\u{4}not really a zip",
        );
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
            .notes
            .iter()
            .find_map(|n| match n {
                super::ScanNote::NotShapes { extensions, .. } => Some(extensions.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no refusal at all: {:?}", lib.notes));
        assert_eq!(
            refusal,
            vec![".pptx".to_string()],
            "only what it cannot read is named"
        );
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
            !lib.notes
                .iter()
                .any(|n| matches!(n, super::ScanNote::NotShapes { .. })),
            "fell into the generic refusal: {:?}",
            lib.notes
        );
        if crate::shapeconv::libvisio_available() {
            // Named, with what the converter said, and the scan goes on.
            let problem = lib
                .problems
                .iter()
                .find(|p| p.file == "corrupt.vss")
                .unwrap_or_else(|| panic!("{:?}", lib.problems));
            assert_eq!(problem.why, super::Why::ConversionFailed);
            assert!(
                problem.detail.as_deref().is_some_and(|d| !d.is_empty()),
                "{problem:?}"
            );
            assert!(
                !lib.notes
                    .iter()
                    .any(|n| matches!(n, super::ScanNote::VisioConverted { .. })),
                "{:?}",
                lib.notes
            );
        } else {
            assert!(
                lib.notes.iter().any(|n| matches!(
                    n,
                    super::ScanNote::ConverterMissing {
                        converter: super::Converter::Libvisio,
                        files: 1,
                        ..
                    }
                )),
                "notes: {:?}",
                lib.notes
            );
        }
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
        let named = lib
            .icons
            .iter()
            .find(|i| i.id == "asr-9000-edge")
            .expect("icon");
        // The index gave an empty name; the filename is better than blank.
        assert_eq!(named.name, "Asr 9000 Edge");
        let odd = lib.icons.iter().find(|i| i.id == "___").expect("icon");
        assert_eq!(
            odd.name, "___",
            "a filename with nothing to humanise stays itself"
        );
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

    /// A zip as a test makes one: each entry's name exactly as given, which
    /// is how an archive built to escape is written.
    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in entries {
            zw.start_file(*name, opts).unwrap();
            std::io::Write::write_all(&mut zw, body).unwrap();
        }
        zw.finish().unwrap();
        buf.into_inner()
    }

    /// The smallest PNG there is: one pixel, eight bits, RGBA.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    /// An archive that names a place outside itself — `../`, a root, a
    /// drive — gets nothing written there, has those entries refused and
    /// said, and the rest of it still read.
    #[test]
    fn a_zip_that_tries_to_leave_its_folder_is_refused_and_the_rest_read() {
        let outside = tempfile::tempdir().expect("tempdir");
        let dir = tempfile::tempdir().expect("tempdir");
        let escape = format!(
            "../../../../../../../../{}/escaped.svg",
            outside.path().display()
        )
        .replace("//", "/");
        let bytes = zip_of(&[
            ("../evil.svg", SVG.as_bytes()),
            (escape.as_str(), SVG.as_bytes()),
            ("/abs.svg", SVG.as_bytes()),
            ("C:/windows/x.svg", SVG.as_bytes()),
            ("good/switch.svg", SVG.as_bytes()),
        ]);
        std::fs::write(dir.path().join("Pack.zip"), bytes).unwrap();
        let lib = super::scan(dir.path().to_str().unwrap()).expect("scan");
        assert_eq!(
            lib.icons.len(),
            1,
            "{:?} {:?}",
            lib.icons.iter().map(|i| &i.id).collect::<Vec<_>>(),
            lib.problems
        );
        assert_eq!(lib.icons[0].id, "switch");
        assert_eq!(lib.icons[0].category, "Pack / Good");
        let refused = lib
            .problems
            .iter()
            .find(|p| p.why == super::Why::ArchiveEntriesRefused)
            .expect("said");
        assert_eq!(refused.file, "Pack.zip");
        assert_eq!(refused.detail.as_deref(), Some("4"));
        assert!(!outside.path().join("escaped.svg").exists());
        assert!(!dir.path().parent().unwrap().join("evil.svg").exists());
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "nothing is unpacked into the library folder"
        );
    }

    /// An entry that unpacks past the bound is not read past it, whatever
    /// it claims; an archive past the scan's whole budget stops being read;
    /// one with too many entries is not read at all. Each is named.
    #[test]
    fn a_zip_bomb_is_refused_by_its_bounds() {
        let limits = super::ZipLimits {
            max_files: 50,
            max_file_bytes: 64 * 1024,
            max_total_bytes: 256 * 1024,
            max_depth: 2,
        };
        let scan = |entries: &[(&str, &[u8])]| {
            let dir = tempfile::tempdir().expect("tempdir");
            std::fs::write(dir.path().join("Bomb.zip"), zip_of(entries)).unwrap();
            let mut found = super::Found::default();
            let mut problems = Vec::new();
            super::collect(dir.path(), dir.path(), 0, &mut found, &[]).unwrap();
            let scratch = super::expand_zips(dir.path(), &mut found, &mut problems, limits);
            let written: u64 = scratch
                .as_ref()
                .map(|s| {
                    std::fs::read_dir(s)
                        .unwrap()
                        .map(|e| e.unwrap().metadata().unwrap().len())
                        .sum()
                })
                .unwrap_or(0);
            if let Some(s) = scratch {
                std::fs::remove_dir_all(s).unwrap();
            }
            (found, problems, written)
        };
        // One entry of a megabyte of zeros: a few hundred bytes packed.
        let zeros = vec![0u8; 1024 * 1024];
        let (found, problems, written) = scan(&[("huge.svg", &zeros), ("ok.svg", SVG.as_bytes())]);
        assert_eq!(found.svgs.len(), 1, "{problems:?}");
        assert!(
            problems
                .iter()
                .any(|p| p.file == "Bomb.zip › huge.svg" && p.why == super::Why::TooLarge),
            "{problems:?}"
        );
        assert!(written < 64 * 1024, "{written}");
        // Many entries each under the bound, over the whole budget.
        let piece = vec![b'x'; 60 * 1024];
        let names: Vec<String> = (0..10).map(|i| format!("p{i}.svg")).collect();
        let entries: Vec<(&str, &[u8])> = names
            .iter()
            .map(|n| (n.as_str(), piece.as_slice()))
            .collect();
        let (found, problems, written) = scan(&entries);
        assert!(found.svgs.len() < 10, "{}", found.svgs.len());
        assert!(
            problems
                .iter()
                .any(|p| p.file == "Bomb.zip" && p.why == super::Why::ArchiveTooLarge),
            "{problems:?}"
        );
        assert!(written <= 256 * 1024, "{written}");
        // More entries than the bound: not read at all.
        let many: Vec<String> = (0..51).map(|i| format!("m{i}.svg")).collect();
        let entries: Vec<(&str, &[u8])> =
            many.iter().map(|n| (n.as_str(), SVG.as_bytes())).collect();
        let (found, problems, _) = scan(&entries);
        assert!(found.svgs.is_empty());
        assert!(
            problems
                .iter()
                .any(|p| p.why == super::Why::ArchiveTooManyFiles),
            "{problems:?}"
        );
    }

    /// What a Mac or Windows leaves inside an archive is not a shape and not
    /// a problem; a zip inside the zip is opened too, to a bound; a picture
    /// inside one is an icon.
    #[test]
    fn a_zip_skips_junk_opens_the_zips_inside_it_and_reads_pictures() {
        let dir = tempfile::tempdir().expect("tempdir");
        let inner = zip_of(&[("Wireless/ap.svg", SVG.as_bytes())]);
        let deepest = zip_of(&[("deep.svg", SVG.as_bytes())]);
        let deeper = zip_of(&[("Deepest.zip", &deepest)]);
        let middle = zip_of(&[("Deeper.zip", &deeper)]);
        let bytes = zip_of(&[
            ("__MACOSX/Racks/._switch.svg", b"\0\x05\x16\x07"),
            ("Racks/.DS_Store", b"junk"),
            ("Racks/Thumbs.db", b"junk"),
            ("Racks/switch.svg", SVG.as_bytes()),
            ("Racks/front.png", PNG),
            ("Racks/readme.txt", b"paperwork"),
            ("Racks/datasheet.pdf", b"%PDF"),
            ("Access Points.zip", &inner),
            ("Middle.zip", &middle),
        ]);
        std::fs::write(dir.path().join("Vendor Pack.zip"), bytes).unwrap();
        let lib = super::scan(dir.path().to_str().unwrap()).expect("scan");
        let by_id = |id: &str| {
            lib.icons.iter().find(|i| i.id == id).unwrap_or_else(|| {
                panic!(
                    "{id}: {:?} {:?}",
                    lib.icons.iter().map(|i| &i.id).collect::<Vec<_>>(),
                    lib.problems
                )
            })
        };
        assert_eq!(by_id("switch").category, "Vendor Pack / Racks");
        assert_eq!(
            by_id("ap").category,
            "Vendor Pack / Access Points / Wireless"
        );
        let png = by_id("front");
        assert!(
            png.svg.contains("data:image/png;base64,") && png.svg.contains("viewBox=\"0 0 1 1\""),
            "{}",
            png.svg
        );
        assert_eq!(
            lib.icons.len(),
            3,
            "the zip nested past the bound is not opened"
        );
        assert!(
            lib.problems.is_empty(),
            "junk and paperwork are not problems: {:?}",
            lib.problems
        );
        assert!(
            lib.notes.contains(&super::ScanNote::NestedZips { zips: 1 }),
            "{:?}",
            lib.notes
        );
        assert!(
            lib.notes.contains(&super::ScanNote::NotShapes {
                files: 1,
                extensions: vec![".pdf".into()]
            }),
            "{:?}",
            lib.notes
        );
        assert!(
            lib.notes
                .contains(&super::ScanNote::ZipsOpened { zips: 4, files: 3 }),
            "{:?}",
            lib.notes
        );
    }

    /// A picture that says it is one and is not is named, not drawn.
    #[test]
    fn a_picture_that_is_not_one_is_named() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(&dir.path().join("Photos/front.jpg"), "not a jpeg");
        std::fs::write(dir.path().join("Photos/side.png"), PNG).unwrap();
        let lib = super::scan(dir.path().to_str().unwrap()).expect("scan");
        assert_eq!(lib.icons.len(), 1);
        assert_eq!(lib.icons[0].category, "Photos");
        assert_eq!(
            lib.problems,
            vec![super::Problem::new(
                "Photos/front.jpg",
                super::Why::NotAPicture,
                None
            )]
        );
    }

    #[test]
    fn a_jpeg_and_a_gif_are_drawn_at_their_own_size() {
        // SOI, an APP0 segment, then a baseline frame of 40 by 30.
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00,
            0x1E, 0x00, 0x28, 0x03,
        ];
        assert_eq!(super::jpeg_size(&jpeg), Some((40, 30)));
        assert!(super::picture_svg(&jpeg)
            .unwrap()
            .contains("viewBox=\"0 0 40 30\""));
        let gif = b"GIF89a\x0c\x00\x07\x00rest";
        assert!(super::picture_svg(gif)
            .unwrap()
            .contains("viewBox=\"0 0 12 7\""));
        assert!(super::picture_svg(b"<svg/>").is_none());
    }

    /// libvisio's own test drawing saved as a stencil: the same package with
    /// the stencil's content type. With `emf`, its one master is instead a
    /// picture kept as that Windows metafile, the way vendors' stencils keep
    /// their artwork.
    fn stencil_from_blue_box(emf: Option<&[u8]>) -> Vec<u8> {
        let drawing = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/blue-box.vsdx"),
        )
        .unwrap();
        let mut src = zip::ZipArchive::new(std::io::Cursor::new(drawing)).unwrap();
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        for i in 0..src.len() {
            let mut e = src.by_index(i).unwrap();
            let mut body = Vec::new();
            std::io::Read::read_to_end(&mut e, &mut body).unwrap();
            let name = e.name().unwrap().into_owned();
            if name == "[Content_Types].xml" {
                body = String::from_utf8(body)
                    .unwrap()
                    .replace(
                        "application/vnd.ms-visio.drawing.main+xml",
                        "application/vnd.ms-visio.stencil.main+xml",
                    )
                    .into_bytes();
            }
            if emf.is_some() && name == "visio/masters/master1.xml" {
                let text = String::from_utf8(body).unwrap();
                let (start, end) = (
                    text.find("<Shapes>").unwrap(),
                    text.find("</Shapes>").unwrap() + "</Shapes>".len(),
                );
                let picture = "<Shapes><Shape ID='5' Type='Foreign' LineStyle='8' FillStyle='8' TextStyle='8'><Cell N='PinX' V='1'/><Cell N='PinY' V='1'/><Cell N='Width' V='1.2'/><Cell N='Height' V='0.6'/><Cell N='LocPinX' V='0.6'/><Cell N='LocPinY' V='0.3'/><Cell N='ImgOffsetX' V='0'/><Cell N='ImgOffsetY' V='0'/><Cell N='ImgWidth' V='1.2'/><Cell N='ImgHeight' V='0.6'/><ForeignData ForeignType='EnhMetaFile'><Rel r:id='rId1'/></ForeignData></Shape></Shapes>";
                body = format!("{}{picture}{}", &text[..start], &text[end..]).into_bytes();
            }
            entries.push((name, body));
        }
        if let Some(emf) = emf {
            entries.push(("visio/masters/_rels/master1.xml.rels".into(), br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.emf"/></Relationships>"#.to_vec()));
            entries.push(("visio/media/image1.emf".into(), emf.to_vec()));
        }
        let refs: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        zip_of(&refs)
    }

    /// A master kept as a Windows metafile is drawn, not left blank: on
    /// Windows by Windows itself, as a PNG; elsewhere by LibreOffice where
    /// it is installed; and where neither drew it, the scan says how many
    /// icons are blank and what would draw them. Skips without libvisio.
    #[test]
    fn a_master_kept_as_a_metafile_is_drawn() {
        if !crate::shapeconv::libvisio_available() {
            eprintln!("skipping: libvisio-tools not installed here");
            return;
        }
        let emf = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/sample.emf"),
        )
        .unwrap();
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("Router Pack.vssx"),
            stencil_from_blue_box(Some(&emf)),
        )
        .unwrap();
        let lib = super::scan(dir.path().to_str().unwrap()).expect("scan");
        assert_eq!(lib.icons.len(), 1, "{:?} {:?}", lib.problems, lib.notes);
        let svg = &lib.icons[0].svg;
        let blank = svg.contains("data:image/emf");
        let note = lib
            .notes
            .iter()
            .any(|n| matches!(n, super::ScanNote::MetafilePictures { icons: 1, .. }));
        if cfg!(windows) {
            assert!(
                svg.contains("data:image/png;base64,") && !blank,
                "Windows draws it: {}",
                &svg[..svg.len().min(300)]
            );
            assert!(
                !note,
                "nothing is blank, so nothing is said: {:?}",
                lib.notes
            );
        } else if crate::shapeconv::soffice_available() {
            assert!(!blank, "LibreOffice draws it");
        } else {
            assert!(blank && note, "blank, and said: {:?}", lib.notes);
        }
    }

    /// A Visio stencil inside a vendor's zip converts as a loose one does,
    /// filed under the zip, and the scan says how many stencils made how
    /// many icons. The stencil is libvisio's own test drawing saved as a
    /// stencil (the same package with the stencil's content type). Skips
    /// where libvisio's tools are not installed.
    #[test]
    fn a_stencil_inside_a_zip_converts_and_is_counted() {
        if !crate::shapeconv::libvisio_available() {
            eprintln!("skipping: libvisio-tools not installed here");
            return;
        }
        let stencil = stencil_from_blue_box(None);
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("Blue Kit.zip"),
            zip_of(&[
                ("Stencils/Blue Box.vssx", &stencil),
                ("Stencils/broken.vss", b"not a stencil"),
            ]),
        )
        .unwrap();
        let lib = super::scan(dir.path().to_str().unwrap()).expect("scan");
        assert_eq!(lib.icons.len(), 1, "{:?}", lib.problems);
        assert_eq!(lib.icons[0].name, "Blue Box");
        assert_eq!(lib.icons[0].category, "Blue Kit / Stencils");
        assert!(
            lib.notes
                .contains(&super::ScanNote::VisioConverted { files: 1, icons: 1 }),
            "{:?}",
            lib.notes
        );
        assert!(
            lib.notes
                .contains(&super::ScanNote::ZipsOpened { zips: 1, files: 2 }),
            "{:?}",
            lib.notes
        );
        // The broken one names itself, inside its archive, and stops nothing.
        let broken = lib
            .problems
            .iter()
            .find(|p| p.file == "Blue Kit.zip › Stencils/broken.vss")
            .unwrap_or_else(|| panic!("{:?}", lib.problems));
        assert_eq!(broken.why, super::Why::ConversionFailed);
    }

    /// The notes travel as the page reads them: a kind and counts.
    #[test]
    fn the_notes_reach_the_page_as_kinds_and_counts() {
        let note = super::ScanNote::ConverterMissing {
            converter: super::Converter::Libvisio,
            files: 140,
            advice: crate::shapeconv::Advice::ReinstallCorelens,
        };
        assert_eq!(
            serde_json::to_value(&note).unwrap(),
            serde_json::json!({ "kind": "converterMissing", "converter": "libvisio", "files": 140, "advice": "reinstallCorelens" })
        );
        assert_eq!(
            serde_json::to_value(super::ScanNote::VisioConverted {
                files: 140,
                icons: 3120
            })
            .unwrap(),
            serde_json::json!({ "kind": "visioConverted", "files": 140, "icons": 3120 })
        );
        let problem = super::Problem::new(
            "Cisco.zip › C9300.vss",
            super::Why::ConversionFailed,
            Some("vss2xhtml: bad header".into()),
        );
        assert_eq!(
            serde_json::to_value(&problem).unwrap(),
            serde_json::json!({ "file": "Cisco.zip › C9300.vss", "why": "conversionFailed", "detail": "vss2xhtml: bad header" })
        );
        assert_eq!(
            problem.english(),
            "Cisco.zip › C9300.vss: vss2xhtml: bad header"
        );
    }

    /// A library of thousands of shapes loads whole: the old bound of two
    /// thousand cut a My Shapes folder of vendor stencils short.
    #[test]
    fn a_library_of_thousands_of_shapes_loads_whole() {
        let dir = tempfile::tempdir().expect("tempdir");
        for v in 0..6 {
            let folder = dir.path().join(format!("Vendor {v}"));
            std::fs::create_dir_all(&folder).unwrap();
            for i in 0..600 {
                std::fs::write(folder.join(format!("shape-{i}.svg")), SVG).unwrap();
            }
        }
        let started = std::time::Instant::now();
        let lib = super::scan(dir.path().to_str().unwrap()).expect("scan");
        assert_eq!(lib.icons.len(), 3600);
        assert!(
            !lib.notes
                .iter()
                .any(|n| matches!(n, super::ScanNote::Limit { .. })),
            "{:?}",
            lib.notes
        );
        eprintln!("3,600 SVGs scanned in {:?}", started.elapsed());
    }

    /// A scan of `dir` through a stand-in for libvisio that counts what it
    /// converts, keeping conversions in `cache`. A stencil whose contents
    /// say "broken" fails to convert.
    fn scan_counting(
        dir: &std::path::Path,
        cache: &std::path::Path,
        converted: &std::sync::Mutex<Vec<String>>,
    ) -> super::IconLibrary {
        scan_through(dir, cache, converted, &|| true)
    }

    /// [`scan_counting`], where `pictures` says whether this conversion's
    /// pictures all came out.
    fn scan_through(
        dir: &std::path::Path,
        cache: &std::path::Path,
        converted: &std::sync::Mutex<Vec<String>>,
        pictures: &dyn Fn() -> bool,
    ) -> super::IconLibrary {
        let convert = |p: &std::path::Path| -> Result<crate::shapeconv::VisioDrawings, String> {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            converted.lock().unwrap().push(name);
            let body = fs::read_to_string(p).map_err(|e| e.to_string())?;
            if body.contains("broken") {
                return Err("the stand-in could not read it".into());
            }
            Ok(crate::shapeconv::VisioDrawings {
                svgs: vec![format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="{}" height="4"/></svg>"#,
                    body.len()
                )],
                whole: pictures(),
            })
        };
        let conv = super::Converters {
            visio_available: &|| true,
            convert_visio: &convert,
            metafiles_available: &|| false,
            convert_metafiles: &|_, _| unreachable!("no LibreOffice in these tests"),
            identity: &|| "stand-in 1".to_string(),
        };
        super::scan_with(
            dir.to_str().unwrap(),
            &[],
            &|_, _, _| {},
            &|| false,
            &conv,
            Some(cache),
        )
        .expect("scan")
    }

    fn taken(converted: &std::sync::Mutex<Vec<String>>) -> Vec<String> {
        let mut v = std::mem::take(&mut *converted.lock().unwrap());
        v.sort();
        v
    }

    /// The second scan of a folder converts nothing and draws the same
    /// palette; a stencil that changed is converted again, and only it; a
    /// new one is converted; a removed one's entry goes; one that failed
    /// is tried again on every scan until it converts.
    #[test]
    fn a_stencil_is_converted_again_only_when_it_is_new_changed_or_failed() {
        let lib_dir = tempfile::tempdir().expect("tempdir");
        let data = tempfile::tempdir().expect("tempdir");
        let cache = data.path().join(crate::stencil_cache::FOLDER);
        let converted = std::sync::Mutex::new(Vec::new());
        write(&lib_dir.path().join("racks.vss"), "racks");
        write(&lib_dir.path().join("Cisco/switches.vssx"), "switches");
        write(&lib_dir.path().join("odd.vss"), "broken");

        let first = scan_counting(lib_dir.path(), &cache, &converted);
        assert_eq!(taken(&converted), ["odd.vss", "racks.vss", "switches.vssx"]);
        assert!(first
            .problems
            .iter()
            .any(|p| p.file == "odd.vss" && p.why == super::Why::ConversionFailed));

        let second = scan_counting(lib_dir.path(), &cache, &converted);
        assert_eq!(taken(&converted), ["odd.vss"], "only the one that failed");
        let svgs = |l: &super::IconLibrary| {
            l.icons
                .iter()
                .map(|i| {
                    (
                        i.id.clone(),
                        i.name.clone(),
                        i.category.clone(),
                        i.svg.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(svgs(&first), svgs(&second), "the same palette");
        assert_eq!(first.notes, second.notes);

        // Changed: a new size, and a time of its own.
        write(&lib_dir.path().join("racks.vss"), "racks, two of them");
        write(&lib_dir.path().join("odd.vss"), "mended");
        write(&lib_dir.path().join("new.vsd"), "new");
        let third = scan_counting(lib_dir.path(), &cache, &converted);
        assert_eq!(taken(&converted), ["new.vsd", "odd.vss", "racks.vss"]);
        assert_eq!(third.icons.len(), 4);
        scan_counting(lib_dir.path(), &cache, &converted);
        assert!(taken(&converted).is_empty(), "all of them kept now");

        let entries = || {
            fs::read_dir(&cache)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().len() == 64 + ".json".len())
                .count()
        };
        assert_eq!(entries(), 4);
        fs::remove_file(lib_dir.path().join("Cisco/switches.vssx")).unwrap();
        let fourth = scan_counting(lib_dir.path(), &cache, &converted);
        assert!(taken(&converted).is_empty());
        assert_eq!(fourth.icons.len(), 3);
        assert_eq!(entries(), 3, "the removed stencil's entry went");
    }

    /// A stencil whose pictures did not all come out, LibreOffice having
    /// failed that once, is not kept: the next scan converts it again, and
    /// once it comes out whole it is kept. An entry kept earlier for it
    /// goes when a conversion is not whole.
    #[test]
    fn a_stencil_whose_pictures_did_not_come_out_is_converted_again() {
        let lib_dir = tempfile::tempdir().expect("tempdir");
        let data = tempfile::tempdir().expect("tempdir");
        let cache = data.path().join(crate::stencil_cache::FOLDER);
        let converted = std::sync::Mutex::new(Vec::new());
        write(&lib_dir.path().join("racks.vss"), "racks");
        let entries = || {
            fs::read_dir(&cache)
                .map(|d| {
                    d.flatten()
                        .filter(|e| e.file_name().to_string_lossy().len() == 64 + ".json".len())
                        .count()
                })
                .unwrap_or(0)
        };

        let first = scan_through(lib_dir.path(), &cache, &converted, &|| false);
        assert_eq!(first.icons.len(), 1, "the stencil is still drawn");
        assert_eq!(taken(&converted), ["racks.vss"]);
        assert_eq!(entries(), 0, "nothing kept for it");
        scan_through(lib_dir.path(), &cache, &converted, &|| true);
        assert_eq!(taken(&converted), ["racks.vss"], "converted again");
        assert_eq!(entries(), 1);
        scan_through(lib_dir.path(), &cache, &converted, &|| false);
        assert!(taken(&converted).is_empty(), "whole, so kept");

        // Changed, and this time not whole: the earlier entry goes.
        write(&lib_dir.path().join("racks.vss"), "racks, two of them");
        scan_through(lib_dir.path(), &cache, &converted, &|| false);
        assert_eq!(taken(&converted), ["racks.vss"]);
        assert_eq!(entries(), 0, "the old entry went");
        scan_through(lib_dir.path(), &cache, &converted, &|| false);
        assert_eq!(taken(&converted), ["racks.vss"], "and it is tried again");
    }

    /// A stencil out of a zip is converted on every scan: its file is one
    /// this scan made, so nothing is kept for it.
    #[test]
    fn a_stencil_out_of_an_archive_is_not_kept() {
        let lib_dir = tempfile::tempdir().expect("tempdir");
        let data = tempfile::tempdir().expect("tempdir");
        let cache = data.path().join(crate::stencil_cache::FOLDER);
        let converted = std::sync::Mutex::new(Vec::new());
        fs::write(
            lib_dir.path().join("pack.zip"),
            zip_of(&[("pack/racks.vss", b"racks")]),
        )
        .unwrap();
        for _ in 0..2 {
            let lib = scan_counting(lib_dir.path(), &cache, &converted);
            assert_eq!(lib.icons.len(), 1);
            assert_eq!(taken(&converted).len(), 1);
        }
    }

    /// The repository's own test files as a stencil folder holds them, in
    /// `copies` packs: libvisio's test drawing, the same saved as a
    /// stencil, that stencil with its master kept as a metafile, a
    /// metafile, an SVG and a picture.
    fn fixture_folder(dir: &std::path::Path, copies: usize) {
        let fx = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let emf = fs::read(fx.join("sample.emf")).unwrap();
        let vsdx = fs::read(fx.join("blue-box.vsdx")).unwrap();
        let stencil = stencil_from_blue_box(None);
        let pictured = stencil_from_blue_box(Some(&emf));
        for n in 0..copies {
            let pack = dir.join(format!("Pack {n}"));
            fs::create_dir_all(&pack).unwrap();
            fs::write(pack.join("Blue Box.vsdx"), &vsdx).unwrap();
            fs::write(pack.join("Blue Kit.vssx"), &stencil).unwrap();
            fs::write(pack.join("Router Pack.vssx"), &pictured).unwrap();
            fs::write(pack.join("edge-router.emf"), &emf).unwrap();
            fs::write(pack.join("cloud.svg"), SVG).unwrap();
            fs::write(pack.join("front.png"), png(16, 8)).unwrap();
        }
    }

    /// A scan of `dir` through `inner`, counting every file converted.
    fn scan_counted(
        dir: &std::path::Path,
        cache: Option<&std::path::Path>,
        inner: &super::Converters<'_>,
        count: &std::sync::atomic::AtomicUsize,
    ) -> super::IconLibrary {
        use std::sync::atomic::Ordering::SeqCst;
        let visio = |p: &std::path::Path| {
            count.fetch_add(1, SeqCst);
            (inner.convert_visio)(p)
        };
        let metafiles = |files: &[std::path::PathBuf], out: &std::path::Path| {
            count.fetch_add(files.len(), SeqCst);
            (inner.convert_metafiles)(files, out)
        };
        let conv = super::Converters {
            visio_available: inner.visio_available,
            convert_visio: &visio,
            metafiles_available: inner.metafiles_available,
            convert_metafiles: &metafiles,
            identity: inner.identity,
        };
        super::scan_with(
            dir.to_str().unwrap(),
            &[],
            &|_, _, _| {},
            &|| false,
            &conv,
            cache,
        )
        .expect("scan")
    }

    /// Stand-ins for libvisio and LibreOffice that draw a file from its
    /// bytes, so they draw the same file the same way every time; a file
    /// whose bytes say "broken" is not drawn.
    fn stand_in_visio(p: &std::path::Path) -> Result<crate::shapeconv::VisioDrawings, String> {
        let body = fs::read(p).map_err(|e| e.to_string())?;
        if body.windows(6).any(|w| w == b"broken") {
            return Err("the stand-in could not read it".into());
        }
        Ok(crate::shapeconv::VisioDrawings {
            svgs: vec![format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="{}" height="4"/></svg>"#,
                body.len()
            )],
            whole: true,
        })
    }

    fn stand_in_metafiles(
        files: &[std::path::PathBuf],
        out: &std::path::Path,
    ) -> Result<Vec<std::path::PathBuf>, String> {
        let mut made = Vec::new();
        for f in files {
            let body = fs::read(f).map_err(|e| e.to_string())?;
            if body.windows(6).any(|w| w == b"broken") {
                continue;
            }
            let svg = out.join(f.file_stem().unwrap()).with_extension("svg");
            fs::write(
                &svg,
                format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="4" height="{}"/></svg>"#,
                    body.len()
                ),
            )
            .map_err(|e| e.to_string())?;
            made.push(svg);
        }
        Ok(made)
    }

    fn yes() -> bool {
        true
    }

    fn stand_in_1() -> String {
        "stand-in 1".to_string()
    }

    fn stand_in_2() -> String {
        "stand-in 2".to_string()
    }

    fn stand_ins(identity: &'static dyn Fn() -> String) -> super::Converters<'static> {
        super::Converters {
            visio_available: &yes,
            convert_visio: &stand_in_visio,
            metafiles_available: &yes,
            convert_metafiles: &stand_in_metafiles,
            identity,
        }
    }

    fn same(a: &super::IconLibrary, b: &super::IconLibrary, what: &str) {
        assert_eq!(
            serde_json::to_value(a).unwrap(),
            serde_json::to_value(b).unwrap(),
            "{what}"
        );
    }

    /// Every file under `dir`, with its size and modified time.
    fn listing(dir: &std::path::Path) -> Vec<(std::path::PathBuf, u64, std::time::SystemTime)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).unwrap().flatten() {
                let m = e.metadata().unwrap();
                if m.is_dir() {
                    stack.push(e.path());
                } else {
                    out.push((e.path(), m.len(), m.modified().unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    /// A file's modified time moved on by a minute, its bytes left alone.
    fn touch(path: &std::path::Path) {
        let f = fs::File::options().write(true).open(path).unwrap();
        let at = f.metadata().unwrap().modified().unwrap();
        f.set_modified(at + std::time::Duration::from_secs(60))
            .unwrap();
    }

    /// The library drawn from what was kept is the library a fresh scan
    /// draws, whole; the second scan converts nothing; a file whose time
    /// or size changed is the only one converted again; and nothing is
    /// written into the stencil folder.
    #[test]
    fn a_kept_conversion_draws_the_library_a_fresh_scan_draws() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let lib_dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let cache = data.path().join(crate::stencil_cache::FOLDER);
        fixture_folder(lib_dir.path(), 3);
        let before = listing(lib_dir.path());
        let conv = stand_ins(&stand_in_1);
        let count = AtomicUsize::new(0);

        let fresh = scan_counted(lib_dir.path(), None, &conv, &count);
        // Three Visio files and one metafile in each of three packs.
        assert_eq!(count.swap(0, SeqCst), 12);
        assert_eq!(fresh.icons.len(), 18, "{:?}", fresh.problems);
        let cold = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 12);
        same(&fresh, &cold, "the first scan that keeps");
        let warm = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 0, "everything kept");
        same(&fresh, &warm, "drawn from what was kept");

        // A new time on one stencil, a new size on one metafile.
        touch(&lib_dir.path().join("Pack 1/Blue Kit.vssx"));
        let emf = lib_dir.path().join("Pack 2/edge-router.emf");
        let mut bytes = fs::read(&emf).unwrap();
        bytes.extend_from_slice(&[0; 8]);
        fs::write(&emf, bytes).unwrap();
        let changed = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 2, "only the two changed");
        let fresh = scan_counted(lib_dir.path(), None, &conv, &count);
        count.swap(0, SeqCst);
        same(&fresh, &changed, "after the change");
        assert_ne!(
            serde_json::to_value(&fresh).unwrap(),
            serde_json::to_value(&warm).unwrap(),
            "the changed metafile is drawn anew"
        );
        scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 0);

        // Nothing in the stencil folder but what the person put there.
        let after = listing(lib_dir.path());
        assert_eq!(
            before.iter().map(|f| &f.0).collect::<Vec<_>>(),
            after.iter().map(|f| &f.0).collect::<Vec<_>>()
        );
        assert!(listing(&cache).iter().all(|f| f.0.starts_with(&cache)));
    }

    /// A kept copy that is cut short, unreadable or from another converter
    /// is converted again, never an error, and gives the same library; a
    /// metafile that is not drawn is never kept; one that is gone has its
    /// entry dropped.
    #[test]
    fn a_damaged_or_foreign_kept_copy_is_converted_again() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let lib_dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let cache = data.path().join(crate::stencil_cache::FOLDER);
        fixture_folder(lib_dir.path(), 2);
        write(&lib_dir.path().join("odd.emf"), "broken");
        let conv = stand_ins(&stand_in_1);
        let count = AtomicUsize::new(0);
        let fresh = scan_counted(lib_dir.path(), None, &conv, &count);
        assert!(fresh
            .problems
            .iter()
            .any(|p| p.file == "odd.emf" && p.why == super::Why::ConversionFailed));
        count.swap(0, SeqCst);
        scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 9);
        let warm = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 1, "only the one not drawn");
        same(&fresh, &warm, "warm");

        let entries = || {
            listing(&cache)
                .into_iter()
                .filter(|f| f.0.file_name().unwrap().len() == 64 + ".json".len())
                .map(|f| f.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(entries().len(), 8);
        // Every entry cut short.
        for e in entries() {
            let b = fs::read(&e).unwrap();
            fs::write(&e, &b[..b.len() / 2]).unwrap();
        }
        let cut = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 9);
        same(&fresh, &cut, "entries cut short");
        // The index cut short, then not JSON at all.
        let index = cache.join("index.json");
        for damage in [None, Some(b"\xff\xfe not an index".to_vec())] {
            let b = fs::read(&index).unwrap();
            fs::write(&index, damage.unwrap_or_else(|| b[..b.len() / 2].to_vec())).unwrap();
            let lib = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
            assert_eq!(count.swap(0, SeqCst), 9);
            same(&fresh, &lib, "index damaged");
        }
        // Another converter's.
        let other = stand_ins(&stand_in_2);
        let lib = scan_counted(lib_dir.path(), Some(&cache), &other, &count);
        assert_eq!(count.swap(0, SeqCst), 9, "another converter");
        same(&fresh, &lib, "another converter");
        scan_counted(lib_dir.path(), Some(&cache), &other, &count);
        assert_eq!(count.swap(0, SeqCst), 1);

        // A metafile removed takes its entry with it.
        assert_eq!(entries().len(), 8);
        fs::remove_file(lib_dir.path().join("Pack 0/edge-router.emf")).unwrap();
        scan_counted(lib_dir.path(), Some(&cache), &other, &count);
        assert_eq!(count.swap(0, SeqCst), 1);
        assert_eq!(entries().len(), 7);
        // And a folder left with nothing to convert still lets go of the rest.
        for p in listing(lib_dir.path()) {
            fs::remove_file(p.0).unwrap();
        }
        scan_counted(lib_dir.path(), Some(&cache), &other, &count);
        assert!(entries().is_empty());
    }

    /// The same, through libvisio itself (and LibreOffice where it is
    /// installed). Skips where libvisio's tools are not installed.
    #[test]
    fn a_kept_conversion_matches_a_fresh_one_through_the_real_converters() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        if !crate::shapeconv::libvisio_available() {
            eprintln!("skipping: libvisio-tools not installed here");
            return;
        }
        let lib_dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let cache = data.path().join(crate::stencil_cache::FOLDER);
        fixture_folder(lib_dir.path(), 2);
        let conv = super::Converters::system();
        let count = AtomicUsize::new(0);
        let fresh = scan_counted(lib_dir.path(), None, &conv, &count);
        let converted = count.swap(0, SeqCst);
        assert!(converted >= 6, "{converted}");
        let cold = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), converted);
        same(&fresh, &cold, "cold");
        let warm = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 0, "{:?}", warm.problems);
        same(&fresh, &warm, "warm");
        touch(&lib_dir.path().join("Pack 0/Blue Box.vsdx"));
        let changed = scan_counted(lib_dir.path(), Some(&cache), &conv, &count);
        assert_eq!(count.swap(0, SeqCst), 1);
        same(&fresh, &changed, "after the change");
    }

    /// How long a start's scan of a folder of a few hundred stencils takes
    /// with nothing kept and with everything kept, through the converters
    /// on this computer. Run by hand:
    /// `cargo test -p corelens-desktop-ai icons::folder_tests::kept_conversion_timing -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, run by hand"]
    fn kept_conversion_timing() {
        let lib_dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let cache = data.path().join(crate::stencil_cache::FOLDER);
        fixture_folder(lib_dir.path(), 60);
        let dir = lib_dir.path().to_str().unwrap();
        let none = |_: &str, _: u64, _: Option<u64>| {};
        let started = std::time::Instant::now();
        let cold = super::scan_cached(dir, &[], &none, &|| false, &cache).unwrap();
        let cold_t = started.elapsed();
        let started = std::time::Instant::now();
        let warm = super::scan_cached(dir, &[], &none, &|| false, &cache).unwrap();
        let warm_t = started.elapsed();
        same(&cold, &warm, "warm");
        eprintln!(
            "{} files, {} icons, libvisio {}, LibreOffice {}: cold {cold_t:?}, warm {warm_t:?}",
            listing(lib_dir.path()).len(),
            cold.icons.len(),
            crate::shapeconv::libvisio_available(),
            crate::shapeconv::soffice_available(),
        );
    }
}
