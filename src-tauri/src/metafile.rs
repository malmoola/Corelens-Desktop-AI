//! Windows metafiles (EMF, WMF) drawn as pictures by Windows itself.
//!
//! Vendor Visio stencils often keep a master's artwork as an embedded
//! Windows metafile, which libvisio hands back as an `<image>` with a
//! `data:image/emf` (or `wmf`) address. No webview draws one, so such a
//! master was a blank tile unless LibreOffice could turn it into vector
//! drawing. Windows plays metafiles natively: on Windows each one is
//! played into a 32-bit bitmap at a fixed size and kept as a PNG, which
//! every webview draws. Elsewhere this draws nothing and LibreOffice, where
//! it is installed, stays the way in.
//!
//! GDI writes no alpha, so the picture is played twice, over white and over
//! black: where the two agree the picture is opaque, where they differ by
//! the full range it is not there at all, and in between is the edge of a
//! stroke. That recovers the picture with its own transparency, so a
//! device's outline sits on the canvas rather than on a white card.

/// How many pixels the long side of a drawn metafile gets: enough for a
/// palette tile and a device on the canvas at the zooms people work at,
/// small enough that a stencil of a hundred masters stays a few megabytes.
pub const LONG_SIDE: u32 = 256;

/// The pixel size of a picture drawn into a box of `width` by `height`
/// (in any unit), its long side `LONG_SIDE`, its aspect kept.
pub fn pixel_size(width: f64, height: f64) -> (u32, u32) {
    let (w, h) = (width.abs(), height.abs());
    if !(w.is_finite() && h.is_finite()) || w <= 0.0 || h <= 0.0 {
        return (LONG_SIDE, LONG_SIDE);
    }
    let long = LONG_SIDE as f64;
    let (pw, ph) = if w >= h {
        (long, long * h / w)
    } else {
        (long * w / h, long)
    };
    ((pw.round() as u32).max(1), (ph.round() as u32).max(1))
}

/// The picture with its own transparency, from two plays of it: one over
/// white, one over black, both as GDI writes them (blue, green, red, and an
/// unused byte per pixel). Straight (not premultiplied) red, green, blue,
/// alpha out.
pub fn unmatte(over_white: &[u8], over_black: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(over_white.len());
    for (w, b) in over_white
        .as_chunks::<4>()
        .0
        .iter()
        .zip(over_black.as_chunks::<4>().0)
    {
        // Per channel, white minus black is how much of the background
        // shows through; the most opaque channel decides the alpha.
        let alpha = (0..3)
            .map(|c| 255 - (w[c] as i32 - b[c] as i32).clamp(0, 255))
            .max()
            .unwrap_or(0);
        if alpha == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        let colour = |c: usize| ((b[c] as i32 * 255 + alpha / 2) / alpha).clamp(0, 255) as u8;
        out.extend_from_slice(&[colour(2), colour(1), colour(0), alpha as u8]);
    }
    out
}

/// A PNG of `rgba` pixels, `width` by `height`. `None` when the picture is
/// wholly transparent: a metafile that drew nothing is not a picture.
pub fn encode_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    if rgba.len() != (width as usize) * (height as usize) * 4
        || rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
    {
        return None;
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(bytes)
}

/// A WMF without the 22-byte "placeable" header Aldus added and Windows'
/// own reader does not expect. Only Windows plays a WMF.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn strip_placeable(wmf: &[u8]) -> &[u8] {
    if wmf.len() > 22 && wmf[..4] == [0xD7, 0xCD, 0xC6, 0x9A] {
        &wmf[22..]
    } else {
        wmf
    }
}

/// An EMF or WMF (`ext` says which) drawn as a PNG of `width` by `height`
/// pixels with a transparent background. `None` where it cannot be drawn,
/// or draws nothing, and everywhere but Windows.
pub fn render_png(bytes: &[u8], ext: &str, width: u32, height: u32) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let (white, black) = play_twice(bytes, ext, width, height)?;
    encode_png(&unmatte(&white, &black), width, height)
}

#[cfg(not(windows))]
fn play_twice(_bytes: &[u8], _ext: &str, _width: u32, _height: u32) -> Option<(Vec<u8>, Vec<u8>)> {
    None
}

