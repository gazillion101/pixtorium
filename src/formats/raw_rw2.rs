//! Panasonic RW2 (F-6d): a TIFF-like file (the magic is "IIU") whose first
//! IFD holds the sensor's size and borders, the pattern, the black levels
//! and the mosaic's version, and whose mosaic is stored in blocks of 16
//! bytes. The pattern is in the file; the colors are fitted to the file's own
//! JPEG preview. The steps after the mosaic is unpacked are those of a DNG.

use super::raw::{M3, Plane, Raw, Tiff, bad, develop};
use super::raw_fit::{clip_levels, fit_colors, white_level};
use super::{Error, Result};
use crate::core::Image;

const T_WIDTH: u16 = 0x02;
const T_HEIGHT: u16 = 0x03;
const T_TOP: u16 = 0x04;
const T_LEFT: u16 = 0x05;
const T_BOTTOM: u16 = 0x06;
const T_RIGHT: u16 = 0x07;
const T_CFA: u16 = 0x09;
const T_BITS: u16 = 0x0A;
const T_WHITE: u16 = 0x0E;
const T_BLACK_RED: u16 = 0x1C;
const T_VERSION: u16 = 0x2D;
const T_PREVIEW: u16 = 0x2E;
const T_STRIP_OFFSETS: u16 = 0x111;
const T_ORIENTATION: u16 = 0x112;
const T_DATA: u16 = 0x118;

const MAX_PIXELS: usize = 600_000_000;
const PAGE: usize = 0x4000;

/// A typical Panasonic camera's colors, white balanced, to linear sRGB (every
/// row sums to 1): the fit starts from it.
const PANASONIC_COLOR: M3 = [[1.6, -0.45, -0.15], [-0.2, 1.45, -0.25], [0.02, -0.4, 1.38]];

const NOT_YET: &str = crate::i18n::n_(
    "This kind of Panasonic RW2 file (from a newer camera) can't be opened yet. Export a JPEG or TIFF from Panasonic's software, or shoot JPEG too, then open that.",
);

/// Is this a Panasonic RW2 (a file that starts with "IIU")?
pub fn is_rw2(b: &[u8]) -> bool {
    b.len() > 64 && b.starts_with(b"IIU\0")
}

/// Opens an RW2 as an sRGB picture.
pub fn decode_rw2(bytes: &[u8]) -> Result<Image> {
    Ok(develop(&read_rw2(bytes)?))
}

/// The bits of a 16-byte block, from the most significant of the block taken
/// as one little-endian number downward.
struct Block {
    v: u128,
    pos: u32,
}

impl Block {
    fn new(b: &[u8]) -> Block {
        let mut a = [0u8; 16];
        a.copy_from_slice(&b[..16]);
        Block {
            v: u128::from_le_bytes(a),
            pos: 0,
        }
    }

    fn take(&mut self, n: u32) -> u32 {
        if self.pos + n > 128 {
            self.pos = 128;
            return 0;
        }
        let r = (self.v >> (128 - self.pos - n)) & ((1u128 << n) - 1);
        self.pos += n;
        r as u32
    }
}

/// Version 4: 14 samples to a block, each the previous of its color plus a
/// delta of 8 bits scaled by a shift read every third sample; the first of
/// each color in a block is given whole.
fn block_v4(b: &[u8], out: &mut Vec<u16>) {
    let mut bits = Block::new(b);
    let (mut pred, mut nonz) = ([0i32; 2], [0u32; 2]);
    let mut sh = 0;
    for i in 0..14usize {
        if i % 3 == 2 {
            sh = 4 >> (3 - bits.take(2));
        }
        let c = i & 1;
        if nonz[c] != 0 {
            let j = bits.take(8) as i32;
            if j != 0 {
                pred[c] -= 0x80 << sh;
                if pred[c] < 0 || sh == 4 {
                    pred[c] &= (1 << sh) - 1;
                }
                pred[c] += j << sh;
            }
        } else {
            nonz[c] = bits.take(8);
            if nonz[c] != 0 || i > 11 {
                pred[c] = (nonz[c] << 4 | bits.take(4)) as i32;
            }
        }
        out.push(pred[c] as u16);
    }
}

/// Version 5: ten 12-bit samples to a block, as they are, the first in the
/// lowest bits.
fn block_v5(b: &[u8], out: &mut Vec<u16>) {
    let blk = Block::new(b);
    for i in 0..10 {
        out.push(((blk.v >> (12 * i)) & 0xfff) as u16);
    }
}

