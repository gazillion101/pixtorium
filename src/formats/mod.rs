//! File format readers and writers. BMP, GIF, TIFF, JPEG and TARGA come
//! from the `image` crate, while PCX, EPS and the rest of the submodules
//! are implemented here.

#[cfg(not(target_arch = "wasm32"))]
mod avif;
mod avif_write;
mod crx_codec;
#[cfg(test)]
mod crx_vectors;
pub mod descriptor;
mod eps;
mod exr;
pub mod gainmap;
mod heic;
pub mod icc;
pub mod metadata;
pub mod ora;
mod pcx;
pub mod pdf;
pub mod presets;
pub mod psd;
mod psd_adjust;
mod psd_paint;
pub(crate) mod psd_style;
mod raf_compressed;
mod raw;
mod raw_arw;
mod raw_cr2;
mod raw_cr3;
mod raw_crx;
mod raw_fit;
mod raw_nef;
mod raw_orf;
mod raw_raf;
mod raw_rw2;
pub mod vector;

use std::path::Path;

use crate::core::{Image, checked_area};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bmp,
    Gif,
    Tiff,
    Jpeg,
    Targa,
    Pcx,
    Png,
    Eps,
    WebP,
    /// F-25: OpenEXR, light as half floats.
    Exr,
    /// F-26: AVIF, written on the desktop (read there, F-23).
    Avif,
    /// F-28: AVIF that is HDR itself (10 bits, PQ), for a picture with
    /// light; offered by Export only, so not in `ALL` (same extension).
    AvifHdr,
    /// UX-236: the picture as Triangulate's triangles (written only).
    Svg,
    /// UX-325: the picture traced into shapes (written only); .svg's
    /// first choice.
    SvgShapes,
}

impl Format {
    #[cfg(not(target_arch = "wasm32"))]
    pub const ALL: [Format; 13] = [
        Format::Tiff,
        Format::Pcx,
        Format::Bmp,
        Format::Gif,
        Format::Jpeg,
        Format::Targa,
        Format::Png,
        Format::WebP,
        Format::Avif,
        Format::Exr,
        Format::Eps,
        Format::SvgShapes,
        Format::Svg,
    ];

    /// Every format, as the browser build offers them (no AVIF).
    #[cfg(target_arch = "wasm32")]
    pub const ALL: [Format; 12] = [
        Format::Tiff,
        Format::Pcx,
        Format::Bmp,
        Format::Gif,
        Format::Jpeg,
        Format::Targa,
        Format::Png,
        Format::WebP,
        Format::Exr,
        Format::Eps,
        Format::SvgShapes,
        Format::Svg,
    ];

    /// The format's description for file dialogs.
    /// The description as the interface shows it.
    pub fn ui_description(self) -> &'static str {
        crate::i18n::tr(self.description())
    }

    pub fn description(self) -> &'static str {
        match self {
            Format::Bmp => crate::i18n::n_("Windows Bitmap"),
            Format::Gif => crate::i18n::n_("CompuServe GIF"),
            Format::Tiff => crate::i18n::n_("TIFF"),
            Format::Jpeg => crate::i18n::n_("JPEG"),
            Format::Targa => crate::i18n::n_("TARGA"),
            Format::Pcx => crate::i18n::n_("ZSoft PaintBrush PCX"),
            Format::Png => crate::i18n::n_("PNG"),
            Format::Eps => crate::i18n::n_("PostScript EPI"),
            Format::WebP => crate::i18n::n_("WebP"),
            Format::Exr => crate::i18n::n_("OpenEXR"),
            Format::Avif => crate::i18n::n_("AVIF"),
            Format::AvifHdr => crate::i18n::n_("AVIF, HDR (10 bits)"),
            Format::Svg => crate::i18n::n_("SVG, as triangles"),
            Format::SvgShapes => crate::i18n::n_("SVG, as traced shapes"),
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Bmp => &["bmp", "dib"],
            Format::Gif => &["gif"],
            Format::Tiff => &["tif", "tiff"],
            Format::Jpeg => &["jpg", "jpeg"],
            Format::Targa => &["tga"],
            Format::Pcx => &["pcx"],
            Format::Png => &["png"],
            Format::Eps => &["eps", "epi"],
            Format::WebP => &["webp"],
            Format::Exr => &["exr"],
            Format::Avif | Format::AvifHdr => &["avif"],
            Format::Svg | Format::SvgShapes => &["svg"],
        }
    }

    pub fn can_read(self) -> bool {
        !matches!(
            self,
            Format::Eps | Format::Svg | Format::SvgShapes | Format::AvifHdr
        )
    }

    pub fn from_path(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Format::ALL
            .into_iter()
            .find(|f| f.extensions().contains(&ext.as_str()))
    }

    fn image_format(self) -> Option<image::ImageFormat> {
        Some(match self {
            Format::Bmp => image::ImageFormat::Bmp,
            Format::Gif => image::ImageFormat::Gif,
            Format::Tiff => image::ImageFormat::Tiff,
            Format::Jpeg => image::ImageFormat::Jpeg,
            Format::Targa => image::ImageFormat::Tga,
            Format::Png => image::ImageFormat::Png,
            Format::WebP => image::ImageFormat::WebP,
            Format::Exr => image::ImageFormat::OpenExr,
            _ => return None,
        })
    }
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Image(image::ImageError),
    UnknownFormat,
    Unsupported(String),
    /// UX-376: a picture past the size limit, as its width and height.
    TooLarge(usize, usize),
    Corrupt(String),
    /// F-2: a format we recognize but cannot open yet, with what to do.
    NotYet(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Image(e) => write!(f, "{e}"),
            Error::UnknownFormat => write!(f, "Unknown file format"),
            Error::Unsupported(s) => write!(f, "Unsupported sub format: {s}"),
            Error::TooLarge(w, h) => write!(f, "{}", too_large_text(*w, *h)),
            Error::Corrupt(s) => write!(f, "Error in image file structure: {s}"),
            Error::NotYet(s) => write!(f, "{s}"),
        }
    }
}

/// UX-376: the sentence for a picture past the limit, in English (it is
/// remembered, so the interface shows it in the person's language).
pub fn too_large_text(w: usize, h: usize) -> String {
    if w == 0 || h == 0 {
        return crate::i18n::n_("Width and height must be at least 1 pixel.").to_string();
    }
    crate::i18n::en_args(
        "A picture can have at most {max} megapixels; {w} × {h} would be {mp}.",
        &[
            ("max", &(crate::core::MAX_PIXELS / 1_000_000)),
            ("w", &w),
            ("h", &h),
            ("mp", &w.saturating_mul(h).div_ceil(1_000_000)),
        ],
    )
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<image::ImageError> for Error {
    fn from(e: image::ImageError) -> Self {
        Error::Image(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// F-16: the largest file Pixtorium reads.
pub const MAX_FILE_BYTES: u64 = 2 << 30;

/// F-16: what is said of a path that is not an ordinary file.
pub const NOT_A_FILE: &str =
    crate::i18n::n_("it is not an ordinary file (a folder, a device or a pipe)");

/// F-16: the end of what is said of a file too big to read.
pub const FILE_TOO_BIG: &str = "more than Pixtorium opens";

fn file_too_big(len: u64) -> std::io::Error {
    let gb = |n: u64| n as f64 / (1u64 << 30) as f64;
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        crate::i18n::en_args(
            "the file is {size} GB, more than Pixtorium opens ({max} GB at most)",
            &[
                ("size", &format!("{:.1}", gb(len))),
                ("max", &format!("{}", gb(MAX_FILE_BYTES))),
            ],
        ),
    )
}

/// F-16: reads a file to open: only an ordinary file (never a device or a
/// pipe, which may never end), of at most [`MAX_FILE_BYTES`], and never
/// more than that even if it grows while being read.
pub fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            NOT_A_FILE,
        ));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(file_too_big(meta.len()));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(file_too_big(bytes.len() as u64));
    }
    Ok(bytes)
}

/// F-16: bytes already read (a file given by the browser) are refused
/// past the same size.
pub fn check_size(len: usize) -> std::io::Result<()> {
    if len as u64 > MAX_FILE_BYTES {
        return Err(file_too_big(len as u64));
    }
    Ok(())
}

/// Load any supported image as 24-bit RGB.
pub fn load(path: &Path) -> Result<Image> {
    load_bytes(&read_file(path)?, Format::from_path(path))
}

/// The start of an error that says a format is known but not opened yet.
pub const NOT_YET: &str = "can't be opened yet";

/// Is this an AVIF file, by its brand (not by its name)?
pub fn is_avif_file(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && matches!(&bytes[8..12], b"avif" | b"avis")
}

/// F-2: formats people meet that Pixtorium recognizes but cannot
/// open, with what to do instead.
pub fn not_yet(bytes: &[u8]) -> Option<&'static str> {
    let brand = (bytes.len() >= 12 && &bytes[4..8] == b"ftyp").then(|| &bytes[8..12]);
    match brand {
        // HEIC (the iPhone's) opens, see `heic`; what is left of the HEIF
        // family is a picture in a coding that is not read.
        Some(b"mif1" | b"msf1") => {
            return Some(crate::i18n::n_(
                "This HEIF picture's coding can't be opened yet. Export it as JPEG or PNG from the program that made it (on an iPhone: Share › Save as JPEG, or Settings › Camera › Formats › Most Compatible), then open that.",
            ));
        }
        Some(b"avif" | b"avis") => {
            return Some(crate::i18n::n_(
                "AVIF pictures can't be opened yet. Save it as JPEG, PNG or WebP (any browser or photo app can), then open that.",
            ));
        }
        _ => {}
    }
    // Camera RAW files, by content: Canon CR2 (a TIFF with "CR" at 8), CR3
    // (an ISO file of brand crx), Olympus ORF, Panasonic RW2.
    let tiff_le = bytes.starts_with(b"II*\0");
    let raw = (tiff_le && bytes.len() >= 11 && &bytes[8..10] == b"CR" && bytes[10] != 2)
        || (brand == Some(b"crx ") && raw_cr3::embedded_size(bytes).is_none())
        || bytes.starts_with(b"IIRO")
        || bytes.starts_with(b"IIRS")
        || bytes.starts_with(b"MMOR")
        || bytes.starts_with(b"IIU\0");
    if raw {
        return Some(crate::i18n::n_(
            "Camera RAW files can't be opened yet, except DNG, Canon CR2, Nikon NEF, Sony ARW, Fujifilm RAF, Panasonic RW2 and Olympus ORF. Convert it to DNG with Adobe's free DNG Converter, or export a JPEG or TIFF from your camera's own software (or set the camera to shoot JPEG too), then open that.",
        ));
    }
    if bytes.starts_with(&[0xFF, 0x0A]) || bytes.starts_with(b"\0\0\0\x0cJXL ") {
        return Some(crate::i18n::n_(
            "JPEG XL pictures can't be opened yet. Save it as JPEG or PNG, then open that.",
        ));
    }
    None
}

/// F-11: the TIFF reader refuses an indexed-color (palette) file with a
/// message about "RGBPalette"; 8-bit ones are opened by [`decode`] through
/// [`palette_tiff_as_gray`], the rest say what they are and what to do.
fn palette_tiff(e: image::ImageError) -> Error {
    if e.to_string().contains("RGBPalette") {
        Error::NotYet(
            "Indexed-color (palette) TIFF files with fewer than 8 bits per pixel can't be opened yet. Save the picture as an RGB TIFF or a PNG in the program that made it, then open that.",
        )
    } else {
        Error::Image(e)
    }
}

/// F-11: an 8-bit palette TIFF, rewritten so the reader decodes its
/// indices as 8-bit gray, and its color map as RGB per index. The first
/// directory's PhotometricInterpretation (tag 262, 3 = palette) is set to 1
/// (BlackIsZero) in a copy of the bytes; everything else (compression,
/// strips or tiles, byte order, orientation) is the reader's business.
/// `None` for anything but an 8-bit palette TIFF.
fn palette_tiff_as_gray(bytes: &[u8]) -> Option<(Vec<u8>, Vec<crate::core::Rgb>)> {
    let le = match bytes.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<usize> {
        let b: [u8; 2] = bytes.get(o..o + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        } as usize)
    };
    let u32_at = |o: usize| -> Option<usize> {
        let b: [u8; 4] = bytes.get(o..o + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        } as usize)
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = u32_at(4)?;
    let n = u16_at(ifd)?;
    let (mut photometric, mut bits, mut samples, mut map) = (None, None, 1, None);
    for i in 0..n {
        let e = ifd + 2 + i * 12;
        let (tag, kind, count) = (u16_at(e)?, u16_at(e + 2)?, u32_at(e + 4)?);
        // A SHORT with one value sits in the entry itself.
        let short = |o: usize| if kind == 3 { u16_at(o) } else { None };
        match tag {
            262 => photometric = Some((e + 8, short(e + 8)?)),
            258 if count == 1 => bits = short(e + 8),
            277 => samples = short(e + 8)?,
            320 if kind == 3 && count == 3 * 256 => map = Some(u32_at(e + 8)?),
            _ => {}
        }
    }
    let (at, photometric) = photometric?;
    if photometric != 3 || bits? != 8 || samples != 1 {
        return None;
    }
    let map = map?;
    let palette = (0..256)
        .map(|i| {
            Some([
                (u16_at(map + 2 * i)? >> 8) as u8,
                (u16_at(map + 2 * (256 + i))? >> 8) as u8,
                (u16_at(map + 2 * (512 + i))? >> 8) as u8,
            ])
        })
        .collect::<Option<Vec<_>>>()?;
    let mut gray = bytes.to_vec();
    let one = if le { [1u8, 0] } else { [0u8, 1] };
    gray[at..at + 2].copy_from_slice(&one);
    Some((gray, palette))
}

/// Decodes with the `image` crate, within size limits. An 8-bit palette
/// TIFF (F-11) goes through [`palette_tiff_as_gray`] and comes back RGB.
fn decode(bytes: &[u8], hint: Option<Format>) -> Result<image::DynamicImage> {
    match decode_plain(bytes, hint) {
        Err(Error::NotYet(why)) if why.starts_with("Indexed-color (palette) TIFF") => {
            let Some((gray, palette)) = palette_tiff_as_gray(bytes) else {
                return Err(Error::NotYet(why));
            };
            let indices = decode_plain(&gray, hint)?.to_luma8();
            let (w, h) = (indices.width(), indices.height());
            let rgb: Vec<u8> = indices
                .pixels()
                .flat_map(|p| palette[p[0] as usize])
                .collect();
            let rgb = image::RgbImage::from_raw(w, h, rgb)
                .ok_or_else(|| Error::Corrupt("palette TIFF size".into()))?;
            Ok(image::DynamicImage::ImageRgb8(rgb))
        }
        other => other,
    }
}

/// Decodes with the `image` crate, within size limits. The content is
/// sniffed first, like the converters' MAGIC export; `hint` (usually from
/// the file name) is the fallback.
fn decode_plain(bytes: &[u8], hint: Option<Format>) -> Result<image::DynamicImage> {
    let (mut img, to_srgb) = decode_parts(bytes, hint)?;
    if let Some(t) = to_srgb.filter(|_| icc::converts()) {
        img = t.apply(img);
    }
    Ok(img)
}

