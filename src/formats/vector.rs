//! #651: SVG drawings and PDF pages opened as pictures: each is drawn once
//! at a size (the longest side in pixels), as an ordinary picture of pixels.
//! An SVG keeps its clear areas as coverage; a PDF page is on white.
//!
//! SVG is drawn by resvg and PDF by hayro, both pure Rust (also on the web).
//! What neither draws (scripts and animation in SVG, encrypted PDFs, some
//! PDF blending) is left out or refused in words.

use crate::core::{Image, Mask};

use super::{Error, Result};

/// The longest side an SVG is drawn at when no size is asked: a drawing has
/// no pixels of its own, so it is drawn big enough to edit and shrink.
pub const SVG_SIDE: usize = 2000;

/// The scale of a PDF page when no size is asked: 150 dots per inch.
const PDF_DPI: f32 = 150.0;

/// The most pixels a drawn picture has (the program's limit, 100 MP).
const MAX_PIXELS: usize = 100_000_000;

fn failed(message: String) -> Error {
    Error::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message,
    ))
}

/// Is this an SVG file, by its content (an `<svg` start, after an XML
/// declaration, comments and a doctype)?
pub fn is_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let text = String::from_utf8_lossy(head);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    (t.starts_with("<?xml")
        || t.starts_with("<svg")
        || t.starts_with("<!--")
        || t.starts_with("<!DOCTYPE svg"))
        && text.contains("<svg")
}

/// Is this a PDF file?
pub fn is_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF")
}

/// The size to draw at: `long` pixels along the longer side, the other in
/// proportion, never past [`MAX_PIXELS`] and never under one pixel.
fn fit_size(w: f32, h: f32, long: usize) -> (u32, u32) {
    let k = long as f32 / w.max(h).max(0.001);
    let (mut pw, mut ph) = ((w * k).round().max(1.0), (h * k).round().max(1.0));
    let px = pw * ph;
    if px > MAX_PIXELS as f32 {
        let s = (MAX_PIXELS as f32 / px).sqrt();
        pw = (pw * s).floor().max(1.0);
        ph = (ph * s).floor().max(1.0);
    }
    (pw as u32, ph as u32)
}

/// Straight-alpha pixels (RGBA, four bytes each) as a picture and, if any
/// pixel is not opaque, its coverage.
fn from_rgba(w: usize, h: usize, rgba: &[u8]) -> (Image, Option<Mask>) {
    let mut img = Image::new(w, h, [0; 3]);
    let mut cover = vec![255u8; w * h];
    for (i, p) in rgba.as_chunks::<4>().0.iter().enumerate() {
        img.px[i] = [p[0], p[1], p[2]];
        cover[i] = p[3];
    }
    let clear = cover.iter().any(|&a| a < 255);
    (img, clear.then_some(Mask { w, h, data: cover }))
}

/// The fonts a drawing may use: the program's own default.
fn fonts() -> std::sync::Arc<resvg::usvg::fontdb::Database> {
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_font_data(epaint_default_fonts::UBUNTU_LIGHT.to_vec());
    db.set_sans_serif_family("Ubuntu");
    db.set_serif_family("Ubuntu");
    db.set_monospace_family("Ubuntu");
    db.set_cursive_family("Ubuntu");
    db.set_fantasy_family("Ubuntu");
    #[cfg(not(target_arch = "wasm32"))]
    db.load_system_fonts();
    std::sync::Arc::new(db)
}

/// The options of a drawing from any source: pictures it names by a file path
/// are not read (only those it carries in `data:` links), so a drawing cannot
/// pull a file of this computer into the picture it becomes.
fn safe_options() -> resvg::usvg::Options<'static> {
    let mut opt = resvg::usvg::Options {
        fontdb: fonts(),
        ..Default::default()
    };
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    opt
}

/// Runs `f`, and turns a panic inside a drawing library (a damaged or hostile
/// file may find one) into an error instead of ending the program. (On the
/// web a panic cannot be caught; the libraries there are the same.)
fn guarded<T>(sorry: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .unwrap_or_else(|_| Err(failed(sorry.to_string())))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = sorry;
        f()
    }
}

/// The drawing's own size, in its units (pixels at 96 dpi).
pub fn svg_size(bytes: &[u8]) -> Result<(f32, f32)> {
    let opt = safe_options();
    let tree = resvg::usvg::Tree::from_data(bytes, &opt).map_err(|e| {
        failed(crate::i18n::en_args(
            "this SVG drawing can't be read: {err}",
            &[("err", &e)],
        ))
    })?;
    let s = tree.size();
    Ok((s.width(), s.height()))
}

