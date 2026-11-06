//! Sony ARW (F-6c): a TIFF whose raw SubIFD holds the mosaic uncompressed (two
//! bytes a sample) or in Sony's compressed form (one byte a sample: blocks of
//! 16 samples, 11 bits through a tone curve). The black level and the curve
//! are in the file's SR2 block, which is scrambled with a key stored next to
//! it. The pattern is in the file; the colors are fitted to the file's own
//! JPEG preview. The steps after the mosaic is unpacked are those of a DNG.

use super::raw::{Ifd, M3, Plane, Raw, Tiff, bad, develop, unpack};
use super::raw_fit::{clip_levels, fit_colors, masked_margins, white_level};
use super::{Error, Result};
use crate::core::Image;

const T_WIDTH: u16 = 0x100;
const T_HEIGHT: u16 = 0x101;
const T_COMPRESSION: u16 = 0x103;
const T_MAKE: u16 = 0x10F;
const T_STRIP_OFFSETS: u16 = 0x111;
const T_ORIENTATION: u16 = 0x112;
const T_STRIP_BYTES: u16 = 0x117;
const T_SUB_IFDS: u16 = 0x14A;
const T_JPEG_OFFSET: u16 = 0x201;
const T_JPEG_BYTES: u16 = 0x202;
const T_CFA: u16 = 0x828E;
const T_SR2_PRIVATE: u16 = 0xC634;

/// The SR2 block: where it is, how long, and the key it is scrambled with.
const S_OFFSET: u16 = 0x7200;
const S_LENGTH: u16 = 0x7201;
const S_KEY: u16 = 0x7221;
/// Inside the block: the tone curve's corners and the black level.
const S_CURVE: u16 = 0x7010;
const S_BLACK: u16 = 0x7310;

const COMP_NONE: i64 = 1;
const COMP_SONY: i64 = 32767;

const MAX_PIXELS: usize = 600_000_000;

/// The corners of the tone curve of the compressed samples, in the curve's
/// own steps, when the file does not give them.
const CURVE_CORNERS: [usize; 4] = [2000, 2600, 3225, 3525];

/// A typical Sony camera's colors, white balanced, to linear sRGB (every row
/// sums to 1): the mean over six files of five cameras of the matrix each was
/// fitted to. The fit starts from it.
const SONY_COLOR: M3 = [
    [1.558, -0.557, -0.001],
    [-0.137, 1.376, -0.239],
    [0.096, -0.393, 1.297],
];

const NOT_YET: &str = crate::i18n::n_(
    "This kind of Sony RAW file (lossless compressed, or from an older camera) can't be opened yet. Shoot Compressed or Uncompressed RAW, or export a JPEG or TIFF from Sony's software, then open that.",
);

fn ints(t: &Tiff, ifd: &Ifd, tag: u16) -> Vec<i64> {
    ifd.entry(tag)
        .and_then(|e| t.ints(e).ok())
        .unwrap_or_default()
}

/// The first four bytes of a tag's value as one number.
fn word(t: &Tiff, ifd: &Ifd, tag: u16) -> Option<u32> {
    ifd.entry(tag).and_then(|e| t.u32(e.at).ok())
}

fn first(t: &Tiff, ifd: &Ifd, tag: u16) -> Option<i64> {
    ints(t, ifd, tag).first().copied()
}

/// IFD0, its SubIFDs, and the IFDs that follow IFD0.
fn all_ifds(t: &Tiff) -> Vec<Ifd> {
    let mut out = Vec::new();
    let mut off = t.first_ifd;
    while off != 0 && out.len() < 8 {
        let Ok(ifd) = t.ifd(off) else { break };
        let subs = ints(t, &ifd, T_SUB_IFDS);
        out.push(ifd);
        for s in subs.into_iter().take(8) {
            if let Ok(sub) = t.ifd(s as usize) {
                out.push(sub);
            }
        }
        match t.next_ifd(off) {
            Ok(n) => off = n,
            Err(_) => break,
        }
    }
    out
}

fn raw_ifd<'a>(t: &Tiff, ifds: &'a [Ifd]) -> Option<&'a Ifd> {
    ifds.iter()
        .filter(|i| i.entry(T_CFA).is_some() && i.entry(T_STRIP_OFFSETS).is_some())
        .max_by_key(|i| first(t, i, T_WIDTH).unwrap_or(0) * first(t, i, T_HEIGHT).unwrap_or(0))
}