/// [`decode_plain`], with the conversion to sRGB (F-4) left to the caller.
fn decode_parts(
    bytes: &[u8],
    hint: Option<Format>,
) -> Result<(image::DynamicImage, Option<icc::ToSrgb>)> {
    // F-14: iPhone and other phone pictures.
    if heic::is_heic(bytes) {
        return Ok((heic::decode(bytes)?, None));
    }
    // F-25: OpenEXR, as a flat picture (its light cut at white).
    if exr::is_exr(bytes) {
        return Ok((exr::decode_flat(bytes)?, None));
    }
    // F-23: AVIF (the desktop; the browser build says it is not read).
    #[cfg(not(target_arch = "wasm32"))]
    if avif::is_avif(bytes) {
        return avif::decode(bytes);
    }
    if let Some(why) = not_yet(bytes) {
        return Err(Error::NotYet(why));
    }
    let fmt = image::guess_format(bytes)
        .ok()
        .or_else(|| hint.and_then(Format::image_format));
    let Some(fmt) = fmt else {
        return Err(Error::UnknownFormat);
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(65_535);
    limits.max_image_height = Some(65_535);
    reader.limits(limits);
    let (w, h) = reader.into_dimensions().map_err(palette_tiff)?;
    if checked_area(w as usize, h as usize).is_none() {
        return Err(Error::TooLarge(w as usize, h as usize));
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    // F-1: a photo opens the way up its camera recorded (EXIF orientation).
    let mut decoder = reader.into_decoder().map_err(palette_tiff)?;
    let orientation = image::ImageDecoder::orientation(&mut decoder)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    // F-4: an embedded Adobe RGB / Display P3 profile is converted to sRGB.
    let to_srgb = image::ImageDecoder::icc_profile(&mut decoder)
        .ok()
        .flatten()
        .or_else(|| {
            // The TIFF reader misses a profile typed UNDEFINED.
            (fmt == image::ImageFormat::Tiff)
                .then(|| icc::tiff_profile(bytes))
                .flatten()
        })
        .and_then(|p| icc::ToSrgb::from_profile(&p));
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(palette_tiff)?;
    img.apply_orientation(orientation);
    Ok((img, to_srgb))
}

/// W-23: a picture's size from its header alone, without decoding it, so
/// a picture too large to hold is refused before its pixels take memory;
/// `None` where the header does not say (then the picture is decoded).
pub fn dimensions(bytes: &[u8], hint: Option<Format>) -> Option<(usize, usize)> {
    if psd::is_psd(bytes) {
        // Signature, version, 6 reserved bytes, channels; then height and
        // width, big-endian.
        let n = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        return Some((n(18)? as usize, n(14)? as usize));
    }
    if ora::is_ora(bytes) || heic::is_heic(bytes) {
        return None;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if avif::is_avif(bytes) {
        return None;
    }
    let fmt = image::guess_format(bytes)
        .ok()
        .or_else(|| hint.and_then(Format::image_format))?;
    let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt)
        .into_dimensions()
        .ok()?;
    Some((w as usize, h as usize))
}

/// Decode an image from memory as 24-bit RGB.
pub fn load_bytes(bytes: &[u8], hint: Option<Format>) -> Result<Image> {
    // #651: an SVG drawing or the first page of a PDF, drawn as a picture.
    if vector::is_pdf(bytes) {
        return vector::render_pdf(bytes, 0, None);
    }
    if vector::is_svg(bytes) {
        return Ok(vector::render_svg(bytes, vector::SVG_SIDE)?.0);
    }
    if psd::is_psd(bytes) {
        return Ok(psd::decode(bytes)?.0.flattened());
    }
    if pcx::is_pcx(bytes) {
        return pcx::decode(bytes);
    }
    if raw::is_dng(bytes) {
        return raw::decode_dng(bytes);
    }
    if raw_cr2::is_cr2(bytes) {
        return raw_cr2::decode_cr2(bytes);
    }
    if raw_nef::is_nef(bytes) {
        return raw_nef::decode_nef(bytes);
    }
    if raw_arw::is_arw(bytes) {
        return raw_arw::decode_arw(bytes);
    }
    if raw_rw2::is_rw2(bytes) {
        return raw_rw2::decode_rw2(bytes);
    }
    if raw_orf::is_orf(bytes) {
        return raw_orf::decode_orf(bytes);
    }
    if raw_raf::is_raf(bytes) {
        return raw_raf::decode_raf(bytes);
    }
    if let Some(img) = raw_cr3::decode_cr3(bytes) {
        return img;
    }
    Ok(Image::from_rgb_image(&decode(bytes, hint)?.to_rgb8()))
}

/// Decodes with transparency: the color and, if the file has any
/// transparent pixels, its coverage.
pub fn load_bytes_rgba(
    bytes: &[u8],
    hint: Option<Format>,
) -> Result<(Image, Option<crate::core::Mask>)> {
    if vector::is_pdf(bytes) {
        return Ok((vector::render_pdf(bytes, 0, None)?, None));
    }
    if vector::is_svg(bytes) {
        return vector::render_svg(bytes, vector::SVG_SIDE);
    }
    if psd::is_psd(bytes) {
        return Ok((psd::decode(bytes)?.0.flattened(), None));
    }
    if pcx::is_pcx(bytes) {
        return Ok((pcx::decode(bytes)?, None));
    }
    if raw::is_dng(bytes) {
        return Ok((raw::decode_dng(bytes)?, None));
    }
    if raw_cr2::is_cr2(bytes) {
        return Ok((raw_cr2::decode_cr2(bytes)?, None));
    }
    if raw_nef::is_nef(bytes) {
        return Ok((raw_nef::decode_nef(bytes)?, None));
    }
    if raw_arw::is_arw(bytes) {
        return Ok((raw_arw::decode_arw(bytes)?, None));
    }
    if raw_rw2::is_rw2(bytes) {
        return Ok((raw_rw2::decode_rw2(bytes)?, None));
    }
    if raw_orf::is_orf(bytes) {
        return Ok((raw_orf::decode_orf(bytes)?, None));
    }
    if raw_raf::is_raf(bytes) {
        return Ok((raw_raf::decode_raf(bytes)?, None));
    }
    if let Some(img) = raw_cr3::decode_cr3(bytes) {
        return Ok((img?, None));
    }
    let decoded = decode(bytes, hint)?;
    if !decoded.color().has_alpha() {
        return Ok((Image::from_rgb_image(&decoded.to_rgb8()), None));
    }
    let rgba = decoded.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let alpha: Vec<u8> = rgba.pixels().map(|p| p[3]).collect();
    // Color as stored (not blended onto anything).
    let px = rgba.pixels().map(|p| [p[0], p[1], p[2]]).collect();
    let img = Image { w, h, px };
    if alpha.iter().all(|&a| a == 255) {
        return Ok((img, None));
    }
    Ok((img, Some(crate::core::Mask { w, h, data: alpha })))
}

/// The sensor data of a camera RAW file of any kind read (F-6), or `None`
/// for another file.
fn read_raw(bytes: &[u8]) -> Option<Result<raw::Raw>> {
    Some(if raw::is_dng(bytes) {
        raw::read_dng(bytes)
    } else if raw_cr2::is_cr2(bytes) {
        raw_cr2::read_cr2(bytes)
    } else if raw_nef::is_nef(bytes) {
        raw_nef::read_nef(bytes)
    } else if raw_arw::is_arw(bytes) {
        raw_arw::read_arw(bytes)
    } else if raw_rw2::is_rw2(bytes) {
        raw_rw2::read_rw2(bytes)
    } else if raw_orf::is_orf(bytes) {
        raw_orf::read_orf(bytes)
    } else if raw_raf::is_raf(bytes) {
        raw_raf::read_raf(bytes)
    } else if raw_cr3::is_cr3(bytes) {
        // F-6h: a CR3 whose sensor data is refused is not raw here; F-6g
        // opens it from the camera's JPEG.
        return raw_crx::read_cr3(bytes).ok().map(Ok);
    } else {
        return None;
    })
}

/// L-110: a PNG or TIFF with more than 8 bits per channel as its 8-bit
/// picture, coverage and the fractions that make it 16 bits; `None` for any
/// other file (opened the usual way). The embedded profile (F-4) is applied
/// at 16 bits.
pub fn load_deep(
    bytes: &[u8],
    hint: Option<Format>,
) -> Result<Option<(Image, Option<crate::core::Mask>, crate::depth::Deep)>> {
    // #304: a camera RAW file is developed to 16 bits.
    if let Some(raw) = read_raw(bytes) {
        let (picture, deep) = raw::develop_deep(&raw?);
        return Ok(Some((picture, None, deep)));
    }
    let special =
        psd::is_psd(bytes) || pcx::is_pcx(bytes) || ora::is_ora(bytes) || heic::is_heic(bytes);
    if special || deep_color(bytes, hint).is_none() {
        return Ok(None);
    }
    let (img, to_srgb) = decode_parts(bytes, hint)?;
    let has_alpha = img.color().has_alpha();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let (mut samples, alpha): (Vec<crate::depth::Rgb16>, Vec<u8>) = if has_alpha {
        let rgba = img.into_rgba16();
        (
            rgba.pixels().map(|p| [p[0], p[1], p[2]]).collect(),
            rgba.pixels().map(|p| (p[3] >> 8) as u8).collect(),
        )
    } else {
        let rgb = img.into_rgb16();
        (rgb.pixels().map(|p| p.0).collect(), Vec::new())
    };
    if let Some(t) = to_srgb.filter(|_| icc::converts()) {
        for p in &mut samples {
            *p = t.pixel16(*p);
        }
    }
    let (picture, deep) = crate::depth::Deep::from_u16(w, h, &samples);
    let alpha = (has_alpha && alpha.iter().any(|&a| a != 255)).then_some(crate::core::Mask {
        w,
        h,
        data: alpha,
    });
    Ok(Some((picture, alpha, deep)))
}

/// Can `format` store transparency?
pub fn keeps_transparency(format: Format) -> bool {
    matches!(
        format,
        Format::Png | Format::WebP | Format::Tiff | Format::Gif | Format::Exr | Format::Avif
    )
}

/// Encodes color with coverage (PNG, WebP, TIFF).
pub fn encode_rgba(img: &Image, alpha: &crate::core::Mask, format: Format) -> Result<Vec<u8>> {
    if format == Format::Exr {
        return exr::encode_flat(img, Some(alpha));
    }
    if matches!(format, Format::Avif | Format::AvifHdr) {
        return avif_bytes(img, Some(alpha), 80, None);
    }
    let raw: Vec<u8> = img
        .px
        .iter()
        .zip(&alpha.data)
        .flat_map(|(p, a)| [p[0], p[1], p[2], *a])
        .collect();
    let rgba = image::RgbaImage::from_raw(img.w as u32, img.h as u32, raw)
        .ok_or_else(|| Error::Unsupported("size".into()))?;
    let f = format
        .image_format()
        .filter(|_| keeps_transparency(format))
        .ok_or(Error::UnknownFormat)?;
    if f == image::ImageFormat::Png {
        return png_bytes(rgba.as_raw(), img.w, img.h, image::ExtendedColorType::Rgba8);
    }
    if f == image::ImageFormat::Tiff {
        return encode_tiff(img, Some(alpha));
    }
    let mut out = std::io::Cursor::new(Vec::new());
    if f == image::ImageFormat::Gif {
        // A GIF has one transparent color: coverage under half is clear,
        // the rest is solid.
        let mut rgba = rgba;
        for p in rgba.pixels_mut() {
            p[3] = if p[3] < 128 { 0 } else { 255 };
        }
        rgba.write_to(&mut out, f)?;
        return Ok(out.into_inner());
    }
    rgba.write_to(&mut out, f)?;
    Ok(out.into_inner())
}

/// F-12: a lossy WebP at `quality` (1..99; 100 is the lossless file
/// [`encode`] writes), with transparency when `alpha` is given. The encoder
/// is pure Rust, so the web build has it too.
pub fn encode_webp(img: &Image, alpha: Option<&crate::core::Mask>, quality: u8) -> Result<Vec<u8>> {
    if quality >= 100 {
        return match alpha {
            Some(a) => encode_rgba(img, a, Format::WebP),
            None => encode(img, Format::WebP),
        };
    }
    let opts = oxideav_webp::EncodeOptions::new().with_quality(quality.max(1) as f32);
    let (w, h) = (img.w as u32, img.h as u32);
    let raw: Vec<u8> = img.px.iter().flat_map(|p| *p).collect();
    // Only the encoder's lossy color path is used: its lossless one (which
    // would also carry the alpha) fails on some pictures. On the desktop a
    // failure inside it is caught and reported, not a crash.
    let encode = || oxideav_webp::encode_rgb8(w, h, &raw, &opts);
    #[cfg(not(target_arch = "wasm32"))]
    let color = std::panic::catch_unwind(std::panic::AssertUnwindSafe(encode))
        .map_err(|_| Error::Unsupported("WebP: the encoder failed on this picture".into()))?;
    #[cfg(target_arch = "wasm32")]
    let color = encode();
    let color = color.map_err(|e| Error::Unsupported(format!("WebP: {e}")))?;
    match alpha {
        Some(a) => webp_with_alpha(&color, &a.data, w, h),
        None => Ok(color),
    }
}

/// A WebP file made of the lossy `VP8 ` chunk of `color` (a plain WebP
/// file) and the `alpha` plane as an uncompressed `ALPH` chunk, in the
/// extended (`VP8X`) container: transparency for a lossy export without
/// the encoder's lossless path.
fn webp_with_alpha(color: &[u8], alpha: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let bad = || Error::Unsupported("WebP: no VP8 chunk".into());
    // The 'VP8 ' chunk, header included, after "RIFF" size "WEBP".
    let at = 12;
    if color.len() < at + 8 || &color[at..at + 4] != b"VP8 " {
        return Err(bad());
    }
    let n = u32::from_le_bytes(color[at + 4..at + 8].try_into().unwrap()) as usize;
    let vp8 = color.get(at..at + 8 + n + (n & 1)).ok_or_else(bad)?;
    let chunk = |id: &[u8; 4], payload: &[u8], out: &mut Vec<u8>| {
        out.extend_from_slice(id);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            out.push(0);
        }
    };
    let mut body = Vec::with_capacity(4 + 18 + 9 + alpha.len() + vp8.len());
    body.extend_from_slice(b"WEBP");
    let mut vp8x = vec![0x10, 0, 0, 0]; // flags: alpha
    vp8x.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
    vp8x.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
    chunk(b"VP8X", &vp8x, &mut body);
    let head = body.clone();
    let file = |alph: &[u8]| {
        let mut body = head.clone();
        chunk(b"ALPH", alph, &mut body);
        body.extend_from_slice(vp8);
        let mut out = Vec::with_capacity(body.len() + 8);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    };
    // the plane compressed (WebP's lossless coding), kept only when it
    // reads back exactly; else raw bytes.
    if let Some(packed) = packed_alpha(alpha, w, h) {
        let out = file(&packed);
        if oxideav_webp::decode_alpha_plane(&out)
            .ok()
            .flatten()
            .as_deref()
            == Some(alpha)
        {
            return Ok(out);
        }
    }
    let mut alph = Vec::with_capacity(alpha.len() + 1);
    alph.push(0); // no pre-processing, no filtering, raw bytes
    alph.extend_from_slice(alpha);
    Ok(file(&alph))
}

/// an `ALPH` payload with the plane in WebP's lossless coding (in the
/// green channel, the VP8L stream without its 5-byte header), or None if
/// the encoder fails.
fn packed_alpha(alpha: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let argb: Vec<u32> = alpha
        .iter()
        .map(|&a| 0xff00_0000 | (a as u32) << 8)
        .collect();
    let encode = || oxideav_webp::encode_vp8l_argb_with(&argb, w, h, false);
    #[cfg(not(target_arch = "wasm32"))]
    let stream = std::panic::catch_unwind(std::panic::AssertUnwindSafe(encode)).ok()?;
    #[cfg(target_arch = "wasm32")]
    let stream = encode();
    let stream = stream.ok()?;
    // The VP8L header: signature 0x2f, then 14 + 14 + 1 + 3 bits (5 bytes).
    let body = stream.get(5..).filter(|_| stream.first() == Some(&0x2f))?;
    let mut alph = Vec::with_capacity(body.len() + 1);
    alph.push(1); // lossless compression, no filtering
    alph.extend_from_slice(body);
    Some(alph)
}

/// F-12: a TIFF compressed with Deflate and the horizontal predictor
/// (about 40 % smaller for a photo; it was written uncompressed), with an
/// alpha channel when `alpha` is given.
fn encode_tiff(img: &Image, alpha: Option<&crate::core::Mask>) -> Result<Vec<u8>> {
    use tiff::encoder::{Compression, TiffEncoder, colortype, compression::DeflateLevel};
    let bad = |e: tiff::TiffError| Error::Unsupported(format!("TIFF: {e}"));
    let mut out = std::io::Cursor::new(Vec::new());
    let (w, h) = (img.w as u32, img.h as u32);
    let mut enc = TiffEncoder::new(&mut out)
        .map_err(bad)?
        .with_compression(Compression::Deflate(DeflateLevel::Balanced))
        .with_predictor(tiff::tags::Predictor::Horizontal);
    match alpha {
        Some(a) => {
            let raw: Vec<u8> = img
                .px
                .iter()
                .zip(&a.data)
                .flat_map(|(p, a)| [p[0], p[1], p[2], *a])
                .collect();
            enc.write_image::<colortype::RGBA8>(w, h, &raw)
                .map_err(bad)?;
        }
        None => {
            let raw: Vec<u8> = img.px.iter().flat_map(|p| *p).collect();
            enc.write_image::<colortype::RGB8>(w, h, &raw)
                .map_err(bad)?;
        }
    }
    Ok(out.into_inner())
}

/// JPEG at a chosen quality (1..100).
pub fn encode_jpeg(img: &Image, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
    img.to_rgb_image().write_with_encoder(enc)?;
    Ok(out)
}

/// Save in the format chosen by `format` (or the file extension).
/// Opens a file as layers: OpenRaster keeps its layers, other formats are
/// one layer.
pub fn open_layers(path: &Path) -> Result<crate::engine::layers::Stack> {
    let bytes = read_file(path)?;
    open_layers_bytes(&bytes, Format::from_path(path))
}

pub fn open_layers_bytes(
    bytes: &[u8],
    hint: Option<Format>,
) -> Result<crate::engine::layers::Stack> {
    Ok(open_layers_noted(bytes, hint)?.0)
}

/// [`open_layers`], with notes on what could not be kept (Photoshop
/// features Pixtorium doesn't have).
pub fn open_layers_path_noted(path: &Path) -> Result<(crate::engine::layers::Stack, Vec<String>)> {
    let bytes = read_file(path)?;
    open_layers_noted(&bytes, Format::from_path(path))
}

pub fn open_layers_noted(
    bytes: &[u8],
    hint: Option<Format>,
) -> Result<(crate::engine::layers::Stack, Vec<String>)> {
    if psd::is_psd(bytes) {
        return psd::decode(bytes);
    }
    if ora::is_ora(bytes) {
        return ora::decode_noted(bytes);
    }
    let mut stack = open_flat_or_ora(bytes, hint)?;
    // F-13: the photo's details ride along, to be written back on save.
    stack.metadata = metadata::read(bytes);
    let mut notes = Vec::new();
    if let Some(kind) = cut_short(bytes) {
        // The decoder shows what it could read; say that it is only part
        // (docs/requirements/usability.md, UX-18).
        notes.push(crate::i18n::en_args(
            "This {kind} file is incomplete (it was cut short): the part that could be read is shown.",
            &[("kind", &kind)],
        ));
    }
    if raw_cr3::is_cr3(bytes)
        && stack.layers.first().is_some_and(|l| l.deep.is_none())
        && let Some((w, h)) = raw_cr3::embedded_size(bytes)
    {
        // F-6g: only for a file whose sensor data the reader refused (F-6h).
        notes.push(crate::i18n::en_args(
            "This Canon CR3 file is shown as the camera's own JPEG ({w} × {h}, 8 bits, as the camera processed it); its sensor data could not be read.",
            &[("w", &w), ("h", &h)],
        ));
    }
    // #651: a drawing or a page is a picture of pixels from now on.
    if vector::is_svg(bytes) {
        notes.push(crate::i18n::en_args(
            "This SVG drawing is drawn as a picture of {w} × {h} pixels; saving makes a picture of pixels, not a drawing, so keep your file.",
            &[("w", &stack.w), ("h", &stack.h)],
        ));
    }
    if vector::is_pdf(bytes) {
        let pages = vector::pdf_pages(bytes).unwrap_or(1);
        if pages > 1 {
            notes.push(crate::i18n::en_args(
                "This PDF has {pages} pages; Pixtorium opens the first one as a picture, and the assistant can open another page. Saving makes a picture, so keep your file.",
                &[("pages", &pages)],
            ));
        } else {
            notes.push(crate::i18n::en_args(
                "This PDF page is drawn as a picture of {w} × {h} pixels; saving makes a picture, so keep your file.",
                &[("w", &stack.w), ("h", &stack.h)],
            ));
        }
    }
    let pages = icc::tiff_pages(bytes);
    if pages > 1 {
        // F-3: only the first page is read.
        notes.push(crate::i18n::en_args(
            "This TIFF has {pages} pages; Pixtorium opens the first one. Saving makes it a single-page file, so save under another name to keep the others.",
            &[("pages", &pages)],
        ));
    }
    if let Some((kind, frames)) = animation(bytes) {
        // F-3.
        notes.push(crate::i18n::en_args(
            "This {kind} is an animation of {frames} frames; Pixtorium opens the first one. Saving makes it a still picture, so save under another name to keep the animation.",
            &[("kind", &kind), ("frames", &frames)],
        ));
    }
    // The note for a picture that holds light: a gain-map photo (F-20), or an
    // HDR AVIF (F-27).
    #[cfg(not(target_arch = "wasm32"))]
    let hdr_avif = (avif::is_avif(bytes) && avif::is_hdr(bytes)).then_some("AVIF");
    #[cfg(target_arch = "wasm32")]
    let hdr_avif: Option<&str> = None;
    if let Some(kind) = gainmap::detect(bytes).or(hdr_avif) {
        if stack.has_light() {
            // F-20: opened with its light.
            notes.push(crate::i18n::en_args(
                "This {kind} is an HDR photo: Pixtorium opened it with its HDR light, brighter than white where the photo is (Image › Mode › 32 Bits/Channel), shown at white on this screen. Saving it as JPEG keeps the HDR (Ultra HDR).",
                &[("kind", &kind)],
            ));
        } else {
            // F-19: the HDR part is not read.
            notes.push(crate::i18n::en_args(
                "This {kind} is an HDR photo (it has a gain map, which HDR screens use to show its highlights brighter). Pixtorium opens and edits its standard picture; saving writes that alone, without the HDR part.",
                &[("kind", &kind)],
            ));
        }
    }
    if let Some(bits) = deep_color(bytes, hint).filter(|&b| b > 16) {
        // F-7: up to 16 bits are kept (L-110).
        notes.push(crate::i18n::en_args(
            "This file has {bits} bits per color channel; Pixtorium keeps 16, so saving reduces it.",
            &[("bits", &bits)],
        ));
    }
    Ok((stack, notes))
}

/// F-7: the bits per channel of a file that has more than 8 (16-bit PNG or
/// TIFF, floating point), read from the header alone.
pub fn deep_color(bytes: &[u8], hint: Option<Format>) -> Option<u16> {
    // F-23: an AVIF of 10 or 12 bits.
    #[cfg(not(target_arch = "wasm32"))]
    if avif::is_avif(bytes) {
        return avif::deep_bits(bytes);
    }
    let fmt = image::guess_format(bytes)
        .ok()
        .or_else(|| hint.and_then(Format::image_format))?;
    let decoder = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt)
        .into_decoder()
        .ok()?;
    let color = image::ImageDecoder::color_type(&decoder);
    let bits = u16::from(color.bytes_per_pixel() / color.channel_count()) * 8;
    (bits > 8).then_some(bits)
}

