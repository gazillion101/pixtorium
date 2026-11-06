//! Canon CR2 (F-6a): a TIFF whose raw IFD holds the sensor's mosaic as one
//! lossless JPEG, spread over vertical slices; the colors are fitted to the
//! file's own full-size JPEG preview, because the file carries no color
//! matrix. The steps after the mosaic is unpacked are those of a DNG.

use super::raw::{Ifd, M3, Plane, Raw, Tiff, bad, develop, lossless_jpeg_frame};
use super::raw_fit::{clip_levels, fit_colors, white_level};
use super::{Error, Result};
use crate::core::Image;

const T_STRIP_OFFSETS: u16 = 273;
const T_ORIENTATION: u16 = 274;
const T_STRIP_BYTES: u16 = 279;
const T_EXIF: u16 = 0x8769;
const T_MAKER_NOTE: u16 = 0x927C;
/// Canon's slices: [slices - 1, width of each, width of the last].
const T_CR2_SLICE: u16 = 0xC640;
/// Canon's own tags of the raw IFD (older files have no slice table).
const T_CR2_RAW: [u16; 3] = [0xC5D8, 0xC5E0, 0xC640];
/// The maker note's sensor info: the borders of the active area.
const N_SENSOR_INFO: u16 = 0xE0;

/// A typical Canon camera's colors, white balanced, to linear sRGB (every
/// row sums to 1, so gray stays gray): the mean of the color matrices of the
/// 5D Mark III, the 6D and the 20D. The fit starts from it.
const CANON_COLOR: M3 = [
    [1.91, -1.031, 0.121],
    [-0.165, 1.55, -0.385],
    [0.028, -0.476, 1.448],
];

const MAX_PIXELS: usize = 600_000_000;

const SRAW: &str = crate::i18n::n_(
    "Canon sRAW and mRAW files (the reduced-size RAW) can't be opened yet. Shoot full-size RAW, or export a JPEG or TIFF from Canon's software, then open that.",
);

/// Is this a Canon CR2 (a little-endian TIFF with "CR" and version 2 at 8)?
pub fn is_cr2(b: &[u8]) -> bool {
    b.len() > 16 && b.starts_with(b"II*\0") && &b[8..10] == b"CR" && b[10] == 2
}

/// Opens a CR2 as an sRGB picture.
pub fn decode_cr2(bytes: &[u8]) -> Result<Image> {
    Ok(develop(&read_cr2(bytes)?))
}

fn ints(t: &Tiff, ifd: &Ifd, tag: u16) -> Vec<i64> {
    ifd.entry(tag)
        .and_then(|e| t.ints(e).ok())
        .unwrap_or_default()
}

/// The mosaic put back in place from Canon's slices: the JPEG's samples are
/// the first slice top to bottom, then the second, and so on.
fn place_slices(stream: &[u16], slices: &[usize], w: usize, h: usize) -> Vec<u16> {
    let mut out = vec![0u16; w * h];
    let (n, sw, last) = (slices[0], slices[1], slices[2]);
    let widths: Vec<usize> = (0..n).map(|_| sw).chain([last]).collect();
    let (mut at, mut x0) = (0usize, 0usize);
    for sl in widths {
        for y in 0..h {
            let row = &stream[at + y * sl..at + (y + 1) * sl];
            out[y * w + x0..y * w + x0 + sl].copy_from_slice(row);
        }
        at += sl * h;
        x0 += sl;
    }
    out
}