/// Version 6, 14 bits: 11 samples to a block, coded as 14 fields of 14, 14,
/// 2, 10, ... bits (a sample is a field; every third one is a scale for the
/// next samples instead): a sample is the previous of its color scaled up
/// and added to what it adds to; the sensor's offset of 15 is taken off.
fn block_v6(d: &[u8], out: &mut Vec<u16>) {
    let g = |i: usize| d[i] as u32;
    let f = [
        (g(15) << 6 | g(14) >> 2) & 0x3fff,
        ((g(14) & 3) << 12 | g(13) << 4 | g(12) >> 4) & 0x3fff,
        (g(12) >> 2) & 3,
        (g(12) & 3) << 8 | g(11),
        g(10) << 2 | g(9) >> 6,
        (g(9) & 0x3f) << 4 | g(8) >> 4,
        (g(8) >> 2) & 3,
        (g(8) & 3) << 8 | g(7),
        ((g(6) << 2) & 0x3fc) | g(5) >> 6,
        (g(5) << 4 | g(4) >> 4) & 0x3ff,
        (g(4) >> 2) & 3,
        (g(4) & 3) << 8 | g(3),
        (((g(2) << 2) & 0x3fc) | g(1) >> 6) & 0x3ff,
        (g(1) << 4 | g(0) >> 4) & 0x3ff,
    ];
    let mut next = 0;
    let (mut first, mut last) = ([0u32; 2], [0u32; 2]);
    let (mut base_at, mut mul) = (0u32, 0u32);
    for pix in 0..11usize {
        if pix % 3 == 2 {
            let mut base = f[next];
            next += 1;
            if base == 3 {
                base = 4;
            }
            base_at = 0x200 << base;
            mul = 1 << base;
        }
        let mut e = f[next];
        next += 1;
        let c = pix & 1;
        if first[c] != 0 {
            e *= mul;
            if base_at < 0x2000 && last[c] > base_at {
                e += last[c] - base_at;
            }
            last[c] = e;
        } else {
            first[c] = e;
            if e != 0 {
                last[c] = e;
            } else {
                e = last[c];
            }
        }
        let s = e as i64 - 15;
        out.push(if s >= 0 { s as u16 } else { 0 });
    }
}

/// Decodes `n` samples from the data: blocks of 16 bytes, in pages of 16 KB;
/// some versions store each page's last part first (`rotate` bytes of it).
fn samples(
    data: &[u8],
    n: usize,
    rotate: usize,
    per_block: usize,
    block: fn(&[u8], &mut Vec<u16>),
) -> Result<Vec<u16>> {
    if data.len() < n.div_ceil(per_block) * 16 {
        return bad("the mosaic is short");
    }
    let mut out = Vec::with_capacity(n + per_block);
    let mut page = [0u8; PAGE];
    let mut buf = [0u8; PAGE];
    for chunk in data.chunks(PAGE) {
        page.fill(0);
        page[..chunk.len()].copy_from_slice(chunk);
        buf[rotate..].copy_from_slice(&page[..PAGE - rotate]);
        buf[..rotate].copy_from_slice(&page[PAGE - rotate..]);
        for b in buf.as_chunks::<16>().0 {
            block(b, &mut out);
            if out.len() >= n {
                break;
            }
        }
        if out.len() >= n {
            break;
        }
    }
    out.truncate(n);
    Ok(out)
}