/// F-3: the kind and frame count of an animated GIF, PNG (APNG) or WebP.
pub fn animation(bytes: &[u8]) -> Option<(&'static str, usize)> {
    let n = gif_frames(bytes);
    if n > 1 {
        return Some(("GIF", n));
    }
    let n = png_frames(bytes);
    if n > 1 {
        return Some(("PNG", n));
    }
    let n = webp_frames(bytes);
    (n > 1).then_some(("WebP", n))
}

/// F-3: the frames of an animated PNG (its acTL chunk, before the first
/// IDAT); 0 for anything else.
pub fn png_frames(bytes: &[u8]) -> usize {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return 0;
    }
    let mut i = 8;
    while let (Some(len), Some(kind)) = (bytes.get(i..i + 4), bytes.get(i + 4..i + 8)) {
        let len = u32::from_be_bytes([len[0], len[1], len[2], len[3]]) as usize;
        match kind {
            b"acTL" => {
                return bytes
                    .get(i + 8..i + 12)
                    .map_or(0, |n| u32::from_be_bytes([n[0], n[1], n[2], n[3]]) as usize);
            }
            b"IDAT" | b"IEND" => return 0,
            _ => {}
        }
        i = match i.checked_add(12).and_then(|v| v.checked_add(len)) {
            Some(v) => v,
            None => return 0,
        };
    }
    0
}

/// F-3: the frames (ANMF chunks) of an animated WebP; 0 for anything else.
pub fn webp_frames(bytes: &[u8]) -> usize {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return 0;
    }
    let (mut i, mut frames) = (12, 0);
    while let (Some(kind), Some(len)) = (bytes.get(i..i + 4), bytes.get(i + 4..i + 8)) {
        if kind == b"ANMF" {
            frames += 1;
        }
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        i = match i
            .checked_add(8)
            .and_then(|v| v.checked_add(len + (len & 1)))
        {
            Some(v) => v,
            None => break,
        };
    }
    frames
}

/// F-3: how many pictures (frames) a GIF holds; 0 for anything else.
/// Reads the block structure only, without decoding.
pub fn gif_frames(bytes: &[u8]) -> usize {
    if bytes.len() < 13 || !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return 0;
    }
    let table = |flags: u8| {
        if flags & 0x80 != 0 {
            3usize << ((flags & 7) + 1)
        } else {
            0
        }
    };
    let mut i = 13 + table(bytes[10]);
    // Data sub-blocks: a length byte, that many bytes, until a zero length.
    let skip_blocks = |mut i: usize| -> Option<usize> {
        loop {
            let n = *bytes.get(i)? as usize;
            i += 1;
            if n == 0 {
                return Some(i);
            }
            i += n;
        }
    };
    let mut frames = 0;
    while let Some(&b) = bytes.get(i) {
        match b {
            0x21 => match skip_blocks(i + 2) {
                Some(j) => i = j,
                None => break,
            },
            0x2C => {
                frames += 1;
                let Some(&flags) = bytes.get(i + 9) else {
                    break;
                };
                // Descriptor, local color table, LZW code size, image data.
                match skip_blocks(i + 10 + table(flags) + 1) {
                    Some(j) => i = j,
                    None => break,
                }
            }
            _ => break,
        }
    }
    frames
}

/// `Some("JPEG")` or `Some("PNG")` for a file that stops before its end
/// marker, as a download or copy that was interrupted does.
pub fn cut_short(bytes: &[u8]) -> Option<&'static str> {
    let tail = &bytes[bytes.len().saturating_sub(64)..];
    let has = |needle: &[u8]| tail.windows(needle.len()).any(|w| w == needle);
    if bytes.starts_with(&[0xFF, 0xD8]) && !has(&[0xFF, 0xD9]) {
        Some("JPEG")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) && !has(b"IEND") {
        Some("PNG")
    } else {
        None
    }
}

/// F-4: the file's embedded profile when it is a wide one the picture keeps
/// (an RGB matrix/curve profile that is not sRGB).
pub fn wide_profile(bytes: &[u8], hint: Option<Format>) -> Option<Vec<u8>> {
    #[cfg(not(target_arch = "wasm32"))]
    let avif = avif::is_avif(bytes);
    #[cfg(target_arch = "wasm32")]
    let avif = false;
    let p = if avif {
        #[cfg(not(target_arch = "wasm32"))]
        let p = avif::profile(bytes);
        #[cfg(target_arch = "wasm32")]
        let p = None;
        p
    } else if heic::is_heic(bytes) {
        heic::profile(bytes)
    } else {
        let fmt = image::guess_format(bytes)
            .ok()
            .or_else(|| hint.and_then(Format::image_format))?;
        let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), fmt);
        let mut decoder = reader.into_decoder().ok()?;
        image::ImageDecoder::icc_profile(&mut decoder)
            .ok()
            .flatten()
            .or_else(|| {
                (fmt == image::ImageFormat::Tiff)
                    .then(|| icc::tiff_profile(bytes))
                    .flatten()
            })
    }?;
    icc::is_wide(&p).then_some(p)
}

fn open_flat_or_ora(bytes: &[u8], hint: Option<Format>) -> Result<crate::engine::layers::Stack> {
    if ora::is_ora(bytes) {
        return ora::decode(bytes);
    }
    // F-25: an OpenEXR picture opens with its light.
    if exr::is_exr(bytes) {
        return exr::open_stack(bytes);
    }
    // F-27: so does an AVIF that is HDR itself (the PQ or HLG transfer).
    #[cfg(not(target_arch = "wasm32"))]
    if avif::is_avif(bytes) && avif::is_hdr(bytes) {
        return avif::open_stack(bytes);
    }
    // F-4: a wide-gamut picture keeps its numbers and its profile.
    let mut s = match wide_profile(bytes, hint) {
        Some(p) => {
            let mut s = icc::keeping(|| open_plain_stack(bytes, hint))?;
            s.profile = Some(std::sync::Arc::new(p));
            s
        }
        None => open_plain_stack(bytes, hint)?,
    };
    // F-20: a gain-map JPEG or HEIC opens with its HDR light.
    if matches!(gainmap::detect(bytes), Some("JPEG" | "HEIC" | "AVIF"))
        && let [l] = &mut s.layers[..]
        && l.deep.is_none()
        && let crate::engine::layers::Content::Pixels { img, .. } = &l.content
        && let Some(px) = gainmap::read_light(bytes, img)
    {
        l.light = Some(crate::depth::Light::for_image(img, px));
    }
    Ok(s)
}

fn open_plain_stack(bytes: &[u8], hint: Option<Format>) -> Result<crate::engine::layers::Stack> {
    // A picture with transparent parts opens as a layer with them (as in
    // Photoshop), so a cut-out stays cut out.
    let (img, alpha, deep) = match load_deep(bytes, hint)? {
        Some((img, alpha, deep)) => (img, alpha, Some(deep)),
        None => {
            let (img, alpha) = load_bytes_rgba(bytes, hint)?;
            (img, alpha, None)
        }
    };
    let mut s = crate::engine::layers::Stack::new(img);
    if let Some(a) = alpha
        && let Some(al) = s.active_alpha_mut()
    {
        *al = a;
    }
    // L-110.
    s.layers[0].deep = deep;
    Ok(s)
}

/// Is this path an OpenRaster file name (keeps layers)?
pub fn is_layered_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ora"))
}

/// UX-372: whether a flat file (JPEG, PNG...) keeps all of the picture: one
/// layer of pixels, with no mask, editable text or styles. Anything more is
/// lost when it is flattened, so Save offers an .ora file instead.
pub fn flat_file_keeps(stack: &crate::engine::layers::Stack) -> bool {
    stack.layers.len() == 1
        && stack.layers.iter().all(|l| {
            !l.is_adjustment() && l.mask.is_none() && l.text.is_none() && l.styles.is_empty()
        })
}

/// UX-27, UX-372: the name to offer for saving `name`: an .ora name when
/// the picture has what a flat file would lose (`layered`), else `name` when
/// it can be written, else its stem as PNG.
pub fn save_name(name: &str, layered: bool) -> String {
    let path = Path::new(name);
    if is_layered_path(path) || (!layered && can_save_to(path)) {
        return name.to_string();
    }
    let stem = path
        .file_stem()
        .map_or("image".into(), |s| s.to_string_lossy().into_owned());
    format!("{stem}.{}", if layered { "ora" } else { "png" })
}

/// UX-372: whether Save (Ctrl+S) writes to `path` without asking: a file
/// Pixtorium writes, flat only when a flat file keeps all of the picture.
pub fn saves_in_place(path: &Path, stack: &crate::engine::layers::Stack) -> bool {
    is_layered_path(path) || (can_save_to(path) && flat_file_keeps(stack))
}

/// The browser's Save As (UX-256): the file name a download gets for what
/// was typed. A folder separator becomes "_" (as the browser would make it,
/// so the tab shows the name the file has); no extension means PNG; an
/// extension Pixtorium cannot write is refused, naming the ones it can.
pub fn download_name(typed: &str) -> std::result::Result<String, String> {
    let name: String = typed
        .trim()
        .chars()
        .map(|c| if matches!(c, '/' | '\\') { '_' } else { c })
        .collect();
    if name.is_empty() || name.starts_with('.') {
        return Err(crate::i18n::en_args("Type a file name.", &[]));
    }
    let path = Path::new(&name);
    if can_save_to(path) {
        return Ok(name);
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext)
            if (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            // The usual ones first.
            const ORDER: &[Format] = &[
                Format::Png,
                Format::Jpeg,
                Format::WebP,
                #[cfg(not(target_arch = "wasm32"))]
                Format::Avif,
                Format::Tiff,
                Format::Exr,
                Format::Bmp,
                Format::Gif,
                Format::Targa,
                Format::Pcx,
                Format::Eps,
                Format::Svg,
            ];
            let can: Vec<String> = ORDER
                .iter()
                .map(|f| format!(".{}", f.extensions()[0]))
                .collect();
            Err(crate::i18n::en_args(
                "Pixtorium can't write .{ext} files. Use {formats}, or .ora to keep the layers.",
                &[
                    ("ext", &ext.to_ascii_lowercase()),
                    ("formats", &can.join(", ")),
                ],
            ))
        }
        _ => Ok(format!("{name}.png")),
    }
}

/// Can a file of this name be written (Photoshop files are read only)?
pub fn can_save_to(path: &Path) -> bool {
    is_layered_path(path) || Format::from_path(path).is_some()
}

/// Saves layers: as OpenRaster to a .ora name, else the visible result.
pub fn save_layers(
    path: &Path,
    stack: &crate::engine::layers::Stack,
    format: Option<Format>,
) -> Result<()> {
    if is_layered_path(path) {
        std::fs::write(path, ora::encode(stack)?)?;
        return Ok(());
    }
    let format = format
        .or_else(|| Format::from_path(path))
        .ok_or(Error::UnknownFormat)?;
    std::fs::write(path, encode_stack(stack, format)?)?;
    Ok(())
}

/// How to export: format, JPEG or WebP quality (100 = lossless WebP), and
/// the longest side (0 = as is).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Export {
    pub format: Format,
    pub quality: u8,
    pub long_side: usize,
    /// F-13: leave the photo's details (camera, copyright, location) out.
    pub strip_metadata: bool,
    /// #636: keep the details but leave the place (GPS) out.
    pub strip_location: bool,
    /// UX-296: put the watermark (`crate::watermark::current`) on the copy.
    pub mark: bool,
    /// UX-300: for GIF and WebP, an animation of the layers: how long each
    /// is shown, milliseconds (0: a still picture).
    pub frame_ms: u16,
    /// UX-308: output sharpening after the scaling: 0 none, 1 low, 2
    /// standard, 3 high.
    pub sharpen: u8,
}