#[cfg(windows)]
fn play_twice(bytes: &[u8], ext: &str, width: u32, height: u32) -> Option<(Vec<u8>, Vec<u8>)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteEnhMetaFile, DeleteObject, GdiFlush,
        PatBlt, PlayEnhMetaFile, SelectObject, SetEnhMetaFileBits, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, BLACKNESS, DIB_RGB_COLORS, HENHMETAFILE, MM_ANISOTROPIC, ROP_CODE, WHITENESS,
    };
    use windows_sys::Win32::System::DataExchange::{SetWinMetaFileBits, METAFILEPICT};

    let len = u32::try_from(bytes.len()).ok()?;
    // SAFETY: each handle made here is checked before use and released on
    // every path; the bitmap's bits are read only while it exists, within
    // the size it was made with.
    unsafe {
        let picture: HENHMETAFILE = if ext.eq_ignore_ascii_case("emf") {
            SetEnhMetaFileBits(len, bytes.as_ptr())
        } else {
            let raw = strip_placeable(bytes);
            let pict = METAFILEPICT {
                mm: MM_ANISOTROPIC,
                xExt: 0,
                yExt: 0,
                hMF: std::ptr::null_mut(),
            };
            SetWinMetaFileBits(
                u32::try_from(raw.len()).ok()?,
                raw.as_ptr(),
                std::ptr::null_mut(),
                &pict,
            )
        };
        if picture.is_null() {
            return None;
        }
        let play = |ground: ROP_CODE| -> Option<Vec<u8>> {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    // Negative: rows top to bottom, as the PNG wants them.
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                dc,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let before = SelectObject(dc, bitmap);
            PatBlt(dc, 0, 0, width as i32, height as i32, ground);
            let frame = RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            };
            let played = PlayEnhMetaFile(dc, picture, &frame) != 0;
            GdiFlush();
            let pixels = std::slice::from_raw_parts(
                bits as *const u8,
                (width as usize) * (height as usize) * 4,
            )
            .to_vec();
            SelectObject(dc, before);
            DeleteObject(bitmap);
            DeleteDC(dc);
            played.then_some(pixels)
        };
        let white = play(WHITENESS);
        let black = play(BLACKNESS);
        DeleteEnhMetaFile(picture);
        Some((white?, black?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_gets_its_long_side_and_keeps_its_aspect() {
        assert_eq!(pixel_size(86.4, 43.2), (256, 128));
        assert_eq!(pixel_size(10.0, 40.0), (64, 256));
        assert_eq!(pixel_size(5.0, 5.0), (256, 256));
        assert_eq!(
            pixel_size(0.0, 3.0),
            (256, 256),
            "a box with no size gets a square"
        );
        assert_eq!(pixel_size(1000.0, 1.0), (256, 1), "never a zero-pixel side");
    }

    #[test]
    fn two_plays_give_back_the_picture_with_its_transparency() {
        // Blue, green, red, unused — as GDI writes them. Four pixels: the
        // background only, solid red, solid black, and a half-covered grey edge.
        let white = [255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 191, 191, 191, 0];
        let black = [0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 64, 64, 64, 0];
        let rgba = unmatte(&white, &black);
        assert_eq!(&rgba[0..4], &[0, 0, 0, 0], "the background is not there");
        assert_eq!(&rgba[4..8], &[255, 0, 0, 255], "red stays red, opaque");
        assert_eq!(
            &rgba[8..12],
            &[0, 0, 0, 255],
            "black stays black, opaque — not taken for background"
        );
        assert_eq!(rgba[15], 128, "an edge is half there");
        assert_eq!(&rgba[12..15], &[128, 128, 128]);
    }

    #[test]
    fn a_picture_that_drew_nothing_is_not_kept() {
        assert!(encode_png(&[0; 16], 2, 2).is_none());
        assert!(
            encode_png(&[0; 12], 2, 2).is_none(),
            "the wrong number of pixels is refused"
        );
        let png = encode_png(&[255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 2, 2)
            .expect("one red pixel");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(
            &png[16..24],
            &[0, 0, 0, 2, 0, 0, 0, 2],
            "its header says two by two"
        );
    }

    #[test]
    fn a_placeable_wmf_header_comes_off() {
        let mut wmf = vec![0xD7, 0xCD, 0xC6, 0x9A];
        wmf.extend([0u8; 18]);
        wmf.extend([1, 0, 9, 0]);
        assert_eq!(strip_placeable(&wmf), &[1, 0, 9, 0]);
        assert_eq!(strip_placeable(&[1, 0, 9, 0]), &[1, 0, 9, 0]);
    }

    /// On Windows, the committed EMF fixture is drawn by Windows itself into
    /// a picture of the size asked for with something in it; elsewhere
    /// nothing is drawn and LibreOffice remains the way in.
    #[test]
    fn windows_draws_an_emf_itself() {
        let emf = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/sample.emf"),
        )
        .unwrap();
        let png = render_png(&emf, "emf", 256, 128);
        if !cfg!(windows) {
            assert!(png.is_none());
            return;
        }
        let png = png.expect("Windows draws the EMF");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&png[16..24], &[0, 0, 1, 0, 0, 0, 0, 128], "256 by 128");
        assert!(render_png(b"not a metafile", "emf", 64, 64).is_none());
    }
}