/// The SVG drawn with its longer side `long` pixels, and its coverage when
/// it has clear areas.
pub fn render_svg(bytes: &[u8], long: usize) -> Result<(Image, Option<Mask>)> {
    guarded(
        &crate::i18n::en_args("this SVG drawing can't be drawn", &[]),
        || render_svg_unguarded(bytes, long),
    )
}

fn render_svg_unguarded(bytes: &[u8], long: usize) -> Result<(Image, Option<Mask>)> {
    let opt = safe_options();
    let tree = resvg::usvg::Tree::from_data(bytes, &opt).map_err(|e| {
        failed(crate::i18n::en_args(
            "this SVG drawing can't be read: {err}",
            &[("err", &e)],
        ))
    })?;
    let size = tree.size();
    let (pw, ph) = fit_size(size.width(), size.height(), long.max(1));
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| {
        failed(crate::i18n::en_args(
            "this SVG drawing has no size to draw at",
            &[],
        ))
    })?;
    let k = pw as f32 / size.width().max(0.001);
    let ky = ph as f32 / size.height().max(0.001);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(k, ky),
        &mut pixmap.as_mut(),
    );
    // tiny-skia keeps premultiplied colors; the picture wants them straight.
    let mut data = pixmap.take();
    for p in data.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Ok(from_rgba(pw as usize, ph as usize, &data))
}

/// How many pages a PDF has.
pub fn pdf_pages(bytes: &[u8]) -> Result<usize> {
    guarded(
        &crate::i18n::en_args("this PDF can't be drawn", &[]),
        || pdf_pages_unguarded(bytes),
    )
}

fn pdf_pages_unguarded(bytes: &[u8]) -> Result<usize> {
    let pdf = hayro::hayro_syntax::Pdf::new(bytes.to_vec()).map_err(|e| {
        failed(crate::i18n::en_args(
            "this PDF can't be read: {err}",
            &[("err", &format!("{e:?}"))],
        ))
    })?;
    Ok(pdf.pages().len())
}

/// Page `page` (from 0) of a PDF on white, its longer side `long` pixels
/// (`None`: 150 dots per inch, at most 4000 pixels).
pub fn render_pdf(bytes: &[u8], page: usize, long: Option<usize>) -> Result<Image> {
    guarded(
        &crate::i18n::en_args("this PDF page can't be drawn", &[]),
        || render_pdf_unguarded(bytes, page, long),
    )
}