pub(super) fn read_cr2(bytes: &[u8]) -> Result<Raw> {
    let t = Tiff::new(bytes)?;
    // The IFD chain: preview, thumbnail, a second preview, the raw image.
    let mut ifds = Vec::new();
    let mut off = t.first_ifd;
    while off != 0 && ifds.len() < 8 {
        ifds.push(t.ifd(off)?);
        off = t.next_ifd(off)?;
    }
    let Some(ifd0) = ifds.first() else {
        return bad("no image");
    };
    let Some(raw_ifd) = ifds
        .iter()
        .skip(1)
        .find(|i| T_CR2_RAW.iter().any(|&t| i.entry(t).is_some()))
    else {
        return Err(Error::Unsupported(
            "this Canon file has no raw image block".into(),
        ));
    };
    let strip = |ifd: &Ifd| -> Option<&[u8]> {
        let o = *ints(&t, ifd, T_STRIP_OFFSETS).first()? as usize;
        let n = *ints(&t, ifd, T_STRIP_BYTES).first()? as usize;
        bytes.get(o..o.checked_add(n)?.min(bytes.len()))
    };
    let Some(jpeg) = strip(raw_ifd) else {
        return bad("the raw data lies outside the file");
    };
    let (stream, (precision, _lines, width, comps)) =
        lossless_jpeg_frame(jpeg).map_err(|e| match e {
            // sRAW and mRAW: a lossless JPEG of subsampled components.
            Error::Unsupported(m) if m.contains("subsampled") => Error::NotYet(SRAW),
            e => e,
        })?;
    match comps {
        2 | 4 => {}
        3 => return Err(Error::NotYet(SRAW)),
        _ => {
            return Err(Error::Unsupported(format!(
                "a Canon raw image with {comps} components"
            )));
        }
    }
    // No table: one slice, as wide as the JPEG's frame.
    let sl = match ints(&t, raw_ifd, T_CR2_SLICE).as_slice() {
        [] => vec![0, (width * comps) as i64, (width * comps) as i64],
        v => v.to_vec(),
    };
    let slices: Vec<usize> = match sl.as_slice() {
        [n, a, b, ..] if *n >= 0 && *a > 0 && *b > 0 => {
            vec![*n as usize, *a as usize, *b as usize]
        }
        _ => return bad("the slice table"),
    };
    let w = slices[0]
        .checked_mul(slices[1])
        .and_then(|v| v.checked_add(slices[2]))
        .ok_or(())
        .or_else(|_| bad("the slice table"))?;
    if w == 0 || stream.len() % w != 0 {
        return bad("the slices do not fit the picture");
    }
    let h = stream.len() / w;
    if h == 0 || w.checked_mul(h).is_none_or(|n| n > MAX_PIXELS) {
        return bad("the picture size is not usable");
    }
    let mosaic = place_slices(&stream, &slices, w, h);

    // The maker note's sensor info: the active area's borders.
    let sensor = ifd0
        .entry(T_EXIF)
        .and_then(|e| t.ints(e).ok())
        .and_then(|v| v.first().copied())
        .and_then(|o| t.ifd(o as usize).ok())
        .and_then(|exif| exif.entry(T_MAKER_NOTE))
        .and_then(|e| t.ifd(e.at).ok())
        .map(|mk| ints(&t, &mk, N_SENSOR_INFO))
        .unwrap_or_default();
    let area = match sensor.as_slice() {
        [_, _, _, _, _, l, tp, r, b, ..]
            if (0..*r).contains(l)
                && (0..*b).contains(tp)
                && (*r as usize) < w
                && (*b as usize) < h =>
        {
            (*tp as usize, *l as usize, *b as usize + 1, *r as usize + 1)
        }
        _ => (0, 0, h, w),
    };
    let (y0, x0, _, _) = area;

    // Black: the masked border, by position in the 2 x 2 mosaic. The last
    // few rows and columns before the active area are lit guard pixels, so
    // the level is the mean of the samples near the median.
    let mut border: [Vec<u16>; 4] = Default::default();
    for y in 2..h.saturating_sub(2) {
        for x in 2..w.saturating_sub(2) {
            if y < y0 || x < x0 {
                border[(y & 1) * 2 + (x & 1)].push(mosaic[y * w + x]);
            }
        }
    }
    let level_of = |v: &mut Vec<u16>| -> Option<f64> {
        if v.len() < 64 {
            return None;
        }
        v.sort_unstable();
        let med = v[v.len() / 2] as f64;
        let near: Vec<f64> = v
            .iter()
            .map(|&s| s as f64)
            .filter(|s| (s - med).abs() <= 12.0)
            .collect();
        Some(near.iter().sum::<f64>() / near.len() as f64)
    };
    let levels: Vec<Option<f64>> = border.iter_mut().map(level_of).collect();
    let black: [f64; 4] = if levels.iter().all(Option::is_some) {
        [0, 1, 2, 3].map(|k| levels[k].unwrap_or(0.0))
    } else {
        // No masked border: the darkest tenth of a percent of the picture.
        let mut sample: Vec<u16> = mosaic.iter().step_by(97).copied().collect();
        sample.sort_unstable();
        [sample[sample.len() / 1000] as f64; 4]
    };

    // White: where the active area's samples pile up at the top, else the
    // format's top.
    let top = ((1u32 << precision) - 1) as f64;
    let white = white_level(&mosaic, w, area, top);

    // Canon's mosaic is red, green / green, blue from the sensor's own
    // corner (the active area can start on an odd row or column).
    let cfa = [0u8, 1, 1, 2];
    let orientation = ifd0
        .entry(T_ORIENTATION)
        .and_then(|e| t.ints(e).ok())
        .and_then(|v| v.first().copied())
        .filter(|o| (1..=8).contains(o))
        .unwrap_or(1) as u16;

    let plane = Plane {
        w,
        h,
        spp: 1,
        data: mosaic,
    };
    let mut raw = Raw {
        xtrans: None,
        plane,
        cfa,
        black,
        white,
        crop: area,
        to_srgb: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        clip: [1.0; 3],
        exposure: 0.0,
        orientation,
    };
    let preview = strip(ifd0)
        .and_then(|j| image::load_from_memory_with_format(j, image::ImageFormat::Jpeg).ok())
        .map(|i| i.to_rgb8());
    let (cfa, m) = fit_colors(&raw, preview.as_ref(), CANON_COLOR, None);
    raw.cfa = cfa;
    raw.to_srgb = m;
    raw.clip = clip_levels(m);
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::super::raw::apply;
    use super::super::raw::tests::encode_ljpeg;
    use super::*;

    fn le16(v: u16) -> [u8; 2] {
        v.to_le_bytes()
    }
    fn le32(v: u32) -> [u8; 4] {
        v.to_le_bytes()
    }

    /// One IFD at `at`: (tag, type, count, value or offset) entries.
    fn ifd(out: &mut Vec<u8>, at: usize, entries: &[(u16, u16, u32, u32)], next: u32) {
        assert_eq!(out.len(), at);
        out.extend(le16(entries.len() as u16));
        for &(tag, typ, count, v) in entries {
            out.extend(le16(tag));
            out.extend(le16(typ));
            out.extend(le32(count));
            // A SHORT value sits in the first two bytes of its field.
            out.extend(le32(v));
        }
        out.extend(le32(next));
    }

    /// A scene of smooth, independent color waves (so every color the camera
    /// can see is present), as linear 0..1 camera colors.
    fn scene(x: usize, y: usize, w: usize, h: usize) -> [f64; 3] {
        let (fx, fy) = (x as f64 / w as f64, y as f64 / h as f64);
        let wave = |a: f64| 0.08 + 0.6 * (0.5 + 0.5 * a.sin());
        [
            wave(7.0 * fx + 2.0 * fy),
            wave(5.0 * fy - 3.0 * fx + 1.3),
            wave(9.0 * fx * fy + 4.0 * fy - 0.7),
        ]
    }

    /// A synthetic CR2: `w` x `h` mosaic with a masked border (black 512),
    /// two slices, a JPEG preview the camera "rendered" from the same scene
    /// with the given linear-camera-to-linear-sRGB matrix `cam_to_srgb`.
    fn make_cr2(w: usize, h: usize, cam_to_srgb: M3, comps: usize) -> Vec<u8> {
        make_cr2_with(w, h, cam_to_srgb, comps, None, true, [0, 1, 1, 2], (16, 8))
    }

    /// `clip`: the level above which the sensor saturates (samples are cut
    /// there); `preview`: whether the file has its JPEG preview.
    #[allow(clippy::too_many_arguments)]
    fn make_cr2_with(
        w: usize,
        h: usize,
        cam_to_srgb: M3,
        comps: usize,
        clip: Option<f64>,
        preview: bool,
        pattern: [u8; 4],
        (left, top): (usize, usize),
    ) -> Vec<u8> {
        let (aw, ah) = (w - left, h - top);
        let (black, range) = (512.0, 4000.0);
        let mut mosaic = vec![0u16; w * h];
        for y in 0..h {
            for x in 0..w {
                let v = if x < left || y < top {
                    black
                } else {
                    let c = scene(x - left, y - top, aw, ah);
                    let color = pattern[(y & 1) * 2 + (x & 1)] as usize;
                    // A sensor is most sensitive to green.
                    let v = black + c[color] * range * [1.0, 1.8, 1.0][color];
                    clip.map_or(v, |c| v.min(c))
                };
                mosaic[y * w + x] = v.round() as u16;
            }
        }
        // Slices: the first (w / 2) wide, then the last.
        let sw = w / 2;
        let mut stream = Vec::new();
        for (x0, sl) in [(0, sw), (sw, w - sw)] {
            for y in 0..h {
                stream.extend_from_slice(&mosaic[y * w + x0..y * w + x0 + sl]);
            }
        }
        let jwidth = stream.len() / h / comps;
        let ljpeg = encode_ljpeg(&stream, jwidth, comps, 14, 1);
        // The preview: the scene through the matrix, sRGB-encoded, 8 bits.
        let (pw, ph) = (aw / 2, ah / 2);
        let mut prev = image::RgbImage::new(pw as u32, ph as u32);
        for y in 0..ph {
            for x in 0..pw {
                let cam = scene(x * 2 + 1, y * 2 + 1, aw, ah);
                let lin = apply(cam_to_srgb, cam);
                let enc = lin.map(|v| {
                    let v = v.clamp(0.0, 1.0);
                    let e = if v <= 0.0031308 {
                        12.92 * v
                    } else {
                        1.055 * v.powf(1.0 / 2.4) - 0.055
                    };
                    (e * 255.0).round() as u8
                });
                prev.put_pixel(x as u32, y as u32, image::Rgb(enc));
            }
        }
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 98)
            .encode_image(&prev)
            .unwrap();

        // Layout: header, IFD0, EXIF IFD, maker note IFD, sensor info,
        // IFD1 (a thumbnail slot, empty), IFD2, IFD3, then the blobs.
        let mut f = Vec::new();
        f.extend(b"II*\0");
        f.extend(le32(16));
        f.extend(b"CR\x02\x00");
        f.extend(le32(0));
        let ifd0_at = 16;
        let ifd0_len = 2 + 5 * 12 + 4;
        let exif_at = ifd0_at + ifd0_len;
        let exif_len = 2 + 12 + 4;
        let mk_at = exif_at + exif_len;
        let mk_len = 2 + 12 + 4;
        let si_at = mk_at + mk_len;
        let si: Vec<u16> = vec![
            34,
            w as u16,
            h as u16,
            1,
            1,
            left as u16,
            top as u16,
            (w - 1) as u16,
            (h - 1) as u16,
        ];
        let ifd3_at = si_at + si.len() * 2;
        let ifd3_len = 2 + 3 * 12 + 4;
        let slice_at = ifd3_at + ifd3_len;
        let jpg_at = slice_at + 6;
        let raw_at = jpg_at + jpg.len();
        ifd(
            &mut f,
            ifd0_at,
            &[
                // No preview: the strip lies outside the file.
                (
                    T_STRIP_OFFSETS,
                    4,
                    1,
                    if preview { jpg_at as u32 } else { u32::MAX - 8 },
                ),
                (T_ORIENTATION, 3, 1, 1),
                (T_STRIP_BYTES, 4, 1, jpg.len() as u32),
                (0x0103, 3, 1, 6),
                (T_EXIF, 4, 1, exif_at as u32),
            ],
            ifd3_at as u32,
        );
        ifd(&mut f, exif_at, &[(T_MAKER_NOTE, 7, 8, mk_at as u32)], 0);
        // Canon's maker note: its IFD starts where the tag points.
        ifd(
            &mut f,
            mk_at,
            &[(N_SENSOR_INFO, 3, si.len() as u32, si_at as u32)],
            0,
        );
        for v in &si {
            f.extend(le16(*v));
        }
        ifd(
            &mut f,
            ifd3_at,
            &[
                (T_STRIP_OFFSETS, 4, 1, raw_at as u32),
                (T_STRIP_BYTES, 4, 1, ljpeg.len() as u32),
                (T_CR2_SLICE, 3, 3, slice_at as u32),
            ],
            0,
        );
        f.extend(le16(1));
        f.extend(le16(sw as u16));
        f.extend(le16((w - sw) as u16));
        f.extend(&jpg);
        f.extend(&ljpeg);
        f
    }

    #[test]
    fn a_cr2_is_recognized_by_its_header_alone() {
        let f = make_cr2(
            64,
            48,
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            2,
        );
        assert!(is_cr2(&f));
        let mut other = f.clone();
        other[8] = b'X';
        assert!(!is_cr2(&other));
        assert!(!is_cr2(b"II*\0\x10\0\0\0CR\x01\0"));
    }

    /// The slices go back where they were (the mosaic is the scene).
    #[test]
    fn slices_are_put_back_and_the_black_level_comes_from_the_masked_border() {
        let f = make_cr2(
            64,
            48,
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            2,
        );
        let raw = read_cr2(&f).unwrap();
        assert_eq!((raw.plane.w, raw.plane.h), (64, 48));
        assert_eq!(
            raw.crop,
            (8, 16, 48, 64),
            "the active area from the maker note"
        );
        // A masked sample is the black level; an active one is not.
        assert_eq!(raw.plane.data[2 * 64 + 3], 512);
        for b in raw.black {
            assert!((b - 512.0).abs() < 0.5, "black {b}");
        }
        // The first and last columns of the active area carry the scene.
        let want = scene(0, 0, 48, 40)[0] * 4000.0 + 512.0;
        assert!((raw.plane.data[8 * 64 + 16] as f64 - want).abs() <= 1.0);
        let want = scene(47, 1, 48, 40)[2] * 4000.0 + 512.0;
        assert!((raw.plane.data[(8 + 1) * 64 + 16 + 47] as f64 - want).abs() <= 1.0);
        assert_eq!(
            raw.cfa,
            [0, 1, 1, 2],
            "red green / green blue from an even corner"
        );
    }

    /// The colors follow the preview: a camera that sees red as orange-ish
    /// comes out as the preview shows it.
    #[test]
    fn the_colors_are_fitted_to_the_preview() {
        let m: M3 = [[1.6, -0.4, -0.2], [-0.3, 1.5, -0.2], [0.0, -0.5, 1.5]];
        let f = make_cr2(400, 300, m, 2);
        let raw = read_cr2(&f).unwrap();
        eprintln!(
            "M {:?} white {} clip {:?}",
            raw.to_srgb, raw.white, raw.clip
        );
        let img = decode_cr2(&f).unwrap();
        assert_eq!((img.w, img.h), (384, 292));
        // Compare with the preview scene at a few places.
        let mut worst = 0f64;
        for (x, y) in [(40, 40), (200, 150), (340, 250), (100, 250), (300, 40)] {
            let want = apply(m, scene(x, y, 384, 292)).map(|v| {
                let v = v.clamp(0.0, 1.0);
                (if v <= 0.0031308 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                }) * 255.0
            });
            let got = img.get(x, y);
            for c in 0..3 {
                worst = worst.max((got[c] as f64 - want[c]).abs());
            }
        }
        assert!(
            worst < 10.0,
            "within 10 levels of the preview's rendering: {worst}"
        );
    }

    #[test]
    fn a_three_component_raw_says_sraw() {
        let f = make_cr2(
            64,
            48,
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            3,
        );
        // 64 x 48 samples are not a multiple of three components per row.
        let e = decode_cr2(&f).unwrap_err().to_string();
        assert!(e.contains("sRAW") || e.contains("slice"), "{e}");
    }

    /// Where red, green and blue sit in the mosaic is read from the picture:
    /// every arrangement, and an active area that starts on an odd row or
    /// column, gives the right colors.
    #[test]
    fn the_pattern_is_found_from_the_picture() {
        let m: M3 = [[1.6, -0.4, -0.2], [-0.3, 1.5, -0.2], [0.0, -0.5, 1.5]];
        for (pattern, origin) in [
            ([0, 1, 1, 2], (16, 8)),
            ([1, 0, 2, 1], (16, 8)),
            ([1, 2, 0, 1], (16, 8)),
            ([2, 1, 1, 0], (16, 8)),
            ([1, 2, 0, 1], (17, 9)),
        ] {
            let f = make_cr2_with(400, 300, m, 2, None, true, pattern, origin);
            let raw = read_cr2(&f).unwrap();
            assert_eq!(raw.cfa, pattern, "{origin:?}");
            let img = decode_cr2(&f).unwrap();
            let (aw, ah) = (img.w, img.h);
            let want = apply(m, scene(aw / 2, ah / 2, aw, ah)).map(|v| {
                let v = v.clamp(0.0, 1.0);
                (if v <= 0.0031308 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                }) * 255.0
            });
            let got = img.get(aw / 2, ah / 2);
            for c in 0..3 {
                assert!(
                    (got[c] as f64 - want[c]).abs() < 14.0,
                    "{pattern:?} {got:?} {want:?}"
                );
            }
        }
    }

    /// The format layer opens a CR2 by its content, with or without alpha.
    #[test]
    fn the_open_path_reads_a_cr2() {
        let m: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let f = make_cr2(400, 300, m, 2);
        let a = super::super::load_bytes(&f, None).unwrap();
        assert_eq!((a.w, a.h), (384, 292));
        let (b, alpha) = super::super::load_bytes_rgba(&f, None).unwrap();
        assert_eq!((b.w, b.h), (384, 292));
        assert!(alpha.is_none());
    }

    /// Samples cut at the sensor's saturation pile up there: that level is the
    /// white; a picture that never clips has the format's top.
    #[test]
    fn the_white_is_where_the_samples_pile_up() {
        let m: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let clipped = read_cr2(&make_cr2_with(
            400,
            300,
            m,
            2,
            Some(2600.0),
            true,
            [0, 1, 1, 2],
            (16, 8),
        ))
        .unwrap();
        assert_eq!(clipped.white, 2600.0);
        let plain = read_cr2(&make_cr2(400, 300, m, 2)).unwrap();
        assert_eq!(plain.white, 16383.0, "nothing clipped: the format's top");
    }

    /// Without a preview to learn from the picture still opens, at a sane
    /// brightness, with the typical Canon colors.
    #[test]
    fn a_file_without_a_preview_still_opens() {
        let m: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let f = make_cr2_with(400, 300, m, 2, None, false, [0, 1, 1, 2], (16, 8));
        let img = decode_cr2(&f).unwrap();
        assert_eq!((img.w, img.h), (384, 292));
        let mean = img.px.iter().map(|p| p[1] as f64).sum::<f64>() / img.px.len() as f64;
        assert!((60.0..200.0).contains(&mean), "mean green {mean}");
    }

    /// A damaged file is an error, never a panic.
    #[test]
    fn a_damaged_file_never_panics() {
        let f = make_cr2(
            64,
            48,
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            2,
        );
        for cut in [0, 5, 16, 40, 120, 300, f.len() / 2, f.len() - 3] {
            let _ = decode_cr2(&f[..cut.min(f.len())]);
        }
        let mut seed = 99u32;
        for _ in 0..300 {
            let mut g = f.clone();
            for _ in 0..6 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let i = (seed as usize >> 4) % g.len();
                g[i] = (seed >> 24) as u8;
            }
            let _ = decode_cr2(&g);
        }
    }

    /// Real files (public-domain samples from raw.pixls.us): with
    /// PIXTORIUM_RAW_SAMPLES set to a folder of .cr2 files and
    /// PIXTORIUM_RAW_OUT to an empty one, writes what was read (the mosaic,
    /// the numbers, the picture) for a comparison with a reference decoder.
    #[test]
    #[ignore]
    fn real_files_are_dumped_for_comparison() {
        let (Some(dir), Some(out)) = (
            std::env::var_os("PIXTORIUM_RAW_SAMPLES"),
            std::env::var_os("PIXTORIUM_RAW_OUT"),
        ) else {
            return;
        };
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_none_or(|x| !x.eq_ignore_ascii_case("cr2")) {
                continue;
            }
            let stem = p.file_stem().unwrap().to_string_lossy().to_string();
            let bytes = std::fs::read(&p).unwrap();
            assert!(is_cr2(&bytes), "{stem}");
            let raw = match read_cr2(&bytes) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("{stem}: ERROR {e}");
                    continue;
                }
            };
            let mosaic: Vec<u8> = raw
                .plane
                .data
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            let out = std::path::Path::new(&out);
            std::fs::write(out.join(format!("{stem}.mosaic")), mosaic).unwrap();
            let info = format!(
                "{{\"w\": {}, \"h\": {}, \"crop\": {:?}, \"black\": {:?}, \"white\": {}, \"cfa\": {:?}, \"m\": {:?}, \"clip\": {:?}, \"orientation\": {}}}",
                raw.plane.w,
                raw.plane.h,
                raw.crop,
                raw.black,
                raw.white,
                raw.cfa,
                raw.to_srgb,
                raw.clip,
                raw.orientation
            );
            std::fs::write(out.join(format!("{stem}.json")), info).unwrap();
            let t = std::time::Instant::now();
            let img = decode_cr2(&bytes).unwrap();
            eprintln!("{stem}: {} x {} in {:?}", img.w, img.h, t.elapsed());
            std::fs::write(
                out.join(format!("{stem}.png")),
                super::super::encode(&img, super::super::Format::Png).unwrap(),
            )
            .unwrap();
        }
    }
}