impl Export {
    /// Ready-made settings: (name, settings).
    pub const PRESETS: [(&'static str, Export); 5] = [
        (
            crate::i18n::n_("Web (JPEG, 2048 px)"),
            Export {
                format: Format::Jpeg,
                quality: 85,
                long_side: 2048,
                strip_metadata: false,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
            },
        ),
        (
            crate::i18n::n_("Full quality (PNG)"),
            Export {
                format: Format::Png,
                quality: 100,
                long_side: 0,
                strip_metadata: false,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
            },
        ),
        (
            crate::i18n::n_("Small (JPEG, 1080 px)"),
            Export {
                format: Format::Jpeg,
                quality: 80,
                long_side: 1080,
                strip_metadata: false,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
            },
        ),
        (
            crate::i18n::n_("Print (JPEG, best)"),
            Export {
                format: Format::Jpeg,
                quality: 95,
                long_side: 0,
                strip_metadata: false,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
            },
        ),
        (
            crate::i18n::n_("Web, transparent (WebP)"),
            Export {
                format: Format::WebP,
                quality: 85,
                long_side: 2048,
                strip_metadata: false,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
            },
        ),
    ];
}

/// The size of an export's copy: scaled down (never up) so the longest
/// side is at most `long_side` (0 = as is).
pub fn export_size(w: usize, h: usize, long_side: usize) -> (usize, usize) {
    let long = w.max(h);
    if long_side == 0 || long_side >= long {
        return (w, h);
    }
    let k = long_side as f64 / long as f64;
    (
        ((w as f64 * k).round() as usize).max(1),
        ((h as f64 * k).round() as usize).max(1),
    )
}

/// The visible result as `e` says: scaled down (never up) to the longest
/// side, transparency kept where the format can.
/// UX-308: output sharpening, an unsharp mask at the scale of the copy: a
/// gaussian of 0.7 pixel, amount 0.3 (low), 0.6 (standard) or 1.0 (high),
/// and nothing below a difference of 2 levels so flat areas and noise stay
/// as they are.
pub fn sharpen_output(img: &Image, level: u8) -> Image {
    let amount = match level {
        0 => return img.clone(),
        1 => 0.3f32,
        2 => 0.6,
        _ => 1.0,
    };
    let (w, h) = (img.w, img.h);
    if w < 3 || h < 3 {
        return img.clone();
    }
    // Normalized taps of a 0.7 pixel gaussian, 5 wide.
    let mut k = [0f32; 5];
    for (i, v) in k.iter_mut().enumerate() {
        let d = i as f32 - 2.0;
        *v = (-d * d / (2.0 * 0.7 * 0.7)).exp();
    }
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    let at = |x: isize, y: isize| {
        let (x, y) = (
            x.clamp(0, w as isize - 1) as usize,
            y.clamp(0, h as isize - 1) as usize,
        );
        img.px[y * w + x]
    };
    // Horizontal pass.
    let mut tmp = vec![[0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut a = [0f32; 3];
            for (i, kv) in k.iter().enumerate() {
                let p = at(x as isize + i as isize - 2, y as isize);
                for c in 0..3 {
                    a[c] += kv * p[c] as f32;
                }
            }
            tmp[y * w + x] = a;
        }
    }
    let mut out = img.clone();
    for y in 0..h {
        for x in 0..w {
            let mut blur = [0f32; 3];
            for (i, kv) in k.iter().enumerate() {
                let yy = (y as isize + i as isize - 2).clamp(0, h as isize - 1) as usize;
                for c in 0..3 {
                    blur[c] += kv * tmp[yy * w + x][c];
                }
            }
            let p = img.px[y * w + x];
            for c in 0..3 {
                let d = p[c] as f32 - blur[c];
                if d.abs() >= 2.0 {
                    out.px[y * w + x][c] =
                        (p[c] as f32 + amount * d).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

pub fn export(stack: &crate::engine::layers::Stack, e: &Export) -> Result<Vec<u8>> {
    let mark = e.mark.then(crate::watermark::current);
    export_marked(stack, e, mark.as_ref(), None)
}

/// #615: the settings that make the best copy of at most `max_bytes`.
/// Quality goes as high as the file allows (JPEG, WebP, AVIF); if even the
/// lowest quality is too big, or the format has no quality, the picture is
/// scaled down in steps and the quality searched again at that size.
/// `None` when no size down to 32 pixels fits.
pub fn fit_export(
    stack: &crate::engine::layers::Stack,
    e: &Export,
    max_bytes: usize,
) -> Option<Export> {
    let lossy = matches!(
        e.format,
        Format::Jpeg | Format::WebP | Format::Avif | Format::AvifHdr
    );
    let full = stack.w.max(stack.h);
    let start = if e.long_side == 0 {
        full
    } else {
        e.long_side.min(full)
    };
    let size = |x: &Export| export(stack, x).ok().map(|b| b.len());
    let mut side = start;
    loop {
        let at = |q: u8| Export {
            quality: q,
            long_side: if side >= full { e.long_side } else { side },
            ..*e
        };
        if !lossy {
            if size(&at(e.quality)).is_some_and(|n| n <= max_bytes) {
                return Some(at(e.quality));
            }
        } else if size(&at(10)).is_some_and(|n| n <= max_bytes) {
            // The highest quality that fits (WebP's 100 is lossless: not asked).
            let top = if e.format == Format::WebP { 99 } else { 100 };
            let (mut lo, mut hi) = (10u8, top);
            while lo < hi {
                let mid = lo + (hi - lo).div_ceil(2);
                if size(&at(mid)).is_some_and(|n| n <= max_bytes) {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            return Some(at(lo));
        }
        if side <= 32 {
            return None;
        }
        side = ((side as f64 * 0.85) as usize).max(32);
    }
}

/// #614: the picture as a copy for a target: the visible result cropped to
/// the proportions of `size` and scaled to exactly it (as Crop's Fit for),
/// and, with `white`, transparent areas filled with white (a passport or
/// store photo has no transparency, whatever the file format). The photo's
/// details stay with it. One flat layer, so it can be exported as any other
/// picture, its size estimated, or fitted to a file size.
///
/// With `whole` (a margin in percent of each side, 0 to 40) the whole picture
/// is kept instead of cropped: a cutout is trimmed to what is not clear,
/// scaled to fit inside the target's size less the margin, and centered on
/// white or on clear (#624: a store wants the product in the middle with
/// room around it).
pub fn fit_stack(
    stack: &crate::engine::layers::Stack,
    size: Option<(usize, usize)>,
    white: bool,
    whole: Option<u8>,
) -> crate::engine::layers::Stack {
    use crate::engine::layers::{Content, Layer, Stack};
    let base = stack.in_srgb();
    let (mut rgb, mut alpha) = base.composite_rgba(None);
    if let Some(size) = size {
        (rgb, alpha) = match whole {
            Some(margin) => contain_in(&rgb, &alpha, size, margin),
            None => fit_to(&rgb, &alpha, size),
        };
    }
    if white {
        for (p, &a) in rgb.px.iter_mut().zip(&alpha.data) {
            if a < 255 {
                *p = p.map(|v| ((v as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8);
            }
        }
        alpha.data.fill(255);
    }
    let mut out = Stack::new(rgb.clone());
    if alpha.data.iter().any(|&a| a < 255) {
        let mut d = out.layers.remove(0).into_data();
        d.content = Content::Pixels { alpha, img: rgb };
        out.layers.push(Layer::from(d));
    }
    out.metadata = base.metadata.clone();
    out
}

/// #627: `stack` with the color and brightness of a reference (its
/// statistics, from `ops::develop::matching`) taken on, by `strength`
/// percent: the visible result, one flat layer that keeps its clear areas and
/// the photo's details.
pub fn match_stack(
    stack: &crate::engine::layers::Stack,
    to: &crate::ops::develop::matching::Stats,
    strength: u8,
) -> crate::engine::layers::Stack {
    use crate::engine::layers::{Content, Layer, Stack};
    use crate::ops::develop::matching;
    let base = stack.in_srgb();
    let (rgb, alpha) = base.composite_rgba(None);
    let rgb = match matching::stats(&rgb, Some(&alpha)) {
        Some(from) => matching::transfer(&rgb, &from, to, strength.min(100) as f32 / 100.0, true),
        None => rgb,
    };
    let mut out = Stack::new(rgb.clone());
    if alpha.data.iter().any(|&a| a < 255) {
        let mut d = out.layers.remove(0).into_data();
        d.content = Content::Pixels { alpha, img: rgb };
        out.layers.push(Layer::from(d));
    }
    out.metadata = base.metadata.clone();
    out
}

/// #624: `rgb` with its clear edges trimmed (when it has any), scaled to fit
/// inside `size` less `margin` percent on each side, and centered on a clear
/// canvas of `size`.
fn contain_in(
    rgb: &Image,
    alpha: &crate::core::Mask,
    (tw, th): (usize, usize),
    margin: u8,
) -> (Image, crate::core::Mask) {
    let (w, h) = (rgb.w, rgb.h);
    // What is not (nearly) clear.
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if alpha.data[y * w + x] > 8 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    let trimmed = alpha.data.iter().any(|&a| a < 255) && x1 > x0 && y1 > y0;
    let at = if trimmed {
        crate::core::Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    } else {
        crate::core::Rect { x: 0, y: 0, w, h }
    };
    let a = Image {
        w: alpha.w,
        h: alpha.h,
        px: alpha.data.iter().map(|&v| [v, v, v]).collect(),
    };
    let (rgb, a) = (rgb.crop(at), a.crop(at));
    let room = 1.0 - 2.0 * (margin.min(40) as f64 / 100.0);
    let k = (tw as f64 * room / at.w as f64).min(th as f64 * room / at.h as f64);
    let (nw, nh) = (
        ((at.w as f64 * k).round() as usize).clamp(1, tw),
        ((at.h as f64 * k).round() as usize).clamp(1, th),
    );
    let (small, small_a) = (
        crate::ops::transform::resize(&rgb, nw, nh),
        crate::ops::transform::resize(&a, nw, nh),
    );
    let mut out = Image::new(tw, th, [255, 255, 255]);
    let mut out_a = crate::core::Mask {
        w: tw,
        h: th,
        data: vec![0; tw * th],
    };
    let (ox, oy) = ((tw - nw) / 2, (th - nh) / 2);
    for y in 0..nh {
        for x in 0..nw {
            out.set(ox + x, oy + y, small.get(x, y));
            out_a.data[(oy + y) * tw + ox + x] = small_a.get(x, y)[0];
        }
    }
    (out, out_a)
}

/// AC-12: the picture cropped to the proportions of `size` (the biggest
/// centered part that has them) and scaled to exactly that size, up or down,
/// as the Crop tool's "Fit for" does (UX-295).
pub fn fit_to(
    rgb: &Image,
    alpha: &crate::core::Mask,
    (tw, th): (usize, usize),
) -> (Image, crate::core::Mask) {
    let (w, h) = (rgb.w, rgb.h);
    let (cw, ch) = if w as f64 * th as f64 > h as f64 * tw as f64 {
        (
            ((h as f64 * tw as f64 / th as f64).round() as usize).clamp(1, w),
            h,
        )
    } else {
        (
            w,
            ((w as f64 * th as f64 / tw as f64).round() as usize).clamp(1, h),
        )
    };
    let at = crate::core::Rect {
        x: (w - cw) / 2,
        y: (h - ch) / 2,
        w: cw,
        h: ch,
    };
    let a = Image {
        w: alpha.w,
        h: alpha.h,
        px: alpha.data.iter().map(|&v| [v, v, v]).collect(),
    };
    let crop = |i: &Image| crate::ops::transform::resize(&i.crop(at), tw, th);
    let (a, rgb) = (crop(&a), crop(rgb));
    (
        rgb,
        crate::core::Mask {
            w: tw,
            h: th,
            data: a.px.iter().map(|p| p[0]).collect(),
        },
    )
}

/// `export` with the watermark given (AC-11), not the one in the settings:
/// `None` puts none on the copy, whatever `e.mark` says.
pub fn export_marked(
    stack: &crate::engine::layers::Stack,
    e: &Export,
    mark: Option<&crate::watermark::Watermark>,
    fit: Option<(usize, usize)>,
) -> Result<Vec<u8>> {
    // #636: the place left out of the details, the rest kept.
    if e.strip_location && !e.strip_metadata && metadata::has_location(&stack.metadata) {
        let mut plain = stack.clone();
        plain.metadata = metadata::without_location(&stack.metadata);
        let e = Export {
            strip_location: false,
            ..*e
        };
        return export_marked(&plain, &e, mark, fit);
    }
    // F-4: as encode_stack (an Ultra HDR JPEG carries the profile itself).
    if stack.profile.is_some() && !(e.format == Format::Jpeg && stack.has_light()) {
        if !icc::embeds(e.format) {
            return export_marked(&stack.in_srgb(), e, mark, fit);
        }
        let profile = stack.profile.clone().expect("checked");
        let mut plain = stack.clone();
        plain.profile = None;
        return Ok(icc::embed(
            export_marked(&plain, e, mark, fit)?,
            e.format,
            &profile,
        ));
    }
    // UX-300: the layers one after the other, when asked and there are some.
    if e.frame_ms > 0
        && matches!(e.format, Format::Gif | Format::WebP)
        && let Some(bytes) = export_animation(stack, e)?
    {
        return Ok(bytes);
    }
    // F-21: not scaled, sharpened or marked, a JPEG of a picture with
    // light is Ultra HDR.
    if fit.is_none()
        && e.sharpen == 0
        && mark.is_none()
        && e.format == Format::Jpeg
        && stack.has_light()
        && export_size(stack.w, stack.h, e.long_side) == (stack.w, stack.h)
        && let Some(bytes) = ultra_hdr(stack, e.quality, !e.strip_metadata)
    {
        return Ok(bytes);
    }
    // F-26: not scaled, sharpened or marked, an AVIF of a picture with light
    // has a gain map.
    if fit.is_none()
        && e.sharpen == 0
        && mark.is_none()
        && e.format == Format::Avif
        && stack.has_light()
        && export_size(stack.w, stack.h, e.long_side) == (stack.w, stack.h)
        && let Some(bytes) = avif_hdr(stack, e.quality, !e.strip_metadata)?
    {
        return Ok(bytes);
    }
    // F-28: not scaled, sharpened or marked, an AVIF of a 16-bit picture has
    // 10 bits, and the choice "AVIF, HDR" holds the light itself.
    if fit.is_none()
        && e.sharpen == 0
        && mark.is_none()
        && export_size(stack.w, stack.h, e.long_side) == (stack.w, stack.h)
    {
        if e.format == Format::AvifHdr {
            return avif_pq(stack, e.quality, !e.strip_metadata);
        }
        if e.format == Format::Avif
            && let Some(bytes) = avif_deep(stack, e.quality, !e.strip_metadata)?
        {
            return Ok(bytes);
        }
    }
    // L-113: not scaled, sharpened or marked, a PNG or TIFF keeps 16 bits.
    if fit.is_none()
        && e.sharpen == 0
        && mark.is_none()
        && export_size(stack.w, stack.h, e.long_side) == (stack.w, stack.h)
        && let Some(bytes) = encode_stack_16(stack, e.format)?
    {
        return Ok(if e.strip_metadata {
            bytes
        } else {
            metadata::write(bytes, e.format, &stack.metadata)
        });
    }
    let (rgb, alpha) = stack.composite_rgba(None);
    // AC-12: a target's size replaces the longest side.
    let (rgb, alpha) = match fit {
        Some(size) => fit_to(&rgb, &alpha, size),
        None => (rgb, alpha),
    };
    let (rgb, alpha) = if export_size(rgb.w, rgb.h, e.long_side) != (rgb.w, rgb.h) {
        let (w, h) = export_size(rgb.w, rgb.h, e.long_side);
        let a = Image {
            w: alpha.w,
            h: alpha.h,
            px: alpha.data.iter().map(|&v| [v, v, v]).collect(),
        };
        let a = crate::ops::transform::resize(&a, w, h);
        (
            crate::ops::transform::resize(&rgb, w, h),
            crate::core::Mask {
                w,
                h,
                data: a.px.iter().map(|p| p[0]).collect(),
            },
        )
    } else {
        (rgb, alpha)
    };
    // UX-296: after the scaling, so its size follows the copy's.
    let (mut rgb, mut alpha) = (rgb, alpha);
    // UX-308: the sharpening a smaller copy wants, before the watermark.
    if e.sharpen > 0 {
        rgb = sharpen_output(&rgb, e.sharpen);
    }
    if let Some(wm) = mark {
        crate::watermark::apply(&mut rgb, &mut alpha, wm);
    }
    let transparent = alpha.data.iter().any(|&a| a < 255);
    if matches!(e.format, Format::Avif | Format::AvifHdr) {
        // F-26: lossy, with transparency and the photo's EXIF block (a
        // scaled, sharpened or marked copy has no light to hold, F-28).
        let exif = (!e.strip_metadata)
            .then(|| {
                stack
                    .metadata
                    .exif
                    .as_deref()
                    .map(|x| metadata::saved_exif(x, (rgb.w, rgb.h)))
            })
            .flatten();
        return avif_bytes(
            &rgb,
            transparent.then_some(&alpha),
            e.quality,
            exif.as_deref(),
        );
    }
    let bytes = if e.format == Format::WebP && e.quality < 100 {
        // F-12: WebP has a quality too; below 100 the file is lossy.
        encode_webp(&rgb, transparent.then_some(&alpha), e.quality)?
    } else if keeps_transparency(e.format) && transparent {
        encode_rgba(&rgb, &alpha, e.format)?
    } else {
        // Over white where there is transparency.
        let mut flat = rgb;
        for (p, &a) in flat.px.iter_mut().zip(&alpha.data) {
            if a < 255 {
                *p = p.map(|v| ((v as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8);
            }
        }
        if e.format == Format::Jpeg {
            encode_jpeg(&flat, e.quality)?
        } else {
            encode(&flat, e.format)?
        }
    };
    // F-13: the details come along unless asked not to.
    Ok(if e.strip_metadata {
        bytes
    } else {
        metadata::write(bytes, e.format, &stack.metadata)
    })
}

/// How many frames an animated export of `stack` has: its visible pixel
/// layers (UX-300).
pub fn animation_frames(stack: &crate::engine::layers::Stack) -> usize {
    stack
        .layers
        .iter()
        .filter(|l| l.visible && l.is_pixels())
        .count()
}

/// UX-300: an animated GIF or WebP, each visible pixel layer a frame (bottom
/// first), shown alone, scaled and watermarked as a still export is. None
/// when there are fewer than two frames.
fn export_animation(stack: &crate::engine::layers::Stack, e: &Export) -> Result<Option<Vec<u8>>> {
    if animation_frames(stack) < 2 {
        return Ok(None);
    }
    let mut frames: Vec<(Image, crate::core::Mask)> = Vec::new();
    for (i, l) in stack.layers.iter().enumerate() {
        if !(l.visible && l.is_pixels()) {
            continue;
        }
        let mut one = stack.clone();
        for (k, other) in one.layers.iter_mut().enumerate() {
            other.visible = k == i;
        }
        let (rgb, alpha) = one.composite_rgba(None);
        let (w, h) = export_size(rgb.w, rgb.h, e.long_side);
        let (mut rgb, mut alpha) = if (w, h) != (rgb.w, rgb.h) {
            let a = Image {
                w: alpha.w,
                h: alpha.h,
                px: alpha.data.iter().map(|&v| [v, v, v]).collect(),
            };
            let a = crate::ops::transform::resize(&a, w, h);
            (
                crate::ops::transform::resize(&rgb, w, h),
                crate::core::Mask {
                    w,
                    h,
                    data: a.px.iter().map(|p| p[0]).collect(),
                },
            )
        } else {
            (rgb, alpha)
        };
        if e.mark {
            crate::watermark::apply(&mut rgb, &mut alpha, &crate::watermark::current());
        }
        frames.push((rgb, alpha));
    }
    let ms = e.frame_ms.max(10) as u32;
    let (w, h) = (frames[0].0.w, frames[0].0.h);
    let rgba = |(rgb, alpha): &(Image, crate::core::Mask)| -> Vec<u8> {
        rgb.px
            .iter()
            .zip(&alpha.data)
            .flat_map(|(p, &a)| [p[0], p[1], p[2], a])
            .collect()
    };
    if e.format == Format::WebP {
        let list: Vec<oxideav_webp::AnimFrame> = frames
            .iter()
            .map(|f| oxideav_webp::AnimFrame::new(w as u32, h as u32, rgba(f), ms))
            .collect();
        let bytes = oxideav_webp::encode_animation_frames(
            &list,
            &oxideav_webp::Metadata::default(),
            &oxideav_webp::EncodeOptions::new(),
        )
        .map_err(|err| Error::Unsupported(format!("animated WebP: {err}")))?;
        return Ok(Some(bytes));
    }
    use image::codecs::gif::{GifEncoder, Repeat};
    let mut bytes = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut bytes, 10);
        enc.set_repeat(Repeat::Infinite)
            .map_err(|err| Error::Unsupported(format!("GIF: {err}")))?;
        for f in &frames {
            let mut buf = rgba(f);
            // A GIF's transparency is all or nothing.
            for px in buf.chunks_exact_mut(4) {
                px[3] = if px[3] >= 128 { 255 } else { 0 };
            }
            let img = image::RgbaImage::from_raw(w as u32, h as u32, buf)
                .ok_or_else(|| Error::Unsupported("GIF: a frame of the wrong size".into()))?;
            let frame =
                image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(ms, 1));
            enc.encode_frame(frame)
                .map_err(|err| Error::Unsupported(format!("GIF: {err}")))?;
        }
    }
    Ok(Some(bytes))
}

/// L-113: the visible result at 16 bits as a PNG or TIFF, when the stack has
/// a 16-bit layer and the format has the bits (else `None`).
fn encode_stack_16(
    stack: &crate::engine::layers::Stack,
    format: Format,
) -> Result<Option<Vec<u8>>> {
    if !matches!(format, Format::Png | Format::Tiff) || !stack.is_deep() {
        return Ok(None);
    }
    let (rgb, alpha) = stack.composite_16(false);
    let clear = alpha.data.iter().any(|&a| a < 255);
    encode_16(&rgb, clear.then_some(&alpha), (stack.w, stack.h), format).map(Some)
}

/// F-26: the picture as AVIF.
fn avif_bytes(
    img: &Image,
    alpha: Option<&crate::core::Mask>,
    quality: u8,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>> {
    avif_write::encode(img, alpha, quality, exif)
}

/// F-26: a picture with light as an AVIF with a gain map (`None` when
/// nothing is brighter than white).
fn avif_hdr(
    stack: &crate::engine::layers::Stack,
    quality: u8,
    details: bool,
) -> Result<Option<Vec<u8>>> {
    let (light, _) = stack.composite_light(false);
    let (rgb, alpha) = stack.composite_rgba(None);
    let exif = details
        .then(|| {
            stack
                .metadata
                .exif
                .as_deref()
                .map(|e| metadata::saved_exif(e, (rgb.w, rgb.h)))
        })
        .flatten();
    let transparent = alpha.data.iter().any(|&a| a < 255);
    avif_write::encode_with_light(
        &rgb,
        transparent.then_some(&alpha),
        &light,
        quality,
        exif.as_deref(),
    )
}

/// F-28: a picture with light as an AVIF that is HDR itself (10 bits, PQ,
/// BT.2020), over white where it is transparent (the browser build has no
/// encoder).
fn avif_pq(stack: &crate::engine::layers::Stack, quality: u8, details: bool) -> Result<Vec<u8>> {
    let (light, _) = stack.composite_light(true);
    let exif = details
        .then(|| {
            stack
                .metadata
                .exif
                .as_deref()
                .map(|e| metadata::saved_exif(e, (stack.w, stack.h)))
        })
        .flatten();
    avif_write::encode_hdr(&light, (stack.w, stack.h), quality, exif.as_deref())
}

/// F-28: a 16-bit picture with nothing transparent in it as a 10-bit AVIF;
/// `None` for any other picture.
fn avif_deep(
    stack: &crate::engine::layers::Stack,
    quality: u8,
    details: bool,
) -> Result<Option<Vec<u8>>> {
    if !stack.is_deep() || stack.has_light() {
        return Ok(None);
    }
    let (rgb, alpha) = stack.composite_16(true);
    if alpha.data.iter().any(|&a| a < 255) {
        return Ok(None);
    }
    let exif = details
        .then(|| {
            stack
                .metadata
                .exif
                .as_deref()
                .map(|e| metadata::saved_exif(e, (stack.w, stack.h)))
        })
        .flatten();
    avif_write::encode_deep(&rgb, (stack.w, stack.h), quality, exif.as_deref()).map(Some)
}

/// F-26: the visible result as AVIF at `quality` (with the photo's EXIF
/// block when `details`), a gain map holding the light when it has some.
fn avif_stack(stack: &crate::engine::layers::Stack, quality: u8, details: bool) -> Result<Vec<u8>> {
    if stack.has_light()
        && let Some(bytes) = avif_hdr(stack, quality, details)?
    {
        return Ok(bytes);
    }
    // F-28: a 16-bit picture keeps 10 bits.
    if let Some(bytes) = avif_deep(stack, quality, details)? {
        return Ok(bytes);
    }
    let (rgb, alpha) = stack.composite_rgba(None);
    let transparent = alpha.data.iter().any(|&a| a < 255);
    let exif = details
        .then(|| {
            stack
                .metadata
                .exif
                .as_deref()
                .map(|e| metadata::saved_exif(e, (rgb.w, rgb.h)))
        })
        .flatten();
    avif_bytes(
        &rgb,
        transparent.then_some(&alpha),
        quality,
        exif.as_deref(),
    )
}

/// F-21: the picture as an Ultra HDR JPEG (its details with it when
/// `details`), or `None` when nothing is brighter than white.
fn ultra_hdr(stack: &crate::engine::layers::Stack, quality: u8, details: bool) -> Option<Vec<u8>> {
    let (light, _) = stack.composite_light(true);
    let sdr = stack.flattened();
    let exif = details
        .then(|| {
            stack
                .metadata
                .exif
                .as_deref()
                .map(|e| metadata::saved_exif(e, (sdr.w, sdr.h)))
        })
        .flatten();
    gainmap::encode_ultra_hdr(
        &sdr,
        &light,
        quality,
        exif.as_deref(),
        stack.profile.as_deref().map(|p| p.as_slice()),
    )
}

/// The visible result in `format`: with transparency where the format
/// keeps it and the picture has any, else over white.
pub fn encode_stack(stack: &crate::engine::layers::Stack, format: Format) -> Result<Vec<u8>> {
    // F-21: a picture with light, as JPEG, is an Ultra HDR JPEG.
    if format == Format::Jpeg
        && stack.has_light()
        && let Some(bytes) = ultra_hdr(stack, 90, true)
    {
        return Ok(bytes);
    }
    // F-25: OpenEXR holds the light (sRGB primaries, no profile).
    if format == Format::Exr {
        return exr::encode_stack(&stack.in_srgb());
    }
    // F-4: a format that carries the profile keeps the numbers and the
    // profile; any other gets the picture in sRGB.
    if stack.profile.is_some() {
        if !icc::embeds(format) {
            return encode_stack(&stack.in_srgb(), format);
        }
        let profile = stack.profile.clone().expect("checked");
        let mut plain = stack.clone();
        plain.profile = None;
        return Ok(icc::embed(encode_stack(&plain, format)?, format, &profile));
    }
    // F-26: AVIF, with the photo's EXIF block and a gain map for the light.
    if format == Format::Avif {
        return avif_stack(stack, 80, true);
    }
    if format == Format::AvifHdr {
        return avif_pq(stack, 80, true);
    }
    // L-113: a stack with a 16-bit layer is written at 16 bits where the
    // format has them.
    if let Some(bytes) = encode_stack_16(stack, format)? {
        return Ok(metadata::write(bytes, format, &stack.metadata));
    }
    let (rgb, alpha) = stack.composite_rgba(None);
    let bytes = if keeps_transparency(format) && alpha.data.iter().any(|&a| a < 255) {
        encode_rgba(&rgb, &alpha, format)?
    } else {
        encode(&stack.flattened(), format)?
    };
    // F-13: the details come along.
    Ok(metadata::write(bytes, format, &stack.metadata))
}

pub fn save(path: &Path, img: &Image, format: Option<Format>) -> Result<()> {
    let format = format
        .or_else(|| Format::from_path(path))
        .ok_or(Error::UnknownFormat)?;
    std::fs::write(path, encode(img, format)?)?;
    Ok(())
}

/// Encode an image in `format`.
pub fn encode(img: &Image, format: Format) -> Result<Vec<u8>> {
    if img.w == 0 || img.h == 0 || img.px.len() != img.w * img.h {
        return Err(Error::Unsupported("empty image".into()));
    }
    if format == Format::Pcx && (img.w > 65_536 || img.h > 65_536) {
        return Err(Error::Unsupported(format!(
            "{}x{} is too large for PCX",
            img.w, img.h
        )));
    }
    Ok(match format {
        Format::Pcx => pcx::encode(img),
        Format::Eps => eps::encode(img, 72),
        // UX-236: vectors, Triangulate's triangles at its first settings.
        Format::Svg => crate::ops::triangulate::svg(img, &Default::default()).into_bytes(),
        Format::SvgShapes => crate::ops::vectorize::svg(img, &Default::default()).into_bytes(),
        Format::Jpeg => {
            let mut out = Vec::new();
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
            img.to_rgb_image().write_with_encoder(enc)?;
            out
        }
        Format::Png => {
            let rgb = img.to_rgb_image();
            png_bytes(rgb.as_raw(), img.w, img.h, image::ExtendedColorType::Rgb8)?
        }
        Format::Tiff => encode_tiff(img, None)?,
        Format::Targa => encode_tga(img)?,
        Format::Exr => exr::encode_flat(img, None)?,
        Format::Avif | Format::AvifHdr => avif_bytes(img, None, 80, None)?,
        other => {
            let mut out = std::io::Cursor::new(Vec::new());
            img.to_rgb_image()
                .write_to(&mut out, other.image_format().expect("handled above"))?;
            out.into_inner()
        }
    })
}

/// A run-length TARGA file (type 10, 24-bit, top row first). Packets stay
/// within a scan line, as the format's specification advises, so every
/// reader takes the file.
fn encode_tga(img: &Image) -> Result<Vec<u8>> {
    let (w, h) = match (u16::try_from(img.w), u16::try_from(img.h)) {
        (Ok(w), Ok(h)) => (w, h),
        _ => {
            return Err(Error::Unsupported(format!(
                "{}x{} is too large for TARGA",
                img.w, img.h
            )));
        }
    };
    let mut out = Vec::with_capacity(18 + img.px.len() * 3);
    out.extend_from_slice(&[0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    // 24 bits a pixel; the first row is the top one.
    out.extend_from_slice(&[24, 0x20]);
    let bgr = |p: &crate::core::Rgb| [p[2], p[1], p[0]];
    for y in 0..img.h {
        let row = img.row(y);
        let mut x = 0;
        while x < row.len() {
            // A run of the same color: one packet of up to 128.
            let run = row[x..]
                .iter()
                .take(128)
                .take_while(|p| **p == row[x])
                .count();
            if run >= 2 {
                out.push(0x80 | (run - 1) as u8);
                out.extend_from_slice(&bgr(&row[x]));
                x += run;
                continue;
            }
            // Otherwise raw pixels, up to where a run starts.
            let mut n = 1;
            while x + n < row.len() && n < 128 && row[x + n] != row[x + n - 1] {
                n += 1;
            }
            if x + n < row.len() && n > 1 && row[x + n] == row[x + n - 1] {
                n -= 1;
            }
            out.push((n - 1) as u8);
            for p in &row[x..x + n] {
                out.extend_from_slice(&bgr(p));
            }
            x += n;
        }
    }
    Ok(out)
}

/// L-113: 16-bit samples (and coverage, if given) as a PNG or TIFF.
pub fn encode_16(
    rgb: &[crate::depth::Rgb16],
    alpha: Option<&crate::core::Mask>,
    (w, h): (usize, usize),
    format: Format,
) -> Result<Vec<u8>> {
    if rgb.len() != w * h || w == 0 || h == 0 {
        return Err(Error::Unsupported("empty image".into()));
    }
    let samples: Vec<u16> = match alpha {
        Some(a) => rgb
            .iter()
            .zip(&a.data)
            .flat_map(|(p, a)| [p[0], p[1], p[2], *a as u16 * 257])
            .collect(),
        None => rgb.iter().flatten().copied().collect(),
    };
    match format {
        Format::Png => {
            let color = if alpha.is_some() {
                image::ExtendedColorType::Rgba16
            } else {
                image::ExtendedColorType::Rgb16
            };
            let raw: Vec<u8> = samples.iter().flat_map(|v| v.to_ne_bytes()).collect();
            png_bytes(&raw, w, h, color)
        }
        Format::Tiff => {
            use tiff::encoder::{Compression, TiffEncoder, colortype, compression::DeflateLevel};
            let bad = |e: tiff::TiffError| Error::Unsupported(format!("TIFF: {e}"));
            let mut out = std::io::Cursor::new(Vec::new());
            let mut enc = TiffEncoder::new(&mut out)
                .map_err(bad)?
                .with_compression(Compression::Deflate(DeflateLevel::Balanced))
                .with_predictor(tiff::tags::Predictor::Horizontal);
            if alpha.is_some() {
                enc.write_image::<colortype::RGBA16>(w as u32, h as u32, &samples)
                    .map_err(bad)?;
            } else {
                enc.write_image::<colortype::RGB16>(w as u32, h as u32, &samples)
                    .map_err(bad)?;
            }
            Ok(out.into_inner())
        }
        _ => Err(Error::UnknownFormat),
    }
}

thread_local! {
    /// Set while a copy for the session is being made (see [`quickly`]).
    static QUICK_PNG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with the PNGs it writes made quickly (ST-7).
pub fn quickly<T>(f: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            QUICK_PNG.with(|q| q.set(self.0));
        }
    }
    let _reset = Reset(QUICK_PNG.with(|q| q.replace(true)));
    f()
}

/// PNG bytes with the encoder's balanced setting and per-row filter choice:
/// about a fifth smaller than the library's fast default (1.9 MB against
/// 2.4 MB for the sample photo), for a few milliseconds a megapixel more.
fn png_bytes(raw: &[u8], w: usize, h: usize, color: image::ExtendedColorType) -> Result<Vec<u8>> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType};
    // ST-7: a copy kept for the next session is private and short-lived:
    // the quick setting, several times faster for a few tenths more bytes.
    let (level, filter) = if QUICK_PNG.with(std::cell::Cell::get) {
        (CompressionType::Fast, FilterType::Sub)
    } else {
        (CompressionType::Default, FilterType::Adaptive)
    };
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(&mut out, level, filter)
        .write_image(raw, w as u32, h as u32, color)?;
    Ok(out)
}

#[cfg(test)]
mod cut_short_tests {
    use super::cut_short;

    #[test]
    fn interrupted_files_are_recognized() {
        let mut jpeg = vec![0xFF, 0xD8, 1, 2, 3, 4];
        assert_eq!(cut_short(&jpeg), Some("JPEG"));
        jpeg.extend([0xFF, 0xD9]);
        assert_eq!(cut_short(&jpeg), None);
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0];
        assert_eq!(cut_short(&png), Some("PNG"));
        png.extend(b"IEND\xAE\x42\x60\x82");
        assert_eq!(cut_short(&png), None);
        assert_eq!(cut_short(b"GIF89a"), None);
        assert_eq!(cut_short(&[]), None);
    }
}

#[cfg(test)]
mod tests {
    /// UX-376: a file past the size limit is refused with the limit and its
    /// own megapixels, whatever the format (it said "Unsupported sub format:
    /// 10001x10001 image is too large").
    #[test]
    fn a_file_past_the_limit_says_the_limit() {
        let mut psd = b"8BPS\x00\x01\x00\x00\x00\x00\x00\x00\x00\x03".to_vec();
        psd.extend(10001u32.to_be_bytes());
        psd.extend(10001u32.to_be_bytes());
        psd.extend([0, 8, 0, 3]); // 8 bits, RGB
        psd.extend([0u8; 16]);
        let e = load_bytes(&psd, None).unwrap_err().to_string();
        assert!(e.contains("at most 100 megapixels"), "{e}");
        assert!(e.contains("10001 \u{d7} 10001 would be 101"), "{e}");
        assert!(!e.contains("Unsupported"), "{e}");
    }

    /// #614, #624: tiny pictures and targets, a margin at its most, and a
    /// picture with nothing in it all give a photo of the size asked.
    #[test]
    fn a_copy_for_a_target_survives_tiny_and_extreme_input() {
        use crate::engine::layers::Stack;
        for (w, h) in [(1usize, 1usize), (1, 40), (40, 1), (3, 2)] {
            let s = Stack::new(Image::new(w, h, [9, 9, 9]));
            for target in [(1usize, 1usize), (2, 5), (600, 771)] {
                for whole in [None, Some(0u8), Some(40), Some(200)] {
                    let o = fit_stack(&s, Some(target), true, whole);
                    assert_eq!((o.w, o.h), target, "{w}x{h} -> {target:?} {whole:?}");
                }
            }
        }
        // A clear picture (nothing to trim to) is only fitted.
        let mut s = Stack::new(Image::new(30, 20, [9, 9, 9]));
        let mut d = s.layers.remove(0).into_data();
        d.content = crate::engine::layers::Content::Pixels {
            alpha: crate::core::Mask::empty(30, 20),
            img: Image::new(30, 20, [9, 9, 9]),
        };
        s.layers.push(crate::engine::layers::Layer::from(d));
        let o = fit_stack(&s, Some((64, 64)), true, Some(10));
        assert_eq!((o.w, o.h), (64, 64));
    }

    /// #624: the whole picture kept: a cutout is trimmed to the product,
    /// scaled to fit inside the target less the margin, centered, on white.
    #[test]
    fn a_cutout_is_centered_with_a_margin_on_white() {
        use crate::engine::layers::{Content, Layer, Stack};
        let mut s = Stack::new(Image::new(300, 200, [200, 30, 30]));
        let mut d = s.layers.remove(0).into_data();
        let mut a = crate::core::Mask {
            w: 300,
            h: 200,
            data: vec![0; 300 * 200],
        };
        // The product: a 100 x 40 block off to one side.
        for y in 20..60 {
            for x in 10..110 {
                a.data[y * 300 + x] = 255;
            }
        }
        d.content = Content::Pixels {
            alpha: a,
            img: Image::new(300, 200, [200, 30, 30]),
        };
        s.layers.push(Layer::from(d));
        let out = fit_stack(&s, Some((200, 200)), true, Some(10));
        assert_eq!((out.w, out.h), (200, 200));
        let (rgb, alpha) = out.composite_rgba(None);
        assert!(alpha.data.iter().all(|&v| v == 255));
        // 160 wide (200 less 10 % each side), 64 tall, in the middle.
        let at = |x: usize, y: usize| rgb.get(x, y);
        assert_eq!(at(100, 100), [200, 30, 30], "the product is in the middle");
        assert_eq!(at(15, 100), [255, 255, 255], "room on the left");
        assert_eq!(at(100, 60), [255, 255, 255], "room above");
        assert_eq!(at(25, 100), [200, 30, 30], "a margin of 10 % = 20 px");
        assert_eq!(at(100, 66), [255, 255, 255]);
        assert_eq!(at(100, 74), [200, 30, 30]);
        // A picture with nothing clear is not trimmed, only fitted whole.
        let plain = Stack::new(Image::new(300, 100, [10, 20, 30]));
        let out = fit_stack(&plain, Some((100, 100)), true, Some(0));
        let (rgb, _) = out.composite_rgba(None);
        assert_eq!(rgb.get(50, 50), [10, 20, 30]);
        assert_eq!(rgb.get(50, 5), [255, 255, 255], "bands above and below");
    }

    /// #614: a copy for a target is exactly its size, cropped from the
    /// middle, and with `white` has no transparency left (the left part of
    /// this picture is clear, and is white afterwards); the photo's details
    /// stay with it.
    #[test]
    fn a_copy_for_a_target_has_its_size_and_a_white_background_when_asked() {
        use crate::engine::layers::{Content, Layer, Stack};
        let mut s = Stack::new(Image::new(120, 80, [200, 30, 30]));
        let mut d = s.layers.remove(0).into_data();
        let mut a = crate::core::Mask {
            w: 120,
            h: 80,
            data: vec![255; 120 * 80],
        };
        for y in 0..80 {
            for x in 0..30 {
                a.data[y * 120 + x] = 0;
            }
        }
        d.content = Content::Pixels {
            alpha: a,
            img: Image::new(120, 80, [200, 30, 30]),
        };
        s.layers.push(Layer::from(d));
        s.metadata.exif = Some(vec![1, 2, 3]);
        let clear = fit_stack(&s, Some((60, 60)), false, None);
        assert_eq!((clear.w, clear.h), (60, 60));
        assert!(clear.composite_rgba(None).1.data.iter().any(|&v| v < 255));
        let white = fit_stack(&s, Some((60, 60)), true, None);
        let (rgb, alpha) = white.composite_rgba(None);
        assert!(alpha.data.iter().all(|&v| v == 255));
        // The 80 x 80 middle starts at x = 20: its left 10 columns were clear.
        assert_eq!(rgb.get(2, 30), [255, 255, 255]);
        assert_eq!(rgb.get(50, 30), [200, 30, 30]);
        assert_eq!(white.metadata.exif, Some(vec![1, 2, 3]));
        // No target: the size stays.
        let plain = fit_stack(&s, None, true, None);
        assert_eq!((plain.w, plain.h), (120, 80));
    }

    /// #615: the best quality that fits the size asked, the picture scaled
    /// down only when the lowest quality is still too big, and nothing
    /// when no size fits.
    #[test]
    fn a_copy_is_fitted_to_the_size_asked() {
        let mut img = Image::new(400, 300, [0, 0, 0]);
        let mut seed = 12345u32;
        for p in img.px.iter_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *p = [(seed >> 8) as u8, (seed >> 16) as u8, (seed >> 24) as u8];
        }
        let stack = crate::engine::layers::Stack::new(img);
        let jpeg = |q| Export {
            format: Format::Jpeg,
            quality: q,
            long_side: 0,
            strip_metadata: false,
            strip_location: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        let len = |e: &Export| export(&stack, e).unwrap().len();
        // Room to spare: the top quality, at full size.
        let big = len(&jpeg(100)) + 1;
        let e = fit_export(&stack, &jpeg(50), big).unwrap();
        assert_eq!((e.quality, e.long_side), (100, 0));
        // A middle size: the highest quality that fits, and one more would not.
        let mid = len(&jpeg(60));
        let e = fit_export(&stack, &jpeg(90), mid).unwrap();
        assert_eq!(e.long_side, 0, "not scaled");
        assert!(len(&e) <= mid && e.quality >= 60, "{e:?}");
        if e.quality < 100 {
            assert!(
                len(&Export {
                    quality: e.quality + 1,
                    ..e
                }) > mid
            );
        }
        // Below the lowest quality: scaled down, and it fits.
        let small = len(&jpeg(10)) / 3;
        let e = fit_export(&stack, &jpeg(90), small).unwrap();
        assert!(e.long_side > 0 && e.long_side < 400, "{e:?}");
        assert!(len(&e) <= small);
        // A format with no quality is only scaled.
        let png = Export {
            format: Format::Png,
            ..jpeg(90)
        };
        let target = len(&png) / 4;
        let e = fit_export(&stack, &png, target).unwrap();
        assert!(e.long_side < 400 && len(&e) <= target, "{e:?}");
        // Nothing fits in a few bytes.
        assert!(fit_export(&stack, &jpeg(90), 10).is_none());
    }

    /// UX-308: output sharpening lifts an edge, in steps, and leaves flat
    /// areas and the picture's size alone.
    #[test]
    fn output_sharpening_lifts_edges_by_level_and_spares_flat_areas() {
        let mut img = Image::new(20, 8, [100, 100, 100]);
        for y in 0..8 {
            for x in 10..20 {
                img.px[y * 20 + x] = [160, 160, 160];
            }
        }
        let low = sharpen_output(&img, 1);
        let std = sharpen_output(&img, 2);
        let high = sharpen_output(&img, 3);
        assert_eq!((high.w, high.h), (20, 8));
        // Left of the edge goes darker, right of it lighter, more with the level.
        let (l1, l2, l3) = (
            low.px[4 * 20 + 9][0],
            std.px[4 * 20 + 9][0],
            high.px[4 * 20 + 9][0],
        );
        assert!(l1 < 100 && l2 < l1 && l3 < l2, "{l1} {l2} {l3}");
        let (r1, r2, r3) = (
            low.px[4 * 20 + 10][0],
            std.px[4 * 20 + 10][0],
            high.px[4 * 20 + 10][0],
        );
        assert!(r1 > 160 && r2 > r1 && r3 > r2, "{r1} {r2} {r3}");
        // Flat areas far from the edge are as they were; none is a copy.
        assert_eq!(high.px[4 * 20 + 1], [100, 100, 100]);
        assert_eq!(high.px[4 * 20 + 18], [160, 160, 160]);
        assert_eq!(sharpen_output(&img, 0).px, img.px);
        // Small noise (under 2 levels from its neighbors) is not sharpened.
        let mut noisy = Image::new(20, 8, [100, 100, 100]);
        noisy.px[4 * 20 + 5] = [101, 101, 101];
        assert_eq!(sharpen_output(&noisy, 3).px, noisy.px);
    }

    /// F-18: a GIF keeps clear areas clear (one transparent color), and a
    /// picture with none stays as it was.
    #[test]
    fn a_gif_keeps_transparent_areas() {
        use crate::core::Mask;
        let mut img = Image::new(6, 4, [200, 40, 40]);
        let mut a = vec![255u8; 24];
        a[0] = 0;
        a[1] = 100; // under half: clear
        a[2] = 200; // over half: solid
        img.px[0] = [9, 9, 9];
        let alpha = Mask {
            w: 6,
            h: 4,
            data: a,
        };
        assert!(keeps_transparency(Format::Gif));
        let bytes = encode_rgba(&img, &alpha, Format::Gif).unwrap();
        let back = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(back.get_pixel(0, 0)[3], 0);
        assert_eq!(back.get_pixel(1, 0)[3], 0);
        assert_eq!(back.get_pixel(2, 0)[3], 255);
        assert_eq!(back.get_pixel(3, 1)[3], 255);
        assert_eq!(&back.get_pixel(3, 1).0[..3], &[200, 40, 40]);
    }

    use super::*;

    /// F-16: only an ordinary file is read, and only up to the limit.
    #[test]
    fn only_ordinary_files_of_a_bounded_size_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let e = read_file(dir.path()).unwrap_err().to_string();
        assert!(e.contains(NOT_A_FILE), "{e}");
        #[cfg(unix)]
        for dev in ["/dev/zero", "/dev/urandom"] {
            let e = read_file(Path::new(dev)).unwrap_err().to_string();
            assert!(e.contains(NOT_A_FILE), "{dev}: {e}");
            let e = load(Path::new(dev)).unwrap_err().to_string();
            assert!(e.contains(NOT_A_FILE), "{dev}: {e}");
        }
        #[cfg(unix)]
        {
            let fifo = dir.path().join("fifo.png");
            let made = std::process::Command::new("mkfifo").arg(&fifo).status();
            if made.is_ok_and(|s| s.success()) {
                let e = open_layers(&fifo).unwrap_err().to_string();
                assert!(e.contains(NOT_A_FILE), "{e}");
            }
        }
        let huge = dir.path().join("huge.tif");
        std::fs::File::create(&huge)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        let e = open_layers_path_noted(&huge).unwrap_err().to_string();
        assert!(e.contains(FILE_TOO_BIG) && e.contains("2.0 GB"), "{e}");
        assert!(check_size(MAX_FILE_BYTES as usize + 1).is_err());
        assert!(check_size(10).is_ok());
        let small = dir.path().join("small.bin");
        std::fs::write(&small, b"abc").unwrap();
        assert_eq!(read_file(&small).unwrap(), b"abc");
    }

    /// UX-256: what a typed Save As name downloads as.
    #[test]
    fn download_names() {
        assert_eq!(download_name("x.jpg").as_deref(), Ok("x.jpg"));
        assert_eq!(download_name("layers.ORA").as_deref(), Ok("layers.ORA"));
        assert_eq!(download_name("my picture").as_deref(), Ok("my picture.png"));
        assert_eq!(download_name("a/b.png").as_deref(), Ok("a_b.png"));
        assert_eq!(download_name(" a\\b.png ").as_deref(), Ok("a_b.png"));
        for typed in ["x.psd", "x.HEIC"] {
            let e = download_name(typed).unwrap_err();
            assert!(e.starts_with("Pixtorium can't write ."), "{e}");
            assert!(
                e.contains(".png") && e.contains(".jpg") && e.contains(".ora"),
                "{e}"
            );
        }
        assert!(download_name("").is_err());
        // Every format that can be written is named.
        let e = download_name("x.psd").unwrap_err();
        for f in Format::ALL {
            assert!(
                e.contains(&format!(".{},", f.extensions()[0])),
                "{f:?}: {e}"
            );
        }
    }

    /// W-23: the size is read from the header, before any decoding.
    #[test]
    fn dimensions_come_from_the_header() {
        let img = Image::new(37, 21, [1, 2, 3]);
        for f in [Format::Png, Format::Jpeg, Format::Bmp, Format::Tiff] {
            let bytes = encode(&img, f).unwrap();
            assert_eq!(dimensions(&bytes, None), Some((37, 21)), "{f:?}");
        }
        // A PSD header: 8BPS, version 1, reserved, 3 channels, then
        // height 4000 and width 10000.
        let mut psd = b"8BPS\x00\x01\x00\x00\x00\x00\x00\x00\x00\x03".to_vec();
        psd.extend(4000u32.to_be_bytes());
        psd.extend(10000u32.to_be_bytes());
        psd.extend([0u8; 16]);
        assert_eq!(dimensions(&psd, None), Some((10000, 4000)));
        assert_eq!(dimensions(b"nonsense", None), None);
    }

    /// TARGA packets never run from one scan line into the next, and the
    /// file reads back as written.
    #[test]
    fn tga_packets_stay_in_their_row() {
        // Rows of one color (runs that would join across lines), a row of
        // all different colors, and a mixed row.
        let (w, h) = (300, 4);
        let mut img = Image::new(w, h, [10, 20, 30]);
        for x in 0..w {
            img.set(x, 2, [x as u8, (x / 2) as u8, 7]);
            if x % 5 < 2 {
                img.set(x, 3, [200, 100, 50]);
            }
        }
        let bytes = encode(&img, Format::Targa).unwrap();
        assert_eq!(bytes[2], 10, "run-length");
        let mut at = 18;
        for _ in 0..h {
            let mut left = w;
            while left > 0 {
                let head = bytes[at] as usize;
                let n = (head & 0x7f) + 1;
                assert!(n <= left, "a packet crosses into the next row");
                at += 1 + if head & 0x80 != 0 { 3 } else { 3 * n };
                left -= n;
            }
        }
        assert_eq!(at, bytes.len());
        let back = load_bytes(&bytes, Some(Format::Targa)).unwrap();
        assert_eq!(back.px, img.px);
    }

    /// F-15: Netpbm pictures open, as in Photoshop: color (PPM,
    /// binary and text), gray (PGM) and black and white (PBM).
    #[test]
    fn netpbm_pictures_open() {
        let mut ppm = b"P6\n2 1\n255\n".to_vec();
        ppm.extend_from_slice(&[255, 0, 0, 0, 0, 255]);
        let img = load_bytes(&ppm, None).unwrap();
        assert_eq!(
            (img.w, img.h, img.px.clone()),
            (2, 1, vec![[255, 0, 0], [0, 0, 255]])
        );
        let text = load_bytes(b"P3\n1 1\n255\n10 20 30\n", None).unwrap();
        assert_eq!(text.px, vec![[10, 20, 30]]);
        let mut pgm = b"P5\n2 1\n255\n".to_vec();
        pgm.extend_from_slice(&[0, 200]);
        assert_eq!(load_bytes(&pgm, None).unwrap().px, vec![[0; 3], [200; 3]]);
        let pbm = load_bytes(b"P1\n2 1\n1 0\n", None).unwrap();
        assert_eq!(pbm.px, vec![[0; 3], [255; 3]], "1 is black in PBM");
    }

    /// UX-27: a writable name stays; a Photoshop name is offered as
    /// .ora with layers, .png without; no name gets a usable one.
    #[test]
    fn save_names_offer_a_writable_format() {
        assert_eq!(save_name("trip.jpg", false), "trip.jpg");
        assert_eq!(save_name("trip.jpg", true), "trip.ora", "UX-372");
        assert_eq!(save_name("work.ora", false), "work.ora");
        assert_eq!(save_name("layered.psd", true), "layered.ora");
        assert_eq!(save_name("flat.psd", false), "flat.png");
        assert_eq!(save_name("Sample photo", false), "Sample photo.png");
        assert_eq!(save_name("", true), "image.ora");
    }

    fn sample() -> Image {
        let mut img = Image::new(37, 11, [0, 0, 0]);
        for y in 0..img.h {
            for x in 0..img.w {
                img.set(x, y, [(x * 7) as u8, (y * 23) as u8, ((x ^ y) * 5) as u8]);
            }
        }
        img
    }

    #[test]
    fn transparency_survives_png_and_webp_and_jpeg_goes_over_white() {
        use crate::engine::layers::Stack;
        let dir = std::env::temp_dir().join(format!("pixtorium-alpha-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A cut-out: the left half transparent.
        let mut st = Stack::new(sample());
        if let Some(a) = st.active_alpha_mut() {
            for y in 0..a.h {
                for x in 0..a.w / 2 {
                    a.data[y * a.w + x] = 0;
                }
            }
        }
        for ext in ["png", "webp", "tif"] {
            let p = dir.join(format!("cut.{ext}"));
            save_layers(&p, &st, None).unwrap();
            let back = open_layers(&p).unwrap();
            let (rgb, alpha) = back.composite_rgba(None);
            assert_eq!(alpha.data[0], 0, "{ext}: transparent stays transparent");
            assert_eq!(alpha.data[sample().w - 1], 255, "{ext}");
            assert_eq!(rgb.get(30, 5), sample().get(30, 5), "{ext}: lossless color");
        }
        let p = dir.join("cut.jpg");
        save_layers(&p, &st, None).unwrap();
        let j = load(&p).unwrap();
        assert!(
            j.get(2, 2).iter().all(|&v| v > 245),
            "over white: {:?}",
            j.get(2, 2)
        );
        // Opaque pictures stay plain RGB.
        let opaque = Stack::new(sample());
        let bytes = encode_stack(&opaque, Format::Png).unwrap();
        assert!(load_bytes_rgba(&bytes, None).unwrap().1.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// UX-296: an export carries the watermark only when asked, after the
    /// scaling (so it follows the copy's size), and the picture is as it was.
    #[test]
    fn an_export_adds_the_watermark_only_when_asked() {
        use crate::engine::layers::Stack;
        let flat = Image::new(1200, 900, [60, 90, 120]);
        let st = Stack::new(flat.clone());
        crate::watermark::set(crate::watermark::Watermark {
            text: "© Test".into(),
            ..Default::default()
        });
        let e = Export {
            format: Format::Png,
            quality: 100,
            long_side: 0,
            strip_metadata: true,
            strip_location: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        let plain = load_bytes(&export(&st, &e).unwrap(), None).unwrap();
        assert_eq!(plain.px, flat.px, "not asked: untouched");
        let marked = load_bytes(&export(&st, &Export { mark: true, ..e }).unwrap(), None).unwrap();
        let n = marked
            .px
            .iter()
            .zip(&flat.px)
            .filter(|(a, b)| a != b)
            .count();
        assert!(n > 100, "{n}");
        // Scaled down to a third: the letters shrink with it.
        let small = load_bytes(
            &export(
                &st,
                &Export {
                    mark: true,
                    frame_ms: 0,
                    sharpen: 0,
                    long_side: 400,
                    ..e
                },
            )
            .unwrap(),
            None,
        )
        .unwrap();
        let k = small.px.iter().filter(|p| **p != [60, 90, 120]).count();
        assert!(k > 10 && k * 4 < n, "{k} against {n}");
    }

    /// #643: an animated GIF fits a size limit: the frames are scaled down
    /// until the file is at most that many bytes, and every frame stays.
    #[test]
    fn an_animated_gif_fits_a_size_limit() {
        use crate::engine::layers::{Content, LayerCmd, Stack};
        let noisy = |k: usize| {
            let mut img = Image::new(240, 180, [0; 3]);
            for y in 0..180 {
                for x in 0..240 {
                    let v = ((x * 7 + y * 13 + k * 40) % 251) as u8;
                    img.set(x, y, [v, v.wrapping_mul(3), 255 - v]);
                }
            }
            img
        };
        let mut st = Stack::new(noisy(0));
        for _ in 0..3 {
            st.apply_cmd(&LayerCmd::Duplicate, None).unwrap();
        }
        for k in 1..4 {
            let Content::Pixels { img, .. } = &mut st.layers[k].content else {
                panic!()
            };
            *img = noisy(k);
        }
        let e = Export {
            format: Format::Gif,
            quality: 100,
            long_side: 0,
            strip_metadata: true,
            strip_location: false,
            mark: false,
            frame_ms: 100,
            sharpen: 0,
        };
        let big = export(&st, &e).unwrap().len();
        let limit = big / 3;
        let fitted = fit_export(&st, &e, limit).expect("a size that fits");
        assert!(
            fitted.long_side > 0 && fitted.long_side < 240,
            "{}",
            fitted.long_side
        );
        let bytes = export(&st, &fitted).unwrap();
        assert!(bytes.len() <= limit, "{} > {limit}", bytes.len());
        assert_eq!(gif_frames(&bytes), 4, "every frame stays");
    }

    /// UX-300: an export can be an animation of the layers (GIF, WebP): a
    /// frame for each visible pixel layer, bottom first, with the delay; a
    /// single layer is a still picture.
    #[test]
    fn an_export_can_animate_the_layers() {
        use crate::engine::layers::{Content, LayerCmd, Stack};
        let solid = |c| Image::new(40, 30, c);
        let mut st = Stack::new(solid([255, 0, 0]));
        st.apply_cmd(&LayerCmd::Duplicate, None).unwrap();
        st.apply_cmd(&LayerCmd::Duplicate, None).unwrap();
        for (k, c) in [(1, [0, 255, 0]), (2, [0, 0, 255])] {
            let Content::Pixels { img, .. } = &mut st.layers[k].content else {
                panic!()
            };
            *img = solid(c);
        }
        let e = Export {
            format: Format::Gif,
            quality: 100,
            long_side: 0,
            strip_metadata: true,
            strip_location: false,
            mark: false,
            frame_ms: 120,
            sharpen: 0,
        };
        let gif = export(&st, &e).unwrap();
        assert_eq!(gif_frames(&gif), 3);
        {
            use image::AnimationDecoder;
            let dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&gif)).unwrap();
            let frames = dec.into_frames().collect_frames().unwrap();
            assert_eq!(frames.len(), 3);
            assert_eq!(frames[0].delay().numer_denom_ms(), (120, 1));
            let px = |k: usize| *frames[k].buffer().get_pixel(10, 10);
            assert!(px(0)[0] > 200 && px(0)[1] < 60, "red first: {:?}", px(0));
            assert!(px(1)[1] > 200 && px(1)[0] < 60, "then green: {:?}", px(1));
            assert!(px(2)[2] > 200 && px(2)[0] < 60, "then blue: {:?}", px(2));
        }
        let webp = export(
            &st,
            &Export {
                format: Format::WebP,
                ..e
            },
        )
        .unwrap();
        assert_eq!(webp_frames(&webp), 3);
        // A hidden layer is not a frame; one layer alone is a still.
        st.layers[1].visible = false;
        assert_eq!(gif_frames(&export(&st, &e).unwrap()), 2);
        let one = Stack::new(solid([9, 9, 9]));
        assert_eq!(gif_frames(&export(&one, &e).unwrap()), 1);
        assert_eq!(animation_frames(&one), 1);
        // Not asked (0 ms): the visible result, one picture.
        let still = export(&st, &Export { frame_ms: 0, ..e }).unwrap();
        assert_eq!(gif_frames(&still), 1);
    }

    #[test]
    fn export_scales_down_and_sets_quality() {
        use crate::engine::layers::Stack;
        let mut big = Image::new(400, 200, [0, 0, 0]);
        for (i, p) in big.px.iter_mut().enumerate() {
            *p = [(i % 251) as u8, (i % 13 * 19) as u8, (i % 7 * 36) as u8];
        }
        let st = Stack::new(big);
        let e = Export {
            format: Format::Jpeg,
            quality: 30,
            long_side: 100,
            strip_metadata: false,
            strip_location: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        let small = load_bytes(&export(&st, &e).unwrap(), None).unwrap();
        assert_eq!((small.w, small.h), (100, 50));
        let lo = export(&st, &Export { long_side: 0, ..e }).unwrap().len();
        let hi = export(
            &st,
            &Export {
                long_side: 0,
                strip_metadata: false,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
                quality: 95,
                ..e
            },
        )
        .unwrap()
        .len();
        assert!(hi > lo, "quality matters: {lo} vs {hi}");
        let same = export(
            &st,
            &Export {
                format: Format::Png,
                quality: 100,
                long_side: 4000,
                strip_metadata: false,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
            },
        )
        .unwrap();
        assert_eq!(load_bytes(&same, None).unwrap().w, 400, "never enlarged");
    }

    #[test]
    fn lossless_round_trips() {
        let dir = std::env::temp_dir().join(format!("pixtorium-fmt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = sample();
        for ext in ["bmp", "tif", "tga", "pcx", "png"] {
            let p = dir.join(format!("t.{ext}"));
            save(&p, &img, None).unwrap();
            assert_eq!(load(&p).unwrap(), img, "{ext}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A JPEG with an EXIF orientation tag (TIFF little-endian, one entry).
    fn jpeg_with_orientation(img: &Image, orientation: u16) -> Vec<u8> {
        let jpeg = encode(img, Format::Jpeg).unwrap();
        let mut tiff = b"II*\0\x08\0\0\0\x01\0".to_vec();
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&(orientation as u32).to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&app1);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    /// F-13: a photo's details ride on the stack from open to save,
    /// the orientation written as 1; an export can leave them out; a save
    /// through the layered path survives a flatten.
    #[test]
    fn photo_details_survive_a_save() {
        let img = Image::new(8, 6, [90, 80, 70]);
        let (mut stack, _) =
            open_layers_noted(&jpeg_with_orientation(&img, 1), Some(Format::Jpeg)).unwrap();
        let exif = stack
            .metadata
            .exif
            .clone()
            .expect("the EXIF block came along");
        assert_eq!(
            exif[18], 1,
            "the orientation value, after the 8-byte header, the count and the entry's tag, type and count"
        );
        stack.metadata.exif.as_mut().unwrap()[18] = 6; // as if the camera were turned
        for f in [Format::Jpeg, Format::Png, Format::WebP] {
            let saved = encode_stack(&stack, f).unwrap();
            let got = metadata::read(&saved).exif.expect("kept");
            assert_eq!(got[18], 1, "{f:?}: orientation written as 1");
            assert_eq!(got[..18], exif[..18], "{f:?}");
            let e = Export {
                format: f,
                quality: 90,
                long_side: 4,
                strip_metadata: false,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
            };
            assert!(
                metadata::read(&export(&stack, &e).unwrap()).exif.is_some(),
                "{f:?} export"
            );
            let e = Export {
                strip_metadata: true,
                strip_location: false,
                mark: false,
                frame_ms: 0,
                sharpen: 0,
                ..e
            };
            assert!(
                metadata::read(&export(&stack, &e).unwrap()).is_empty(),
                "{f:?} stripped"
            );
        }
        assert!(metadata::read(&encode_stack(&stack, Format::Tiff).unwrap()).is_empty());
        stack.flatten();
        assert!(stack.metadata.exif.is_some(), "a flatten keeps the details");
        let (plain, _) = open_layers_noted(&encode(&img, Format::Png).unwrap(), None).unwrap();
        assert!(plain.metadata.is_empty());
    }

    /// F-1: a phone photo opens the right way up.
    #[test]
    fn exif_orientation_is_applied_on_open() {
        // 40 x 20, red on the left half, blue on the right.
        let mut img = Image::new(40, 20, [0, 0, 255]);
        for y in 0..20 {
            for x in 0..20 {
                img.set(x, y, [255, 0, 0]);
            }
        }
        let near = |p: [u8; 3], q: [u8; 3]| {
            p.iter()
                .zip(q)
                .all(|(a, b)| (*a as i32 - b as i32).abs() < 40)
        };
        let plain = load_bytes(&jpeg_with_orientation(&img, 1), None).unwrap();
        assert_eq!((plain.w, plain.h), (40, 20));
        // 6: the camera was turned; shown rotated 90 degrees clockwise.
        let turned = load_bytes(&jpeg_with_orientation(&img, 6), None).unwrap();
        assert_eq!((turned.w, turned.h), (20, 40), "portrait");
        assert!(
            near(turned.get(10, 5), [255, 0, 0]),
            "the left half is now on top"
        );
        assert!(near(turned.get(10, 35), [0, 0, 255]));
        // 3: upside down.
        let flipped = load_bytes(&jpeg_with_orientation(&img, 3), None).unwrap();
        assert_eq!((flipped.w, flipped.h), (40, 20));
        assert!(
            near(flipped.get(5, 10), [0, 0, 255]),
            "the right half is now on the left"
        );
        let (rgba, _) = load_bytes_rgba(&jpeg_with_orientation(&img, 6), None).unwrap();
        assert_eq!((rgba.w, rgba.h), (20, 40), "the RGBA path too");
    }

    /// F-2: known formats that cannot be opened say what to do. (HEIC
    /// opens since F-14; a damaged one says so, and another HEIF coding says
    /// it is not read.)
    #[test]
    fn other_heif_avif_pdf_and_svg_say_what_to_do() {
        let mut heic = vec![0, 0, 0, 0x18];
        heic.extend_from_slice(b"ftypheic\0\0\0\0mif1heic");
        let e = load_bytes(&heic, None).unwrap_err().to_string();
        assert!(
            e.starts_with("Error in image file structure: HEIC picture"),
            "{e}"
        );
        let mut other = vec![0, 0, 0, 0x18];
        other.extend_from_slice(b"ftypmif1\0\0\0\0mif1miaf");
        let e = load_bytes(&other, None).unwrap_err().to_string();
        assert!(
            e.starts_with("This HEIF picture's coding can't be opened yet"),
            "{e}"
        );
        assert!(e.contains(NOT_YET));
        let mut avif = vec![0, 0, 0, 0x1c];
        avif.extend_from_slice(b"ftypavif\0\0\0\0avifmif1");
        let e = load_bytes(&avif, None).unwrap_err().to_string();
        // The desktop opens AVIF (F-23: this one is empty, so damaged); the
        // browser build says it can't yet.
        #[cfg(not(target_arch = "wasm32"))]
        assert!(e.contains("AVIF picture"), "{e}");
        #[cfg(target_arch = "wasm32")]
        assert!(e.starts_with("AVIF pictures"), "{e}");
        // #651: a PDF and an SVG are drawn; a damaged one says so.
        assert!(
            load_bytes(b"%PDF-1.7\n", None)
                .unwrap_err()
                .to_string()
                .starts_with("this PDF can't be read")
        );
        let svg = br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"/>"#;
        // (An empty drawing is a clear picture; a broken one says so.)
        let (_, clear) = load_bytes_rgba(svg, None).unwrap();
        assert!(clear.is_some_and(|m| m.data.iter().all(|&a| a == 0)));
        assert!(
            load_bytes(b"<svg xmlns='http://www.w3.org/2000/svg'><", None)
                .err()
                .is_some_and(|e| e.to_string().starts_with("this SVG drawing can't be read"))
        );
        assert!(load_bytes_rgba(&heic, None).is_err());
        // An ordinary MP4 is not mistaken for a photo format.
        let mut mp4 = vec![0, 0, 0, 0x18];
        mp4.extend_from_slice(b"ftypisom\0\0\0\0");
        assert!(not_yet(&mp4).is_none());
    }

    /// 16-bit samples with a smooth ramp in them (every step of 16 bits
    /// across a 64-pixel row, so 8 bits would show 8 equal bands).
    fn ramp16() -> (usize, usize, Vec<crate::depth::Rgb16>) {
        let v = (0..64 * 8)
            .map(|i| {
                let x = (i % 64) as u16;
                [
                    20_000 + x * 9,
                    30_000 + x * 5,
                    65535 - x * 3 - (i / 64) as u16,
                ]
            })
            .collect();
        (64, 8, v)
    }

    /// L-110: a 16-bit PNG or TIFF opens as a 16-bit layer, says nothing,
    /// and saving writes every sample back (within 1 of 65,535); 8-bit
    /// files open as 8-bit layers.
    #[test]
    fn sixteen_bit_files_open_and_save_at_16_bits() {
        let (w, h, v) = ramp16();
        for format in [Format::Png, Format::Tiff] {
            let file = encode_16(&v, None, (w, h), format).unwrap();
            assert_eq!(deep_color(&file, None), Some(16), "{format:?}");
            let (stack, notes) = open_layers_noted(&file, None).unwrap();
            assert!(notes.is_empty(), "{notes:?}");
            assert!(stack.layers[0].is_deep() && stack.is_deep());
            let again = encode_stack(&stack, format).unwrap();
            assert_eq!(deep_color(&again, None), Some(16), "{format:?}");
            let (back, ..) = load_deep(&again, None).unwrap().unwrap();
            let (orig, _, d) = load_deep(&file, None).unwrap().unwrap();
            assert_eq!(back, orig);
            let _ = d;
            let samples = |bytes: &[u8]| -> Vec<u16> {
                image::load_from_memory(bytes)
                    .unwrap()
                    .into_rgb16()
                    .into_raw()
            };
            for (a, b) in samples(&again).iter().zip(&samples(&file)) {
                assert!(a.abs_diff(*b) <= 1, "{a} {b}");
            }
        }
        let eight = encode(&Image::new(2, 2, [1, 2, 3]), Format::Png).unwrap();
        let (stack, _) = open_layers_noted(&eight, None).unwrap();
        assert!(!stack.is_deep());
        assert_eq!(deep_color(&eight, None), None);
        assert_eq!(deep_color(b"not an image", None), None);
        let flat = encode_stack(&stack, Format::Png).unwrap();
        assert_eq!(deep_color(&flat, None), None);
    }

    /// L-110: a 16-bit file with transparency keeps both.
    #[test]
    fn sixteen_bit_transparency_is_kept() {
        let (w, h, v) = ramp16();
        let mut cut = crate::core::Mask::full(w, h);
        cut.data[10] = 0;
        cut.data[11] = 100;
        for format in [Format::Png, Format::Tiff] {
            let file = encode_16(&v, Some(&cut), (w, h), format).unwrap();
            let (stack, _) = open_layers_noted(&file, None).unwrap();
            assert!(stack.layers[0].is_deep());
            assert_eq!(stack.active_alpha().unwrap().data[10..12], [0, 100]);
            let (_, alpha) = stack.composite_16(false);
            assert_eq!(alpha.data[10..12], [0, 100]);
            let again = encode_stack(&stack, format).unwrap();
            assert_eq!(deep_color(&again, None), Some(16));
        }
    }

    /// F-7: a file with more than 16 bits (floating point) says Pixtorium
    /// keeps 16.
    #[test]
    fn floating_point_files_say_they_become_16_bit() {
        use tiff::encoder::{TiffEncoder, colortype};
        let mut out = std::io::Cursor::new(Vec::new());
        TiffEncoder::new(&mut out)
            .unwrap()
            .write_image::<colortype::RGB32Float>(2, 1, &[0.0, 0.5, 1.0, 0.25, 0.5, 0.75])
            .unwrap();
        let file = out.into_inner();
        assert_eq!(deep_color(&file, None), Some(32));
        let (stack, notes) = open_layers_noted(&file, None).unwrap();
        assert!(
            notes
                .iter()
                .any(|n| n.contains("32 bits per color channel; Pixtorium keeps 16")),
            "{notes:?}"
        );
        assert!(stack.layers[0].is_deep());
    }

    /// F-12: a WebP has a quality (a fraction of the lossless size,
    /// close to the picture, transparency kept), and a TIFF is compressed
    /// and still exact, with and without transparency.
    /// a lossy WebP's transparency is compressed: about as small as
    /// the PNG for a simple cutout, and every alpha value reads back
    /// exactly, simple or noisy.
    #[test]
    fn webp_transparency_is_compressed_and_exact() {
        let (w, h) = (200, 150);
        let img = Image::new(w, h, [200, 60, 30]);
        let mut cut = crate::core::Mask::full(w, h);
        for (i, a) in cut.data.iter_mut().enumerate() {
            let (x, y) = ((i % w) as i64 - 100, (i / w) as i64 - 75);
            *a = if x * x + y * y < 60 * 60 { 255 } else { 0 };
        }
        let webp = encode_webp(&img, Some(&cut), 80).unwrap();
        let png = encode_rgba(&img, &cut, Format::Png).unwrap();
        assert!(
            webp.len() < png.len() * 3,
            "WebP {} against PNG {}",
            webp.len(),
            png.len()
        );
        let mut seed = 7u32;
        let mut noisy = crate::core::Mask::full(w, h);
        for (i, a) in noisy.data.iter_mut().enumerate() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *a = if i % 3 == 0 {
                (seed >> 24) as u8
            } else {
                (i % 256) as u8
            };
        }
        for mask in [&cut, &noisy] {
            let file = encode_webp(&img, Some(mask), 80).unwrap();
            let (_, m) = load_bytes_rgba(&file, None).unwrap();
            assert_eq!(
                m.expect("a mask").data,
                mask.data,
                "alpha read back exactly"
            );
        }
    }

    #[test]
    fn webp_has_a_quality_and_tiff_is_compressed() {
        const SAMPLE: &[u8] = include_bytes!("../../assets/sample.jpg");
        let img = load_bytes(SAMPLE, None).unwrap();
        let img = crate::ops::transform::resize(&img, 701, 467); // odd sizes too
        let (w, h) = (img.w, img.h);
        let lossless = encode(&img, Format::WebP).unwrap();
        let q80 = encode_webp(&img, None, 80).unwrap();
        assert!(
            q80.len() * 3 < lossless.len(),
            "{} of {}",
            q80.len(),
            lossless.len()
        );
        let q40 = encode_webp(&img, None, 40).unwrap();
        assert!(q40.len() < q80.len());
        assert_eq!(
            encode_webp(&img, None, 100).unwrap(),
            lossless,
            "100 is lossless"
        );
        let back = load_bytes(&q80, None).unwrap();
        assert_eq!((back.w, back.h), (w, h));
        let se: f64 = img
            .px
            .iter()
            .zip(&back.px)
            .flat_map(|(a, b)| (0..3).map(move |c| (a[c] as f64 - b[c] as f64).powi(2)))
            .sum();
        let psnr = 10.0 * (255.0f64 * 255.0 / (se / (w * h * 3) as f64)).log10();
        assert!(psnr > 33.0, "quality 80 is {psnr:.1} dB from the picture");
        // Transparency survives a lossy WebP (the alpha is kept apart).
        let mut mask = crate::core::Mask::full(w, h);
        for (i, a) in mask.data.iter_mut().enumerate() {
            if i % w < w / 2 {
                *a = 40;
            }
        }
        let (c, m) = load_bytes_rgba(&encode_webp(&img, Some(&mask), 80).unwrap(), None).unwrap();
        assert_eq!((c.w, c.h), (w, h));
        let m = m.expect("a mask");
        assert!(
            m.data
                .iter()
                .zip(&mask.data)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
        // The export path takes the WebP quality too, and 100 stays lossless.
        let stack = crate::engine::layers::Stack::new(img.clone());
        let e = |quality| Export {
            format: Format::WebP,
            quality,
            long_side: 0,
            strip_metadata: false,
            strip_location: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        assert!(export(&stack, &e(80)).unwrap().len() * 3 < lossless.len());
        assert_eq!(export(&stack, &e(100)).unwrap(), lossless);
        // TIFF: Deflate with the predictor, exact.
        let tif = encode(&img, Format::Tiff).unwrap();
        assert!(
            tif.len() * 10 < w * h * 3 * 8,
            "{} of {}",
            tif.len(),
            w * h * 3
        );
        assert_eq!(load_bytes(&tif, None).unwrap().px, img.px);
        let (c, m) =
            load_bytes_rgba(&encode_rgba(&img, &mask, Format::Tiff).unwrap(), None).unwrap();
        assert_eq!(c.px, img.px);
        assert_eq!(m.unwrap().data, mask.data);
    }

    /// F-9: PNGs are written with the balanced setting and adaptive filters:
    /// smaller than the library's fast default on a photographic picture,
    /// and the same pixels.
    #[test]
    fn png_files_are_written_compactly_and_exactly() {
        let (w, h) = (160, 120);
        let mut img = Image::new(w, h, [0, 0, 0]);
        let mut seed = 5u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = (seed >> 28) as i32;
                let v = |base: i32| (base + n).clamp(0, 255) as u8;
                img.px[y * w + x] = [v(x as i32), v(y as i32 * 2), v(((x + y) / 2) as i32)];
            }
        }
        let ours = encode(&img, Format::Png).unwrap();
        let mut fast = std::io::Cursor::new(Vec::new());
        img.to_rgb_image()
            .write_to(&mut fast, image::ImageFormat::Png)
            .unwrap();
        assert!(
            ours.len() < fast.get_ref().len(),
            "{} vs {}",
            ours.len(),
            fast.get_ref().len()
        );
        assert_eq!(load_bytes(&ours, None).unwrap(), img);
        // With transparency too.
        let alpha = crate::core::Mask {
            w,
            h,
            data: (0..w * h).map(|i| (i % 251) as u8).collect(),
        };
        let bytes = encode_rgba(&img, &alpha, Format::Png).unwrap();
        let (back, a) = load_bytes_rgba(&bytes, None).unwrap();
        assert_eq!(a.unwrap().data, alpha.data);
        assert_eq!(back.px[5 * w + 7], img.px[5 * w + 7]);
    }

    /// F-11: an 8-bit palette TIFF opens as the RGB picture its color
    /// map describes (uncompressed and LZW; through the transparency path
    /// too, with no mask), and one with fewer bits per index is named as
    /// such, not "RGBPalette with bits per sample [4] is unsupported".
    #[test]
    fn a_palette_tiff_opens() {
        let unhex = |hex: &str| -> Vec<u8> {
            (0..hex.len() / 2)
                .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
                .collect()
        };
        // 4x4, uncompressed, columns red, green, blue, red (Pillow's convert('P')).
        let plain = unhex(
            "49492a00080000000a000001040001000000040000000101040001000000040000000201030001000000080000000301030001000000010000000601030001000000030000001101040001000000860600001601040001000000040000001701040001000000100000001c01030001000000010000004001030000030000860000000000000000ff000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000ff000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000ff000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000010200000102000001020000010200",
        );
        let img = load_bytes(&plain, None).unwrap();
        assert_eq!((img.w, img.h), (4, 4));
        for y in 0..4 {
            assert_eq!(img.get(0, y), [255, 0, 0]);
            assert_eq!(img.get(1, y), [0, 255, 0]);
            assert_eq!(img.get(2, y), [0, 0, 255]);
            assert_eq!(img.get(3, y), [255, 0, 0]);
        }
        let (img2, mask) = load_bytes_rgba(&plain, Some(Format::Tiff)).unwrap();
        assert_eq!(img2.px, img.px);
        assert!(mask.is_none());
        // 3x2, LZW: red green blue / blue green red.
        let lzw = unhex(
            "49492a0012000000800000202010040101000a000001030001000000030000000101030001000000020000000201030001000000080000000301030001000000050000000601030001000000030000001101040001000000080000001601030001000000020000001701040001000000090000001c01030001000000010000004001030000030000900000000000000000ff000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000ff000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000ff0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
        );
        let img = load_bytes(&lzw, None).unwrap();
        assert_eq!((img.w, img.h), (3, 2));
        assert_eq!(img.get(0, 0), [255, 0, 0]);
        assert_eq!(img.get(1, 0), [0, 255, 0]);
        assert_eq!(img.get(2, 0), [0, 0, 255]);
        assert_eq!(img.get(0, 1), [0, 0, 255]);
        assert_eq!(img.get(2, 1), [255, 0, 0]);
        // The same file with BitsPerSample patched to 4 is still refused, by name.
        let mut four = plain.clone();
        let at = four
            .windows(4)
            .position(|w| w == [0x02, 0x01, 0x03, 0x00])
            .unwrap();
        assert_eq!(four[at + 8], 8);
        four[at + 8] = 4;
        let e = load_bytes(&four, None).unwrap_err().to_string();
        assert!(
            e.starts_with("Indexed-color (palette) TIFF files with fewer than 8 bits"),
            "{e}"
        );
        assert!(e.contains(NOT_YET));
        // Not a palette file: the helper stays out of the way.
        assert!(palette_tiff_as_gray(b"II*\0\x08\0\0\0\0\0\0\0").is_none());
    }

    /// F-6: a camera RAW file says it is RAW and what to do, not "Unknown
    /// file format"; an ordinary TIFF is still opened.
    /// #304: a camera RAW file opens as a 16-bit layer (L-110), the 8-bit
    /// picture the same as the plain open gives.
    #[test]
    fn a_raw_file_opens_at_sixteen_bits() {
        let dng = raw::tests::sample_dng(24, 16, 1);
        let (img, alpha, deep) = load_deep(&dng, None).unwrap().expect("16 bits");
        assert!(alpha.is_none());
        assert_eq!((img.w, img.h), (24, 16));
        let plain = raw::decode_dng(&dng).unwrap();
        for (a, b) in img.px.iter().zip(&plain.px) {
            for c in 0..3 {
                assert!((a[c] as i32 - b[c] as i32).abs() <= 1, "{a:?} vs {b:?}");
            }
        }
        assert_eq!(deep.to_u16(&img).len(), 24 * 16);
        assert!(load_deep(b"not a file", None).unwrap().is_none());
    }

    /// F-6h: a CR3 whose sensor data is read opens developed at 16 bits and
    /// without the note of F-6g; one the reader refuses falls back to the
    /// camera's JPEG with that note.
    #[test]
    fn a_cr3_opens_from_the_sensor_data_or_falls_back_to_the_jpeg() {
        let jpeg = encode_jpeg(&Image::new(64, 48, [200, 40, 40]), 90).unwrap();
        let mut good = raw_crx::tests::SMALL.to_vec();
        good.extend_from_slice(&jpeg);
        let (stack, notes) = open_layers_noted(&good, None).unwrap();
        assert!(stack.layers[0].deep.is_some(), "16 bits");
        assert_eq!((stack.w, stack.h), (88, 88));
        assert!(notes.is_empty(), "{notes:?}");
        // The same file with its sensor data damaged: the JPEG, and the note.
        let mut damaged = raw_crx::tests::SMALL.to_vec();
        let at = damaged.len() - 3000;
        damaged[at - 12_000..at].fill(0);
        damaged.extend_from_slice(&jpeg);
        let (stack, notes) = open_layers_noted(&damaged, None).unwrap();
        assert_eq!((stack.w, stack.h), (64, 48));
        assert!(
            notes
                .iter()
                .any(|n| n.contains("Canon CR3 file is shown as the camera's own JPEG (64 × 48")),
            "{notes:?}"
        );
    }

    #[test]
    fn camera_raw_files_say_what_to_do() {
        // An older Canon layout (CR2 opens, F-6a).
        let mut cr2 = b"II*\0\x10\0\0\0CR\x01\0".to_vec();
        cr2.resize(64, 0);
        let mut cr3 = vec![0, 0, 0, 0x18];
        cr3.extend_from_slice(b"ftypcrx \0\0\0\0crx isom");
        for raw in [
            cr2,
            cr3,
            b"IIRO\x08\0\0\0".to_vec(),
            b"IIU\0\x18\0\0\0".to_vec(),
        ] {
            let e = load_bytes(&raw, None).unwrap_err().to_string();
            assert!(e.starts_with("Camera RAW files can't be opened yet"), "{e}");
            assert!(e.contains(NOT_YET));
        }
        // A plain TIFF header is not RAW.
        assert!(not_yet(b"II*\0\x08\0\0\0\0\0\0\0").is_none());
        // A Canon CR2 or a Fujifilm RAF that is damaged says so, never the
        // refusal above (both open, F-6a, F-6f).
        let mut bad = b"II*\0\x10\0\0\0CR\x02\0".to_vec();
        bad.resize(64, 0);
        for bad in [bad, b"FUJIFILMCCD-RAW 0201".to_vec()] {
            let e = load_bytes(&bad, None).unwrap_err().to_string();
            assert!(
                !e.starts_with("Camera RAW files can't be opened yet"),
                "{e}"
            );
        }
    }

    /// F-3: a multi-page TIFF is counted, a single page and other files are
    /// not, and damaged or looping directory chains end.
    #[test]
    fn a_multipage_tiff_is_counted() {
        use image::ImageEncoder;
        let page = |w: u32| {
            let mut out = Vec::new();
            image::codecs::tiff::TiffEncoder::new(std::io::Cursor::new(&mut out))
                .write_image(
                    &vec![7u8; (w * 3) as usize],
                    w,
                    1,
                    image::ExtendedColorType::Rgb8,
                )
                .unwrap();
            out
        };
        let one = page(2);
        assert_eq!(icc::tiff_pages(&one), 1);
        assert_eq!(icc::tiff_pages(b"\x89PNG"), 0);
        // Chain a second directory: point the first's next-IFD at a copy of itself
        // appended at the end (a loop must still end).
        let mut two = one.clone();
        let le = &two[..2] == b"II";
        let ifd = {
            let b = [two[4], two[5], two[6], two[7]];
            (if le {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }) as usize
        };
        let n = {
            let b = [two[ifd], two[ifd + 1]];
            (if le {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            }) as usize
        };
        let next_at = ifd + 2 + n * 12;
        let second = two.len() as u32;
        let copy = two[ifd..next_at + 4].to_vec();
        two.extend_from_slice(&copy);
        let ptr = if le {
            second.to_le_bytes()
        } else {
            second.to_be_bytes()
        };
        two[next_at..next_at + 4].copy_from_slice(&ptr);
        assert_eq!(icc::tiff_pages(&two), 2);
        // The copy points back at the first (next = 0 in the copy): a loop.
        let end = two.len();
        let first = (ifd as u32).to_le_bytes();
        let first = if le {
            first
        } else {
            (ifd as u32).to_be_bytes()
        };
        two[end - 4..].copy_from_slice(&first);
        assert!(icc::tiff_pages(&two) >= 2, "a loop ends");
        for n in 0..two.len() {
            let _ = icc::tiff_pages(&two[..n]);
        }
    }

    /// F-3: animated PNG and WebP are counted from their chunks; stills and
    /// damaged files are not animations.
    #[test]
    fn animated_png_and_webp_are_counted() {
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let mut c = (data.len() as u32).to_be_bytes().to_vec();
            c.extend(kind);
            c.extend(data);
            c.extend([0u8; 4]);
            c
        };
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(chunk(b"IHDR", &[0; 13]));
        png.extend(chunk(b"acTL", &[0, 0, 0, 3, 0, 0, 0, 0]));
        png.extend(chunk(b"IDAT", &[0; 4]));
        assert_eq!(png_frames(&png), 3);
        assert_eq!(animation(&png), Some(("PNG", 3)));
        let mut still = b"\x89PNG\r\n\x1a\n".to_vec();
        still.extend(chunk(b"IHDR", &[0; 13]));
        still.extend(chunk(b"IDAT", &[0; 4]));
        assert_eq!(png_frames(&still), 0);
        let le = |kind: &[u8; 4], data: &[u8]| {
            let mut c = kind.to_vec();
            c.extend((data.len() as u32).to_le_bytes());
            c.extend(data);
            if data.len() % 2 == 1 {
                c.push(0);
            }
            c
        };
        let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
        webp.extend(le(b"VP8X", &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        webp.extend(le(b"ANMF", &[0; 17]));
        webp.extend(le(b"ANMF", &[0; 16]));
        assert_eq!(webp_frames(&webp), 2);
        assert_eq!(animation(&webp), Some(("WebP", 2)));
        let mut one = b"RIFF\0\0\0\0WEBP".to_vec();
        one.extend(le(b"VP8 ", &[0; 10]));
        assert_eq!(animation(&one), None);
        // Cut anywhere, never a panic.
        for n in 0..webp.len() {
            let _ = animation(&webp[..n]);
        }
        for n in 0..png.len() {
            let _ = animation(&png[..n]);
        }
    }

    /// F-3: an animated GIF is counted and noted on open.
    #[test]
    fn an_animated_gif_is_noted() {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame, RgbaImage};
        let mut bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut bytes);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for c in [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
                let img = RgbaImage::from_pixel(20, 15, image::Rgba(c));
                enc.encode_frame(Frame::from_parts(
                    img,
                    0,
                    0,
                    Delay::from_numer_denom_ms(100, 1),
                ))
                .unwrap();
            }
        }
        assert_eq!(gif_frames(&bytes), 3);
        let (stack, notes) = open_layers_noted(&bytes, None).unwrap();
        assert_eq!(stack.layers.len(), 1);
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("This GIF is an animation of 3 frames")),
            "{notes:?}"
        );
        let still = encode(&Image::new(5, 5, [1, 2, 3]), Format::Gif).unwrap();
        assert_eq!(gif_frames(&still), 1);
        assert!(
            open_layers_noted(&still, None).unwrap().1.is_empty(),
            "a still GIF has no note"
        );
        assert_eq!(gif_frames(b"\x89PNG...."), 0);
        assert_eq!(gif_frames(&bytes[..20]), 0, "cut short: no frame read");
    }
}