/// Is this a Sony ARW (a little-endian TIFF made by Sony with a SubIFD)?
/// The oldest ones have no raw IFD; they are refused by [`read_arw`].
pub fn is_arw(b: &[u8]) -> bool {
    if !b.starts_with(b"II*\0") {
        return false;
    }
    let Ok(t) = Tiff::new(b) else {
        return false;
    };
    let Ok(ifd0) = t.ifd(t.first_ifd) else {
        return false;
    };
    ifd0.entry(T_MAKE)
        .and_then(|e| b.get(e.at..e.at + e.count.min(4)))
        .is_some_and(|s| s.eq_ignore_ascii_case(b"SONY"))
        && ifd0.entry(T_SUB_IFDS).is_some()
}

/// Opens an ARW as an sRGB picture.
pub fn decode_arw(bytes: &[u8]) -> Result<Image> {
    Ok(develop(&read_arw(bytes)?))
}

/// The scrambling of the SR2 block: a stream of words from a generator
/// seeded with the key, exclusive-or'ed over the block (so the same call
/// scrambles and unscrambles).
fn unscramble(data: &mut [u8], key: u32) {
    let mut pad = [0u32; 128];
    let mut k = key;
    for p in pad.iter_mut().take(4) {
        k = k.wrapping_mul(48_828_125).wrapping_add(1);
        *p = k;
    }
    pad[3] = pad[3] << 1 | (pad[0] ^ pad[2]) >> 31;
    for p in 4..127 {
        pad[p] = (pad[p - 4] ^ pad[p - 2]) << 1 | (pad[p - 3] ^ pad[p - 1]) >> 31;
    }
    for p in pad.iter_mut().take(127) {
        *p = p.swap_bytes();
    }
    let mut p = 127usize;
    for c in data.chunks_exact_mut(4) {
        pad[p & 127] = pad[(p + 1) & 127] ^ pad[(p + 65) & 127];
        let w = u32::from_le_bytes([c[0], c[1], c[2], c[3]]) ^ pad[p & 127];
        c.copy_from_slice(&w.to_le_bytes());
        p += 1;
    }
}

/// The values (16 bits each) of a tag in the unscrambled SR2 block, which is
/// an IFD whose offsets are positions in the file; `origin` is where the
/// block starts in the file.
fn sr2_shorts(block: &[u8], origin: usize, file: &[u8], tag: u16) -> Option<Vec<u16>> {
    let n = u16::from_le_bytes([*block.first()?, *block.get(1)?]) as usize;
    for k in 0..n.min(2000) {
        let e = block.get(2 + 12 * k..14 + 12 * k)?;
        if u16::from_le_bytes([e[0], e[1]]) != tag || u16::from_le_bytes([e[2], e[3]]) != 3 {
            continue;
        }
        let count = u32::from_le_bytes([e[4], e[5], e[6], e[7]]) as usize;
        if count == 0 || count > 64 {
            return None;
        }
        let at = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let src: &[u8] = if count * 2 <= 4 {
            &e[8..8 + count * 2]
        } else if at >= origin && at - origin + count * 2 <= block.len() {
            &block[at - origin..at - origin + count * 2]
        } else {
            file.get(at..at.checked_add(count * 2)?)?
        };
        return Some(
            src.chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect(),
        );
    }
    None
}

/// The tone curve of the compressed samples: from 11 bits (twice the value)
/// to the sensor's range, in five pieces that rise by 1, 2, 4, 8 and 16 a step.
fn tone_curve(corners: [usize; 4]) -> Vec<u16> {
    let ends = [0, corners[0], corners[1], corners[2], corners[3], 4095];
    let mut curve = vec![0u16; 4096];
    for piece in 0..5 {
        for j in ends[piece] + 1..=ends[piece + 1] {
            if j < 4096 {
                curve[j] = curve[j - 1].saturating_add(1 << piece);
            }
        }
    }
    curve
}