fn render_pdf_unguarded(bytes: &[u8], page: usize, long: Option<usize>) -> Result<Image> {
    let pdf = hayro::hayro_syntax::Pdf::new(bytes.to_vec()).map_err(|e| {
        failed(crate::i18n::en_args(
            "this PDF can't be read: {err}",
            &[("err", &format!("{e:?}"))],
        ))
    })?;
    let pages = pdf.pages();
    let p = pages.get(page).ok_or_else(|| {
        failed(crate::i18n::en_args(
            "this PDF has {n} page(s); there is no page {page}",
            &[("n", &pages.len()), ("page", &(page + 1))],
        ))
    })?;
    let (w, h) = p.render_dimensions();
    let long_px = match long {
        Some(l) => l.max(1),
        None => ((w.max(h) * PDF_DPI / 72.0).round() as usize).clamp(1, 4000),
    };
    let (pw, ph) = fit_size(w, h, long_px.min(65000));
    let scale = pw as f32 / w.max(0.001);
    let pix = hayro::render_pdf(
        &pdf,
        scale,
        hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        Some(page..=page),
    )
    .and_then(|mut v| v.pop())
    .ok_or_else(|| failed(crate::i18n::en_args("this PDF page can't be drawn", &[])))?;
    let (w, h) = (pix.width() as usize, pix.height() as usize);
    let rgba = pix.data_as_u8_slice();
    // On a white page every pixel is opaque already.
    let _ = ph;
    let mut img = Image::new(w, h, [255; 3]);
    for (i, p) in rgba.as_chunks::<4>().0.iter().enumerate().take(w * h) {
        img.px[i] = [p[0], p[1], p[2]];
    }
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::{load_bytes, load_bytes_rgba};

    const SVG: &[u8] = br##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100">
  <rect x="0" y="0" width="100" height="100" fill="#ff0000"/>
</svg>"##;

    /// #651: an SVG is drawn at the size asked along its longer side, with
    /// the colors it says and its clear area as coverage; it is found by its
    /// content, however it is named, and opens through the ordinary loaders.
    #[test]
    fn an_svg_is_drawn_at_a_size_with_its_clear_areas() {
        assert!(is_svg(SVG) && !is_svg(b"not a drawing") && !is_pdf(SVG));
        assert_eq!(svg_size(SVG).unwrap(), (200.0, 100.0));
        let (img, cover) = render_svg(SVG, 400).unwrap();
        assert_eq!((img.w, img.h), (400, 200));
        let cover = cover.expect("the right half is clear");
        assert_eq!(cover.data[100 * 400 + 50], 255, "the red square");
        assert_eq!(cover.data[100 * 400 + 300], 0, "the clear half");
        assert_eq!(img.get(50, 100), [255, 0, 0]);
        // The loaders open it at 2000 px along the longer side.
        let (a, m) = load_bytes_rgba(SVG, None).unwrap();
        assert_eq!((a.w, a.h), (2000, 1000));
        assert!(m.is_some());
        assert_eq!(load_bytes(SVG, None).unwrap().w, 2000);
        // Never past the program's size: a huge ask is cut to 100 MP.
        let (w, h) = fit_size(200.0, 100.0, 100_000);
        assert!(w as usize * h as usize <= MAX_PIXELS, "{w} x {h}");
    }

    /// #651: text in an SVG is drawn (from the program's own font when the
    /// system has none).
    #[test]
    fn svg_text_is_drawn() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="80">
  <rect width="300" height="80" fill="#ffffff"/>
  <text x="10" y="55" font-size="48" font-family="sans-serif" fill="#000000">Hi</text></svg>"##;
        let (img, _) = render_svg(svg, 300).unwrap();
        assert!(img.px.iter().any(|p| p[0] < 100), "some ink");
    }

    /// #651: a PDF's page count, a page drawn at its size on white, a page
    /// that is not there said in words.
    #[test]
    fn a_pdf_page_is_drawn_on_white() {
        let a = Image::new(300, 200, [200, 30, 30]);
        let b = Image::new(150, 300, [30, 30, 200]);
        let pdf = super::super::pdf::write(&[a, b], 150.0, 90).unwrap();
        assert!(is_pdf(&pdf));
        assert_eq!(pdf_pages(&pdf).unwrap(), 2);
        let second = render_pdf(&pdf, 1, Some(300)).unwrap();
        assert_eq!((second.w, second.h), (150, 300));
        let mid = second.get(75, 150);
        assert!(mid[2] > 150 && mid[0] < 90, "the blue page: {mid:?}");
        // At 150 dpi: the page is 72 pt wide for 150 px at 150 dpi.
        let first = render_pdf(&pdf, 0, None).unwrap();
        assert_eq!((first.w, first.h), (300, 200));
        let e = render_pdf(&pdf, 5, None).unwrap_err().to_string();
        assert!(e.contains("2 page") && e.contains("no page 6"), "{e}");
        // Through the loader: page 1.
        assert_eq!(load_bytes(&pdf, None).unwrap().w, 300);
    }

    /// QA 2026-11-11: an SVG that names a picture file of this computer draws
    /// nothing for it (it once drew the file in).
    #[test]
    fn an_svg_does_not_read_files_of_this_computer() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("secret.png");
        crate::formats::save(&png, &Image::new(40, 40, [200, 10, 10]), None).unwrap();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="40"><image width="40" height="40" xlink:href="{}"/></svg>"##,
            png.display()
        );
        let (img, cover) = render_svg(svg.as_bytes(), 40).unwrap();
        assert!(!img.px.contains(&[200, 10, 10]), "the file was drawn in");
        assert!(
            cover.is_some_and(|m| m.data.iter().all(|&a| a == 0)),
            "nothing was drawn"
        );
    }

    /// QA 2026-11-11: damaged files (cut short, bytes changed) of both kinds
    /// are drawn or refused, never a panic and never slow.
    #[test]
    fn damaged_drawings_and_pages_are_refused_not_fatal() {
        let pages = [
            Image::new(120, 80, [200, 30, 30]),
            Image::new(60, 90, [30, 30, 200]),
        ];
        let pdf = super::super::pdf::write(&pages, 100.0, 80).unwrap();
        let mut seed = 0x2545f4914f6cdd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let started = std::time::Instant::now();
        for src in [pdf.as_slice(), SVG] {
            for cut in [
                0usize,
                1,
                7,
                40,
                src.len() / 3,
                src.len() / 2,
                src.len() - 1,
            ] {
                let part = &src[..cut.min(src.len())];
                let _ = pdf_pages(part);
                let _ = render_pdf(part, 0, Some(64));
                let _ = render_svg(part, 64);
            }
            for _ in 0..30 {
                let mut f = src.to_vec();
                for _ in 0..4 {
                    let at = (next() as usize) % f.len().min(3000);
                    f[at] = (next() % 256) as u8;
                }
                let _ = pdf_pages(&f);
                let _ = render_pdf(&f, 0, Some(64));
                let _ = render_svg(&f, 64);
            }
        }
        assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    }
}