pub(super) fn read_rw2(bytes: &[u8]) -> Result<Raw> {
    let t = Tiff {
        b: bytes,
        le: true,
        first_ifd: 0,
    };
    let first = t.u32(4)? as usize;
    let t = Tiff {
        first_ifd: first,
        ..t
    };
    let ifd = t.ifd(first)?;
    let int = |tag: u16| -> Option<i64> {
        ifd.entry(tag)
            .and_then(|e| t.ints(e).ok())
            .and_then(|v| v.first().copied())
    };
    let dim = |tag| {
        int(tag)
            .filter(|&v| v > 0)
            .map(|v| v as usize)
            .ok_or(())
            .or_else(|_| bad("the sensor's size"))
    };
    let (w, h) = (dim(T_WIDTH)?, dim(T_HEIGHT)?);
    if w.checked_mul(h).is_none_or(|n| n > MAX_PIXELS) || w < 16 || h < 8 {
        return bad("the picture size is not usable");
    }
    let bits = int(T_BITS).unwrap_or(12);
    let version = int(T_VERSION).unwrap_or(4);
    // The mosaic runs from the data tag's offset (or the strip's) to the end.
    let off = [T_DATA, T_STRIP_OFFSETS]
        .iter()
        .filter_map(|&k| int(k))
        .find(|&o| o > 0 && (o as usize) < bytes.len())
        .ok_or(())
        .or_else(|_| bad("the mosaic's offset"))? as usize;
    let data = &bytes[off..];
    let n = w * h;
    let mosaic = match (version, bits) {
        (4, 12) => samples(data, n, 0x2008, 14, block_v4)?,
        (5, 12) => samples(data, n, 0x2008, 10, block_v5)?,
        (6, 14) => samples(data, n, 0, 11, block_v6)?,
        _ => return Err(Error::NotYet(NOT_YET)),
    };

    let cfa: [u8; 4] = match int(T_CFA) {
        Some(1) => [0, 1, 1, 2],
        Some(2) => [1, 0, 2, 1],
        Some(3) => [1, 2, 0, 1],
        Some(4) => [2, 1, 1, 0],
        _ => return bad("the color pattern"),
    };
    // The black level per color; the early versions' tags are 15 short.
    let extra = if version == 4 { 15.0 } else { 0.0 };
    let level = |k: u16| int(T_BLACK_RED + k).unwrap_or(0) as f64 + extra;
    let black = [0, 1, 2, 3].map(|i| level(cfa[i] as u16));
    let area = match (int(T_TOP), int(T_LEFT), int(T_BOTTOM), int(T_RIGHT)) {
        (Some(a), Some(l), Some(b), Some(r))
            if a >= 0
                && l >= 0
                && (a as usize) + 8 < b as usize
                && (l as usize) + 8 < r as usize
                && (b as usize) <= h
                && (r as usize) <= w =>
        {
            (a as usize, l as usize, b as usize, r as usize)
        }
        _ => (0, 0, h, w),
    };
    let top = int(T_WHITE)
        .filter(|&v| v > 255 && v < 65536)
        .unwrap_or((1 << bits) - 1) as f64;
    let white = white_level(&mosaic, w, area, top);
    let orientation = int(T_ORIENTATION)
        .filter(|o| (1..=8).contains(o))
        .unwrap_or(1) as u16;
    let mut raw = Raw {
        xtrans: None,
        plane: Plane {
            w,
            h,
            spp: 1,
            data: mosaic,
        },
        cfa,
        black,
        white,
        crop: area,
        to_srgb: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        clip: [1.0; 3],
        exposure: 0.0,
        orientation,
    };
    let preview = ifd
        .entry(T_PREVIEW)
        .and_then(|e| bytes.get(e.at..e.at.checked_add(e.count)?.min(bytes.len())))
        .and_then(|j| image::load_from_memory_with_format(j, image::ImageFormat::Jpeg).ok())
        .map(|i| i.to_rgb8());
    let (cfa, m) = fit_colors(&raw, preview.as_ref(), PANASONIC_COLOR, Some(cfa));
    raw.cfa = cfa;
    raw.to_srgb = m;
    raw.clip = clip_levels(m);
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::super::raw::apply;
    use super::super::raw_fit::testing::{Bw, encode_srgb, ifd, le16, le32, scene};
    use super::*;

    const M: M3 = [[1.6, -0.4, -0.2], [-0.3, 1.5, -0.2], [0.0, -0.5, 1.5]];

    /// Fields of a block, written from the most significant bit of the
    /// block taken as one little-endian number.
    fn put_msb(fields: &[(u32, u32)]) -> [u8; 16] {
        let mut bw = Bw::new();
        for &(v, n) in fields {
            bw.put(v, n);
        }
        let mut bits = bw.finish();
        bits.resize(16, 0);
        let mut b = [0u8; 16];
        b.copy_from_slice(&bits);
        // The first field is the block's top, which is its last byte.
        b.reverse();
        b
    }

    /// Version 4: the first sample of each color whole, the others as small
    /// deltas (every pixel at least 200, deltas under 127).
    fn encode_v4(px: &[u16]) -> [u8; 16] {
        let mut f: Vec<(u32, u32)> = Vec::new();
        let (mut pred, mut nonz) = ([0i32; 2], [0u32; 2]);
        for (i, &v) in px.iter().enumerate() {
            if i % 3 == 2 {
                f.push((0, 2)); // no shift
            }
            let c = i & 1;
            if nonz[c] != 0 {
                let d = v as i32 - pred[c];
                assert!(d.abs() < 127 && pred[c] >= 128);
                f.push(((d + 0x80) as u32, 8));
            } else {
                nonz[c] = (v >> 4) as u32;
                f.push((nonz[c], 8));
                f.push(((v & 15) as u32, 4));
            }
            pred[c] = v as i32;
        }
        put_msb(&f)
    }

    /// Version 6: 11 samples of 1 to 497 as fields (the value and the
    /// sensor's offset of 15), with a scale field of 0 before every third.
    fn encode_v6(px: &[u16]) -> [u8; 16] {
        let mut fields = Vec::new();
        for (i, &v) in px.iter().enumerate() {
            if i % 3 == 2 {
                fields.push(0u128);
            }
            fields.push(v as u128 + 15);
        }
        // The fields' places, least significant bit first.
        let at = [114, 100, 98, 88, 78, 68, 66, 56, 46, 36, 34, 24, 14, 4];
        let mut v = 0u128;
        for (f, a) in fields.iter().zip(at) {
            v |= f << a;
        }
        v.to_le_bytes()
    }

    fn mosaic_of(w: usize, h: usize, version: u32, pattern: [u8; 4]) -> Vec<u16> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let c = scene(x, y, w, h);
                let k = pattern[(y & 1) * 2 + (x & 1)] as usize;
                match version {
                    4 => (300.0 + 100.0 * c[k]) as u16,
                    5 => (100.0 + 3000.0 * c[k]) as u16,
                    _ => (20.0 + 400.0 * c[k] / 0.68) as u16,
                }
            })
            .collect()
    }

    /// A synthetic RW2 of `w` x `h` (a multiple of 14, 10 and 11 as the
    /// version needs) with a border of 8, black levels, and a JPEG preview
    /// of the same scene through `M`.
    fn make_rw2(w: usize, h: usize, version: u32, pattern: [u8; 4]) -> Vec<u8> {
        let mosaic = mosaic_of(w, h, version, pattern);
        let (per, rotate) = match version {
            4 => (14, 0x2008),
            5 => (10, 0x2008),
            _ => (11, 0),
        };
        let mut stream = Vec::new();
        for blk in mosaic.chunks(per) {
            match version {
                4 => stream.extend(encode_v4(blk)),
                5 => {
                    let mut v = 0u128;
                    for (i, &s) in blk.iter().enumerate() {
                        v |= (s as u128) << (12 * i);
                    }
                    stream.extend(v.to_le_bytes());
                }
                6 => stream.extend(encode_v6(blk)),
                _ => stream.extend([0u8; 16]),
            }
        }
        // Pages of 16 KB, each stored with its last `rotate` bytes first.
        let mut data = Vec::new();
        for page in stream.chunks(PAGE) {
            let mut p = page.to_vec();
            p.resize(PAGE, 0);
            data.extend(&p[rotate..]);
            data.extend(&p[..rotate]);
        }
        // `samples` wants the head of each page in front of the tail:
        // (the file holds buf[lf..] then buf[..lf]).
        // The preview shows the active area (8 in from the top and left, 4
        // from the bottom and right).
        let (pw, ph) = ((w - 12) / 2, (h - 12) / 2);
        let mut prev = image::RgbImage::new(pw as u32, ph as u32);
        for y in 0..ph {
            for x in 0..pw {
                let lin = apply(M, scene(8 + x * 2 + 1, 8 + y * 2 + 1, w, h));
                prev.put_pixel(x as u32, y as u32, image::Rgb(lin.map(encode_srgb)));
            }
        }
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 98)
            .encode_image(&prev)
            .unwrap();
        let cfa = match pattern {
            [0, 1, 1, 2] => 1,
            [1, 0, 2, 1] => 2,
            [1, 2, 0, 1] => 3,
            _ => 4,
        };
        let bits = if version == 6 { 14 } else { 12 };
        let n_entries = 17usize;
        let ifd_at = 24usize;
        let jpg_at = ifd_at + 2 + 12 * n_entries + 4;
        let data_at = jpg_at + jpg.len() + jpg.len() % 2;
        let mut f = vec![b'I', b'I', b'U', 0];
        f.extend(le32(ifd_at as u32));
        f.resize(ifd_at, 0);
        let entries: Vec<(u16, u16, u32, u32)> = vec![
            (0x02, 3, 1, w as u32),
            (0x03, 3, 1, h as u32),
            (0x04, 3, 1, 8),
            (0x05, 3, 1, 8),
            (0x06, 3, 1, h as u32 - 4),
            (0x07, 3, 1, w as u32 - 4),
            (0x09, 3, 1, cfa),
            (0x0A, 3, 1, bits),
            (0x0E, 3, 1, (1 << bits) - 1),
            (0x1C, 3, 1, 100),
            (0x1D, 3, 1, 100),
            (0x1E, 3, 1, 100),
            (0x2D, 3, 1, version),
            (0x2E, 7, jpg.len() as u32, jpg_at as u32),
            (0x112, 3, 1, 1),
            (0x118, 4, 1, data_at as u32),
            (0x111, 4, 1, 0xFFFF_FFFF),
        ];
        let mut sorted = entries;
        sorted.sort();
        ifd(&mut f, &sorted);
        f.extend(&jpg);
        if jpg.len() % 2 == 1 {
            f.push(0);
        }
        f.extend(&data);
        let _ = le16(0);
        f
    }

    #[test]
    fn every_version_is_read_back_exactly() {
        for (version, w, h) in [(4u32, 56usize, 32usize), (5, 60, 32), (6, 66, 32)] {
            let f = make_rw2(w, h, version, [2, 1, 1, 0]);
            assert!(is_rw2(&f));
            let raw = read_rw2(&f).unwrap_or_else(|e| panic!("version {version}: {e}"));
            assert_eq!(
                raw.plane.data,
                mosaic_of(w, h, version, [2, 1, 1, 0]),
                "version {version}"
            );
            assert_eq!(raw.cfa, [2, 1, 1, 0]);
            // The black level, 15 over the tag's in the first version.
            let want = if version == 4 { 115.0 } else { 100.0 };
            assert_eq!(raw.black, [want; 4], "version {version}");
            // The active area is inside the borders.
            assert_eq!(raw.crop, (8, 8, h - 4, w - 4));
        }
    }

    #[test]
    fn the_pattern_comes_from_the_file() {
        for pattern in [[0, 1, 1, 2], [1, 0, 2, 1], [1, 2, 0, 1], [2, 1, 1, 0]] {
            let f = make_rw2(60, 32, 5, pattern);
            assert_eq!(read_rw2(&f).unwrap().cfa, pattern);
        }
    }

    #[test]
    fn a_newer_version_says_so() {
        let mut f = make_rw2(60, 32, 5, [0, 1, 1, 2]);
        // The version tag's value: 5 becomes 8.
        let pos = f.windows(4).position(|p| p == [0x2D, 0, 3, 0]).unwrap();
        f[pos + 8] = 8;
        let e = decode_rw2(&f).unwrap_err().to_string();
        assert!(e.contains("can't be opened yet"), "{e}");
    }

    #[test]
    fn the_colors_are_fitted_to_the_preview() {
        let f = make_rw2(400, 300, 5, [0, 1, 1, 2]);
        let img = decode_rw2(&f).unwrap();
        // The active area: 8 from the top and left, 4 from the bottom and right.
        assert_eq!((img.w, img.h), (388, 288));
        let mut worst = 0f64;
        for (x, y) in [(40, 40), (190, 140), (340, 240), (100, 240), (300, 40)] {
            let want = apply(M, scene(x + 8, y + 8, 400, 300)).map(|v| encode_srgb(v) as f64);
            let got = img.get(x, y);
            for c in 0..3 {
                worst = worst.max((got[c] as f64 - want[c]).abs());
            }
        }
        assert!(worst < 14.0, "within 14 levels of the preview: {worst}");
    }

    #[test]
    fn the_open_path_reads_an_rw2() {
        let f = make_rw2(60, 32, 4, [0, 1, 1, 2]);
        let img = super::super::load_bytes(&f, None).unwrap();
        assert_eq!((img.w, img.h), (48, 20));
    }

    #[test]
    fn a_damaged_file_never_panics() {
        for version in [4, 5, 6] {
            let f = make_rw2(66, 32, version, [0, 1, 1, 2]);
            for cut in (0..f.len()).step_by(53) {
                let _ = decode_rw2(&f[..cut]);
            }
            let mut seed = 5u32;
            for _ in 0..300 {
                let mut g = f.clone();
                for _ in 0..6 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let i = (seed as usize >> 4) % g.len();
                    g[i] = (seed >> 24) as u8;
                }
                let _ = decode_rw2(&g);
            }
        }
    }

    #[test]
    #[ignore]
    fn real_files_are_dumped_for_comparison() {
        super::super::raw::tests::dump_real_files(&["rw2"], super::read_rw2);
    }
}