/// Sony's compressed samples: a row is blocks of 16 bytes, each holding 16
/// samples of the row's even columns (then, for the next block, its odd
/// ones), 32 columns to a pair of blocks: the largest and the smallest value
/// (11 bits each) and where they are (4 bits each), then 14 differences of
/// 7 bits from the smallest, scaled up where the range is wide.
fn arw2_samples(data: &[u8], w: usize, h: usize, curve: &[u16]) -> Result<Vec<u16>> {
    if !w.is_multiple_of(32) || data.len() < w * h {
        return bad("the compressed block is short");
    }
    let mut out = vec![0u16; w * h];
    for row in 0..h {
        let mut col = 0usize;
        for blk in data[row * w..(row + 1) * w].chunks_exact(16) {
            let mut b = [0u8; 16];
            b.copy_from_slice(blk);
            let v = u128::from_le_bytes(b);
            let (max, min) = ((v & 0x7ff) as i32, (v >> 11 & 0x7ff) as i32);
            let (imax, imin) = ((v >> 22 & 15) as usize, (v >> 26 & 15) as usize);
            let mut sh = 0;
            while sh < 4 && (0x80 << sh) <= max - min {
                sh += 1;
            }
            let mut bit = 30;
            for i in 0..16 {
                let pix = if i == imax {
                    max
                } else if i == imin {
                    min
                } else {
                    let d = (if bit < 128 {
                        (v >> bit & 0x7f) as i32
                    } else {
                        0
                    }) << sh;
                    bit += 7;
                    (d + min).min(0x7ff)
                };
                out[row * w + col] = curve[(pix as usize) << 1];
                col += 2;
            }
            // The next block takes the other columns of these 32.
            col -= if col & 1 == 1 { 1 } else { 31 };
        }
    }
    Ok(out)
}

pub(super) fn read_arw(bytes: &[u8]) -> Result<Raw> {
    let t = Tiff::new(bytes)?;
    let ifds = all_ifds(&t);
    let Some(ri) = raw_ifd(&t, &ifds) else {
        return Err(Error::NotYet(NOT_YET));
    };
    let dim = |tag| {
        first(&t, ri, tag)
            .filter(|&v| v > 0)
            .map(|v| v as usize)
            .ok_or(())
            .or_else(|_| bad("the raw image's size"))
    };
    let (w, h) = (dim(T_WIDTH)?, dim(T_HEIGHT)?);
    if w.checked_mul(h).is_none_or(|n| n > MAX_PIXELS) || w < 32 || h < 8 {
        return bad("the picture size is not usable");
    }
    // The tag says 12 for files whose samples reach 14 bits through the
    // curve, so the range is taken as 14 bits.
    let bits = 14;
    let (off, len) = (dim(T_STRIP_OFFSETS)?, dim(T_STRIP_BYTES)?);
    let Some(data) = off
        .checked_add(len)
        .and_then(|e| bytes.get(off..e.min(bytes.len())))
    else {
        return bad("the raw data lies outside the file");
    };
    let cfa: [u8; 4] = match ri.entry(T_CFA).and_then(|e| t.ints(e).ok()).as_deref() {
        Some(&[a, b, c, d]) if [a, b, c, d].iter().all(|v| (0..=2).contains(v)) => {
            [a as u8, b as u8, c as u8, d as u8]
        }
        _ => {
            return Err(Error::Unsupported(
                "a Sony pattern that is not 2 x 2".into(),
            ));
        }
    };
    if cfa.iter().filter(|&&c| c == 1).count() != 2 {
        return bad("the color pattern");
    }

    // The SR2 block: the black level and the tone curve.
    let mut block: Vec<u8> = Vec::new();
    let mut origin = 0usize;
    if let Some(e) = ifds.first().and_then(|i| i.entry(T_SR2_PRIVATE))
        && let Ok(at) = t.u32(e.at)
        && let Ok(sr2) = t.ifd(at as usize)
        // The three are words, whatever type the file says.
        && let (Some(o), Some(n), Some(k)) = (
            word(&t, &sr2, S_OFFSET),
            word(&t, &sr2, S_LENGTH),
            word(&t, &sr2, S_KEY),
        )
        && let Some(src) = (o as usize)
            .checked_add(n as usize)
            .and_then(|end| bytes.get(o as usize..end))
    {
        block = src.to_vec();
        origin = o as usize;
        unscramble(&mut block, k);
    }
    let black = sr2_shorts(&block, origin, bytes, S_BLACK)
        .filter(|v| v.len() == 4)
        .map(|v| v.iter().map(|&x| x as f64).sum::<f64>() / 4.0)
        .unwrap_or(((1u32 << bits) / 32) as f64);
    let corners = sr2_shorts(&block, origin, bytes, S_CURVE)
        .filter(|v| v.len() == 4)
        .map(|v| [0, 1, 2, 3].map(|i| (v[i] >> 2 & 0xfff) as usize))
        .filter(|c| c[0] < c[1] && c[1] < c[2] && c[2] < c[3] && c[3] < 4095)
        .unwrap_or(CURVE_CORNERS);

    let comp = first(&t, ri, T_COMPRESSION).unwrap_or(COMP_NONE);
    let mosaic = if len == w * h && comp == COMP_SONY {
        arw2_samples(data, w, h, &tone_curve(corners))?
    } else if len >= w * h * 2 && (comp == COMP_NONE || comp == COMP_SONY) && len == w * h * 2 {
        unpack(data, 16, w, h, true)?
    } else {
        return Err(Error::NotYet(NOT_YET));
    };

    let area = masked_margins(&mosaic, w, h, 1 << bits);
    let white = white_level(&mosaic, w, area, ((1u32 << bits) - 1) as f64);
    let orientation = ifds
        .first()
        .and_then(|i| first(&t, i, T_ORIENTATION))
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
        black: [black; 4],
        white,
        crop: area,
        to_srgb: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        clip: [1.0; 3],
        exposure: 0.0,
        orientation,
    };
    let preview = ifds
        .iter()
        .filter_map(|i| {
            let o = first(&t, i, T_JPEG_OFFSET)? as usize;
            let n = first(&t, i, T_JPEG_BYTES)? as usize;
            bytes.get(o..o.checked_add(n)?.min(bytes.len()))
        })
        .max_by_key(|j| j.len())
        .and_then(|j| image::load_from_memory_with_format(j, image::ImageFormat::Jpeg).ok())
        .map(|i| i.to_rgb8());
    let (cfa, m) = fit_colors(&raw, preview.as_ref(), SONY_COLOR, Some(cfa));
    raw.cfa = cfa;
    raw.to_srgb = m;
    raw.clip = clip_levels(m);
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::super::raw::apply;
    use super::super::raw_fit::testing::{encode_srgb, ifd, le16, le32, scene};
    use super::*;

    const M: M3 = [[1.6, -0.4, -0.2], [-0.3, 1.5, -0.2], [0.0, -0.5, 1.5]];
    const KEY: u32 = 0x4433_2211;

    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        /// One byte a sample, in blocks of 16.
        Compressed,
        /// Two bytes a sample.
        Uncompressed,
        /// Compressed, but not as the blocks of 16 (the lossless coding).
        Other,
    }

    /// The compressed samples of a mosaic given as 11-bit values: blocks of
    /// 16 of the row's even columns, then of its odd columns, per 32 columns.
    /// The values of a block must lie within 127 of its smallest.
    fn arw2_encode(pix: &[u16], w: usize, h: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for row in 0..h {
            for span in 0..w / 32 {
                for parity in 0..2 {
                    let p: Vec<u16> = (0..16)
                        .map(|i| pix[row * w + span * 32 + parity + 2 * i])
                        .collect();
                    let max = *p.iter().max().unwrap();
                    let min = *p.iter().min().unwrap();
                    let imax = p.iter().position(|&v| v == max).unwrap();
                    let imin = p.iter().rposition(|&v| v == min).unwrap();
                    let mut v = max as u128
                        | (min as u128) << 11
                        | (imax as u128) << 22
                        | (imin as u128) << 26;
                    let mut bit = 30;
                    for (i, &x) in p.iter().enumerate() {
                        if i != imax && i != imin {
                            assert!(x - min < 128);
                            v |= ((x - min) as u128) << bit;
                            bit += 7;
                        }
                    }
                    out.extend(v.to_le_bytes());
                }
            }
        }
        out
    }

    /// The 11-bit values of the compressed test picture: gentle waves.
    fn pix_of(x: usize, y: usize, w: usize, h: usize, pattern: [u8; 4]) -> u16 {
        let c = scene(x, y, w, h);
        let color = pattern[(y & 1) * 2 + (x & 1)] as usize;
        (300.0 + 90.0 * c[color]) as u16
    }

    /// A synthetic ARW: `w` x `h` (`w` a multiple of 32), black 512 and the
    /// curve's corners in an SR2 block (`sr2`), and a JPEG preview the
    /// camera "rendered" from the same scene through `M`.
    fn make_arw(
        w: usize,
        h: usize,
        mode: Mode,
        pattern: [u8; 4],
        sr2: Option<[usize; 4]>,
    ) -> Vec<u8> {
        let mut f = vec![b'I', b'I', 42, 0, 0, 0, 0, 0];
        let blob = |f: &mut Vec<u8>, b: &[u8]| -> u32 {
            let at = f.len() as u32;
            f.extend(b);
            if f.len() % 2 == 1 {
                f.push(0);
            }
            at
        };
        let data: Vec<u8> = match mode {
            Mode::Compressed => {
                let pix: Vec<u16> = (0..w * h)
                    .map(|i| pix_of(i % w, i / w, w, h, pattern))
                    .collect();
                arw2_encode(&pix, w, h)
            }
            Mode::Uncompressed => (0..w * h)
                .flat_map(|i| {
                    let (x, y) = (i % w, i / w);
                    let c = scene(x, y, w, h);
                    let color = pattern[(y & 1) * 2 + (x & 1)] as usize;
                    // A little noise, as a sensor has (no pile-up at the top).
                    let v = 512.0 + c[color] * 12000.0 + ((x * 7 + y * 13) % 17) as f64;
                    (v as u16).to_le_bytes()
                })
                .collect(),
            Mode::Other => vec![0u8; w * h / 3],
        };
        let (pw, ph) = (w / 2, h / 2);
        let mut prev = image::RgbImage::new(pw as u32, ph as u32);
        for y in 0..ph {
            for x in 0..pw {
                let c = scene(x * 2 + 1, y * 2 + 1, w, h);
                let lin = apply(M, c);
                prev.put_pixel(x as u32, y as u32, image::Rgb(lin.map(encode_srgb)));
            }
        }
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 98)
            .encode_image(&prev)
            .unwrap();
        let jpg_at = blob(&mut f, &jpg);
        let data_at = blob(&mut f, &data);
        let make_at = blob(&mut f, b"SONY\0");
        let cfa = u32::from_le_bytes([pattern[0], pattern[1], pattern[2], pattern[3]]);
        let comp = if mode == Mode::Uncompressed { 1 } else { 32767 };
        let raw_ifd = ifd(
            &mut f,
            &[
                (0x100, 3, 1, w as u32),
                (0x101, 3, 1, h as u32),
                (0x102, 3, 1, 12),
                (0x103, 3, 1, comp),
                (0x111, 4, 1, data_at),
                (0x117, 4, 1, data.len() as u32),
                (0x828E, 1, 4, cfa),
            ],
        );
        // The SR2 block: an IFD of the black level and the curve's corners,
        // with its offsets as positions in the file, scrambled.
        let mut sr2_entries = Vec::new();
        if let Some(corners) = sr2 {
            let region_at = f.len() as u32; // where the block will start
            let ifd_len = 2 + 12 * 2 + 4;
            let vals_at = region_at + ifd_len;
            let mut region = Vec::new();
            region.extend(le16(2));
            for (tag, at) in [(0x7010u16, vals_at + 8), (0x7310, vals_at)] {
                region.extend(le16(tag));
                region.extend(le16(3));
                region.extend(le32(4));
                region.extend(le32(at));
            }
            region.extend(le32(0));
            for _ in 0..4 {
                region.extend(le16(512));
            }
            for c in corners {
                region.extend(le16((c << 2) as u16));
            }
            while region.len() % 4 != 0 {
                region.push(0);
            }
            let n = region.len() as u32;
            unscramble(&mut region, KEY);
            f.extend(&region);
            sr2_entries = vec![
                (0x7200u16, 4u16, 1u32, region_at),
                (0x7201, 4, 1, n),
                (0x7221, 4, 1, KEY),
            ];
        }
        let sr2_at = if sr2.is_some() {
            ifd(&mut f, &sr2_entries) as u32
        } else {
            0
        };
        let mut ifd0_entries = vec![
            (0x10F, 2, 5, make_at),
            (0x14A, 4, 1, raw_ifd as u32),
            (0x201, 4, 1, jpg_at),
            (0x202, 4, 1, jpg.len() as u32),
        ];
        if sr2.is_some() {
            ifd0_entries.push((0xC634, 1, 4, sr2_at));
        }
        ifd0_entries.sort();
        let ifd0 = ifd(&mut f, &ifd0_entries);
        f[4..8].copy_from_slice(&le32(ifd0 as u32));
        f
    }

    #[test]
    fn the_tone_curve_rises_in_five_pieces() {
        let c = tone_curve(CURVE_CORNERS);
        // Values measured on real files: the 11-bit value 1000 is 2000, 1300
        // is 3200, 1612 is 5696, and the largest, 2029, is 16628.
        assert_eq!(c[2000], 2000);
        assert_eq!(c[2600], 3200);
        assert_eq!(c[3224], 5696);
        assert_eq!(c[4058], 16628);
    }

    #[test]
    fn the_scrambling_is_its_own_inverse() {
        let src: Vec<u8> = (0..400u32).map(|i| (i * 7 + 3) as u8).collect();
        let mut d = src.clone();
        unscramble(&mut d, KEY);
        assert_ne!(d, src);
        unscramble(&mut d, KEY);
        assert_eq!(d, src);
    }

    #[test]
    fn compressed_samples_come_out_through_the_files_curve() {
        for corners in [None, Some([1800, 2500, 3300, 3600])] {
            let (w, h) = (96, 40);
            let f = make_arw(w, h, Mode::Compressed, [0, 1, 1, 2], corners);
            assert!(is_arw(&f));
            let raw = read_arw(&f).unwrap();
            let curve = tone_curve(corners.unwrap_or(CURVE_CORNERS));
            let want: Vec<u16> = (0..w * h)
                .map(|i| curve[(pix_of(i % w, i / w, w, h, [0, 1, 1, 2]) as usize) << 1])
                .collect();
            assert_eq!(raw.plane.data, want);
            assert_eq!(raw.cfa, [0, 1, 1, 2]);
            // Black: in the SR2 block, else a 32nd of the range.
            assert_eq!(raw.black, [512.0; 4]);
        }
    }

    #[test]
    fn uncompressed_samples_are_read_back_exactly() {
        let (w, h) = (96, 40);
        let f = make_arw(w, h, Mode::Uncompressed, [1, 0, 2, 1], Some(CURVE_CORNERS));
        let raw = read_arw(&f).unwrap();
        let want: Vec<u16> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let c = scene(x, y, w, h);
                (512.0
                    + c[[1, 0, 2, 1][(y & 1) * 2 + (x & 1)] as usize] * 12000.0
                    + ((x * 7 + y * 13) % 17) as f64) as u16
            })
            .collect();
        assert_eq!(raw.plane.data, want);
        assert_eq!(raw.cfa, [1, 0, 2, 1]);
    }

    #[test]
    fn the_colors_are_fitted_to_the_preview() {
        let f = make_arw(
            320,
            240,
            Mode::Uncompressed,
            [0, 1, 1, 2],
            Some(CURVE_CORNERS),
        );
        let raw = read_arw(&f).unwrap();
        assert!(raw.white > 12000.0, "{}", raw.white);
        let img = decode_arw(&f).unwrap();
        assert_eq!((img.w, img.h), (320, 240));
        let mut worst = 0f64;
        for (x, y) in [(30, 30), (160, 120), (280, 200), (80, 200), (240, 30)] {
            let want = apply(M, scene(x, y, 320, 240)).map(|v| encode_srgb(v) as f64);
            let got = img.get(x, y);
            for c in 0..3 {
                worst = worst.max((got[c] as f64 - want[c]).abs());
            }
        }
        assert!(worst < 14.0, "within 14 levels of the preview: {worst}");
    }

    #[test]
    fn a_coding_that_is_not_read_says_so() {
        let f = make_arw(96, 40, Mode::Other, [0, 1, 1, 2], None);
        let e = decode_arw(&f).unwrap_err().to_string();
        assert!(e.contains("can't be opened yet"), "{e}");
    }

    #[test]
    fn a_tiff_that_sony_did_not_make_is_not_an_arw() {
        let mut f = make_arw(96, 40, Mode::Compressed, [0, 1, 1, 2], None);
        let pos = f.windows(4).position(|p| p == b"SONY").unwrap();
        f[pos] = b'X';
        assert!(!is_arw(&f));
    }

    #[test]
    fn the_open_path_reads_an_arw() {
        let f = make_arw(96, 40, Mode::Compressed, [0, 1, 1, 2], Some(CURVE_CORNERS));
        let img = super::super::load_bytes(&f, None).unwrap();
        assert_eq!((img.w, img.h), (96, 40));
    }

    #[test]
    fn a_damaged_file_never_panics() {
        for mode in [Mode::Compressed, Mode::Uncompressed] {
            let f = make_arw(64, 32, mode, [0, 1, 1, 2], Some(CURVE_CORNERS));
            for cut in (0..f.len()).step_by(41) {
                let _ = decode_arw(&f[..cut]);
            }
            let mut seed = 3u32;
            for _ in 0..300 {
                let mut g = f.clone();
                for _ in 0..6 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let i = (seed as usize >> 4) % g.len();
                    g[i] = (seed >> 24) as u8;
                }
                let _ = decode_arw(&g);
            }
        }
    }

    #[test]
    #[ignore]
    fn real_files_are_dumped_for_comparison() {
        super::super::raw::tests::dump_real_files(&["arw"], super::read_arw);
    }
}
