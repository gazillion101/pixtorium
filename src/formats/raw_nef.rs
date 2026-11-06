//! Nikon NEF (F-6b): a TIFF whose raw SubIFD holds the mosaic uncompressed
//! (12 or 14 bits, packed) or in Nikon's Huffman coding (lossless, or lossy
//! through a curve). The pattern is in the file; the colors are fitted to the
//! file's own full-size JPEG preview, because the file's color data is not
//! used. The steps after the mosaic is unpacked are those of a DNG.

use super::raw::{Huff, Ifd, M3, Plane, Raw, Tiff, bad, develop, unpack};
use super::raw_fit::{clip_levels, fit_colors, masked_margins, white_level};
use super::{Error, Result};
use crate::core::Image;

const T_WIDTH: u16 = 0x100;
const T_HEIGHT: u16 = 0x101;
const T_BITS: u16 = 0x102;
const T_COMPRESSION: u16 = 0x103;
const T_MAKE: u16 = 0x10F;
const T_STRIP_OFFSETS: u16 = 0x111;
const T_ORIENTATION: u16 = 0x112;
const T_STRIP_BYTES: u16 = 0x117;
const T_SUB_IFDS: u16 = 0x14A;
const T_JPEG_OFFSET: u16 = 0x201;
const T_JPEG_BYTES: u16 = 0x202;
const T_CFA: u16 = 0x828E;
const T_EXIF: u16 = 0x8769;
const T_MAKER_NOTE: u16 = 0x927C;

/// Nikon's maker note: the black level, and the table that opens the coding.
const N_BLACK: u16 = 0x3D;
const N_CURVE: u16 = 0x8C;
const N_LINEARIZATION: u16 = 0x96;

const COMP_NONE: i64 = 1;
const COMP_NIKON: i64 = 34713;

const MAX_PIXELS: usize = 600_000_000;

/// A typical Nikon camera's colors, white balanced, to linear sRGB (every row
/// sums to 1): the mean over eleven files of nine cameras (D40 to D850, Z6)
/// of the matrix each was fitted to. The fit starts from it.
const NIKON_COLOR: M3 = [
    [1.315, -0.317, 0.002],
    [-0.373, 1.56, -0.187],
    [-0.113, -0.47, 1.582],
];

const HIGH_EFFICIENCY: &str = crate::i18n::n_(
    "Nikon High Efficiency RAW files can't be opened yet. Shoot Lossless compressed or uncompressed RAW, or export a JPEG or TIFF from Nikon's software, then open that.",
);

fn ints(t: &Tiff, ifd: &Ifd, tag: u16) -> Vec<i64> {
    ifd.entry(tag)
        .and_then(|e| t.ints(e).ok())
        .unwrap_or_default()
}

fn first(t: &Tiff, ifd: &Ifd, tag: u16) -> Option<i64> {
    ints(t, ifd, tag).first().copied()
}

/// Every IFD of the file that can hold an image: the chain from the first
/// and the SubIFDs of each.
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

/// The raw image's IFD: the largest that has a color filter pattern.
fn raw_ifd<'a>(t: &Tiff, ifds: &'a [Ifd]) -> Option<&'a Ifd> {
    ifds.iter()
        .filter(|i| i.entry(T_CFA).is_some() && i.entry(T_STRIP_OFFSETS).is_some())
        .max_by_key(|i| first(t, i, T_WIDTH).unwrap_or(0) * first(t, i, T_HEIGHT).unwrap_or(0))
}

/// Is this a Nikon NEF (a TIFF made by Nikon with a raw image in a SubIFD)?
pub fn is_nef(b: &[u8]) -> bool {
    let Ok(t) = Tiff::new(b) else {
        return false;
    };
    let Ok(ifd0) = t.ifd(t.first_ifd) else {
        return false;
    };
    let nikon = ifd0
        .entry(T_MAKE)
        .and_then(|e| b.get(e.at..e.at + e.count.min(5)))
        .is_some_and(|s| s.eq_ignore_ascii_case(b"NIKON"));
    nikon && ifd0.entry(T_SUB_IFDS).is_some() && raw_ifd(&t, &all_ifds(&t)).is_some()
}

/// Opens a NEF as an sRGB picture.
pub fn decode_nef(bytes: &[u8]) -> Result<Image> {
    Ok(develop(&read_nef(bytes)?))
}

/// A bit reader for Nikon's coding: most significant bit first, no stuffing.
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    acc: u64,
    have: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        while self.have < n {
            let b = *self
                .d
                .get(self.pos)
                .ok_or(())
                .or_else(|_| bad("the Nikon data is cut short"))?;
            self.pos += 1;
            self.acc = self.acc << 8 | b as u64;
            self.have += 8;
        }
        self.have -= n;
        Ok(((self.acc >> self.have) & ((1u64 << n) - 1)) as u32)
    }

    fn symbol(&mut self, h: &Huff) -> Result<u8> {
        let mut code = 0i32;
        for len in 1..=16 {
            code = code << 1 | self.take(1)? as i32;
            if h.max[len] >= 0 && code <= h.max[len] && code >= h.min[len] {
                let i = h.first[len] + (code - h.min[len]) as usize;
                return h
                    .symbols
                    .get(i)
                    .copied()
                    .ok_or(())
                    .or_else(|_| bad("a Huffman code"));
            }
        }
        bad("a Huffman code")
    }
}

/// Nikon's code tables: 16 counts (codes of 1 to 16 bits), then the symbols.
/// Each symbol is the bits of the difference (low four) and how many of
/// them are dropped (high four). Per coding: 12-bit lossy, 12-bit lossy
/// after the table's split row, 12-bit lossless, then the same three for
/// 14 bits.
const TREES: [&[u8]; 6] = [
    &[
        0, 1, 5, 1, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0, 0, 0, 5, 4, 3, 6, 2, 7, 1, 0, 8, 9, 11, 10, 12,
    ],
    &[
        0, 1, 5, 1, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0, 0, 0, 0x39, 0x5a, 0x38, 0x27, 0x16, 5, 4, 3, 2,
        1, 0, 11, 12, 12,
    ],
    &[
        0, 1, 4, 2, 3, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 4, 6, 3, 7, 2, 8, 1, 9, 0, 10, 11, 12,
    ],
    &[
        0, 1, 4, 3, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0, 0, 0, 5, 6, 4, 7, 8, 3, 9, 2, 1, 0, 10, 11, 12,
        13, 14,
    ],
    &[
        0, 1, 5, 1, 1, 1, 1, 1, 1, 1, 2, 0, 0, 0, 0, 0, 8, 0x5c, 0x4b, 0x3a, 0x29, 7, 6, 5, 4, 3,
        2, 1, 0, 13, 14,
    ],
    &[
        0, 1, 4, 2, 2, 3, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 7, 6, 8, 5, 9, 4, 10, 3, 11, 12, 2, 0, 1,
        13, 14,
    ],
];

/// A code table; a table with more codes than symbols listed has zeros for
/// the rest.
fn tree(i: usize) -> Result<Huff> {
    let mut symbols = TREES[i][16..].to_vec();
    symbols.resize(16, 0);
    Huff::new(&TREES[i][..16], &symbols)
}

/// The samples of Nikon's coding: each sample is the previous one of its
/// color in the row (the first two of a row: the same column two rows up)
/// plus a coded difference, then taken through the table of the file.
fn nikon_samples(
    data: &[u8],
    w: usize,
    h: usize,
    bits: usize,
    meta: &Tiff,
    at: usize,
) -> Result<Vec<u16>> {
    let b = |o: usize| -> Result<u8> {
        meta.b
            .get(at + o)
            .copied()
            .ok_or(())
            .or_else(|_| bad("the Nikon table"))
    };
    let (ver0, ver1) = (b(0)?, b(1)?);
    let mut p = at + 2;
    if ver0 == 0x49 || ver1 == 0x58 {
        p += 2110;
    }
    let mut kind = 0;
    if ver0 == 0x46 {
        kind = 2;
    }
    if bits == 14 {
        kind += 3;
    }
    let mut vpred = [[0i32; 2]; 2];
    for (i, v) in vpred.iter_mut().flatten().enumerate() {
        *v = meta.u16(p + 2 * i)? as i16 as i32;
    }
    p += 8;
    let max = (1usize << bits) & 0x7fff;
    let mut curve: Vec<u16> = (0..0x4000u32).map(|i| i as u16).collect();
    let csize = meta.u16(p)? as usize;
    p += 2;
    let mut split = 0usize;
    let step = if csize > 1 { max / (csize - 1) } else { 0 };
    if ver0 == 0x44 && ver1 == 0x20 && step > 0 {
        let mut knots = vec![0u16; max + step + 1];
        for i in 0..csize {
            if i * step < knots.len() {
                knots[i * step] = meta.u16(p + 2 * i)?;
            }
        }
        for i in 0..max.min(curve.len()) {
            let (lo, f) = (i - i % step, i % step);
            curve[i] =
                ((knots[lo] as usize * (step - f) + knots[lo + step] as usize * f) / step) as u16;
        }
        split = meta.u16(at + 562)? as usize;
    } else if ver0 != 0x46 && csize <= 0x4001 {
        for i in 0..csize.min(curve.len()) {
            curve[i] = meta.u16(p + 2 * i)?;
        }
    }
    let mut huff = tree(kind)?;
    let mut min = 0i32;
    let mut cap = max as i32;
    let mut rd = Bits {
        d: data,
        pos: 0,
        acc: 0,
        have: 0,
    };
    let mut out = vec![0u16; w * h];
    for row in 0..h {
        if split != 0 && row == split {
            huff = tree(kind + 1)?;
            min = 16;
            cap += 32;
        }
        let mut hpred = [0i32; 2];
        for col in 0..w {
            let i = rd.symbol(&huff)? as u32;
            let (len, shl) = (i & 15, i >> 4);
            let diff = if len == 0 {
                0
            } else {
                let v = (((rd.take(len.saturating_sub(shl))? << 1) + 1) << shl >> 1) as i32;
                if v & (1 << (len - 1)) == 0 {
                    v - ((1 << len) - i32::from(shl == 0))
                } else {
                    v
                }
            };
            if col < 2 {
                vpred[row & 1][col] += diff;
                hpred[col] = vpred[row & 1][col];
            } else {
                hpred[col & 1] += diff;
            }
            if hpred[col & 1] + min < 0 || hpred[col & 1] + min >= cap {
                return bad("a Nikon difference is out of range");
            }
            out[row * w + col] = curve[(hpred[col & 1]).clamp(0, 0x3fff) as usize];
        }
    }
    Ok(out)
}

/// `n` samples of `bits` bits, each starting where the one before ended, the
/// least significant bits of a byte first.
fn unpack_low_first(row: &[u8], bits: usize, n: usize) -> Vec<u16> {
    let (mut acc, mut have) = (0u32, 0usize);
    let mut it = row.iter();
    (0..n)
        .map(|_| {
            while have < bits {
                acc |= (*it.next().unwrap_or(&0) as u32) << have;
                have += 8;
            }
            let v = acc & ((1 << bits) - 1);
            acc >>= bits;
            have -= bits;
            v as u16
        })
        .collect()
}

pub(super) fn read_nef(bytes: &[u8]) -> Result<Raw> {
    let t = Tiff::new(bytes)?;
    let ifds = all_ifds(&t);
    let Some(ri) = raw_ifd(&t, &ifds) else {
        return Err(Error::Unsupported(
            "this Nikon file has no raw image".into(),
        ));
    };
    let dim = |tag| {
        first(&t, ri, tag)
            .filter(|&v| v > 0)
            .map(|v| v as usize)
            .ok_or(())
            .or_else(|_| bad("the raw image's size"))
    };
    let (w, h) = (dim(T_WIDTH)?, dim(T_HEIGHT)?);
    if w.checked_mul(h).is_none_or(|n| n > MAX_PIXELS) || w < 8 || h < 8 {
        return bad("the picture size is not usable");
    }
    let bits = first(&t, ri, T_BITS).unwrap_or(12) as usize;
    if bits != 12 && bits != 14 {
        return Err(Error::Unsupported(format!(
            "a Nikon raw image of {bits} bits"
        )));
    }
    // The data: one strip, or several (rows are stored in strips of a few).
    let (offs, lens) = (ints(&t, ri, T_STRIP_OFFSETS), ints(&t, ri, T_STRIP_BYTES));
    if offs.is_empty() || offs.len() != lens.len() {
        return bad("the raw data's strips");
    }
    let mut joined = Vec::new();
    for (&o, &n) in offs.iter().zip(&lens) {
        let (o, n) = (o as usize, n as usize);
        let Some(part) = o.checked_add(n).and_then(|e| bytes.get(o..e)) else {
            return bad("the raw data lies outside the file");
        };
        joined.extend_from_slice(part);
    }
    let data = &joined[..];
    let len = data.len();

    // The pattern, as the file gives it: 0 red, 1 green, 2 blue.
    let cfa: [u8; 4] = match ri.entry(T_CFA).and_then(|e| t.ints(e).ok()).as_deref() {
        Some(&[a, b, c, d]) if [a, b, c, d].iter().all(|v| (0..=2).contains(v)) => {
            [a as u8, b as u8, c as u8, d as u8]
        }
        _ => {
            return Err(Error::Unsupported(
                "a Nikon pattern that is not 2 x 2".into(),
            ));
        }
    };
    if cfa.iter().filter(|&&c| c == 1).count() != 2 {
        return bad("the color pattern");
    }

    // The maker note: with Nikon's own header ("Nikon", a version, a TIFF
    // header at 10) its offsets count from that header.
    let mk = ifds
        .first()
        .and_then(|i0| i0.entry(T_EXIF))
        .and_then(|e| t.ints(e).ok())
        .and_then(|v| v.first().copied())
        .and_then(|o| t.ifd(o as usize).ok())
        .and_then(|exif| exif.entry(T_MAKER_NOTE));
    let note = mk.and_then(|e| {
        let n = bytes.get(e.at..e.at.checked_add(e.count)?.min(bytes.len()))?;
        let m = if n.starts_with(b"Nikon\0") {
            n.get(10..)?
        } else {
            n
        };
        let mt = Tiff::new(m).ok()?;
        let ifd = mt.ifd(mt.first_ifd).ok()?;
        Some((m, ifd))
    });

    let comp = first(&t, ri, T_COMPRESSION).unwrap_or(COMP_NONE);
    // Samples stored as they are (packed, or each in two bytes) fill the
    // data; Nikon's coding is shorter. A row can end in padding.
    let packed_row = (w * bits).div_ceil(8);
    let stride = len / h;
    let mosaic = if len >= packed_row * h {
        let mut out = Vec::with_capacity(w * h);
        for r in 0..h {
            let row = &data[r * stride..];
            out.extend(if stride >= w * 2 {
                unpack(row, 16, w, 1, t.le)?
            } else if comp == COMP_NIKON {
                // The mirrorless cameras pack the low bits first.
                unpack_low_first(&row[..packed_row], bits, w)
            } else {
                unpack(row, bits, w, 1, t.le)?
            });
        }
        out
    } else if comp == COMP_NIKON {
        let Some((m, ifd)) = &note else {
            return bad("the Nikon table is missing");
        };
        let mt = Tiff::new(m)?;
        let Some(e) = ifd.entry(N_LINEARIZATION).or_else(|| ifd.entry(N_CURVE)) else {
            return Err(Error::NotYet(HIGH_EFFICIENCY));
        };
        nikon_samples(data, w, h, bits, &mt, e.at)?
    } else {
        return Err(Error::NotYet(HIGH_EFFICIENCY));
    };

    let black = note
        .as_ref()
        .and_then(|(m, ifd)| {
            let mt = Tiff::new(m).ok()?;
            let v = mt.ints(ifd.entry(N_BLACK)?).ok()?;
            // Stored for 14 bits.
            (v.len() >= 4)
                .then(|| v[..4].iter().sum::<i64>() as f64 / 4.0 / f64::from(1u32 << (14 - bits)))
        })
        .unwrap_or(0.0);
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
    // The largest JPEG in the file is the camera's own picture of it.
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
    let (cfa, m) = fit_colors(&raw, preview.as_ref(), NIKON_COLOR, Some(cfa));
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

    /// How the samples are stored.
    #[derive(Clone, Copy, PartialEq)]
    enum Coding {
        /// Uncompressed, packed, two rows to a strip.
        Packed,
        /// Nikon's lossless coding.
        Lossless,
        /// Nikon's lossy coding through a curve that doubles the value.
        Curve,
        /// The mirrorless cameras': packed low bits first, rows padded.
        LowFirst,
    }

    /// The codes of a table, by symbol (the shortest code of a symbol).
    fn codes(kind: usize) -> std::collections::HashMap<u8, (u32, u32)> {
        let t = TREES[kind];
        let mut symbols = t[16..].to_vec();
        symbols.resize(16, 0);
        let mut map = std::collections::HashMap::new();
        let (mut code, mut k) = (0u32, 0usize);
        for len in 1..=16u32 {
            for _ in 0..t[len as usize - 1] {
                map.entry(symbols[k]).or_insert((code, len));
                code += 1;
                k += 1;
            }
            code <<= 1;
        }
        map
    }

    /// Nikon's coding of a mosaic of the values the decoder will have before
    /// its curve: the differences from the sample two columns back (the first
    /// two of a row: from the row two up).
    fn nikon_encode(vals: &[u16], w: usize, h: usize, kind: usize) -> Vec<u8> {
        let table = codes(kind);
        let mut bw = Bw::new();
        let mut vpred = [[0i32; 2]; 2];
        for row in 0..h {
            let mut hpred = [0i32; 2];
            for col in 0..w {
                let cur = vals[row * w + col] as i32;
                let pred = if col < 2 {
                    vpred[row & 1][col]
                } else {
                    hpred[col & 1]
                };
                let d = cur - pred;
                if col < 2 {
                    vpred[row & 1][col] = cur;
                }
                hpred[col & 1] = cur;
                let len = 32 - (d.unsigned_abs()).leading_zeros();
                let (code, clen) = table[&(len as u8)];
                bw.put(code, clen);
                if len > 0 {
                    let bits = if d > 0 { d } else { d + (1 << len) - 1 };
                    bw.put(bits as u32, len);
                }
            }
        }
        bw.finish()
    }

    /// A synthetic NEF: a `w` x `h` mosaic of `bits` bits with `margin`
    /// masked columns at the right, a black level of 1/16 of the range
    /// (in the maker note, as for 14 bits), a JPEG preview the camera
    /// "rendered" from the same scene through `cam_to_srgb`.
    fn make_nef(
        w: usize,
        h: usize,
        bits: usize,
        coding: Coding,
        pattern: [u8; 4],
        cam_to_srgb: M3,
        margin: usize,
    ) -> Vec<u8> {
        let range = ((1usize << bits) - 1) as f64;
        let black = (range / 16.0).round();
        let aw = w - margin;
        let mut mosaic = vec![0u16; w * h];
        for y in 0..h {
            for x in 0..w {
                mosaic[y * w + x] = if x >= aw {
                    black as u16
                } else {
                    let c = scene(x, y, aw, h);
                    let color = pattern[(y & 1) * 2 + (x & 1)] as usize;
                    let v = black + c[color] * range * 0.8 * [1.0, 1.8, 1.0][color] / 1.8;
                    let v = v.round() as u16;
                    if coding == Coding::Curve { v & !1 } else { v }
                };
            }
        }
        let mut f = vec![b'I', b'I', 42, 0, 0, 0, 0, 0];
        let blob = |f: &mut Vec<u8>, b: &[u8]| -> u32 {
            let at = f.len() as u32;
            f.extend(b);
            if f.len() % 2 == 1 {
                f.push(0);
            }
            at
        };
        // The preview.
        let (pw, ph) = (aw / 2, h / 2);
        let mut prev = image::RgbImage::new(pw as u32, ph as u32);
        for y in 0..ph {
            for x in 0..pw {
                let lin = apply(cam_to_srgb, scene(x * 2 + 1, y * 2 + 1, aw, h));
                prev.put_pixel(x as u32, y as u32, image::Rgb(lin.map(encode_srgb)));
            }
        }
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 98)
            .encode_image(&prev)
            .unwrap();
        let jpg_at = blob(&mut f, &jpg);
        // The raw data and how it is described.
        let (data, comp, strips): (Vec<u8>, u32, Vec<(u32, u32)>) = match coding {
            Coding::Packed => {
                let mut bw = Bw::new();
                let mut strips = Vec::new();
                let mut start = 0;
                for y in 0..h {
                    for x in 0..w {
                        bw.put(mosaic[y * w + x] as u32, bits as u32);
                    }
                    if y % 2 == 1 {
                        strips.push(start);
                        start = bw.out.len();
                    }
                }
                let out = bw.finish();
                let strips = strips
                    .iter()
                    .map(|&s| (s as u32, 0))
                    .chain([(out.len() as u32, 0)])
                    .collect::<Vec<_>>();
                (out, 1, strips)
            }
            Coding::LowFirst => {
                let stride = (w * bits).div_ceil(8) + 6;
                let mut out = vec![0u8; stride * h];
                for y in 0..h {
                    let (mut acc, mut have, mut at) = (0u64, 0usize, y * stride);
                    for x in 0..w {
                        acc |= (mosaic[y * w + x] as u64) << have;
                        have += bits;
                        while have >= 8 {
                            out[at] = acc as u8;
                            at += 1;
                            acc >>= 8;
                            have -= 8;
                        }
                    }
                    if have > 0 {
                        out[at] = acc as u8;
                    }
                }
                (out, 34713, vec![(0, 0)])
            }
            Coding::Lossless | Coding::Curve => {
                let kind = match (coding, bits) {
                    (Coding::Curve, _) => 0,
                    (_, 12) => 2,
                    _ => 5,
                };
                let vals: Vec<u16> = if coding == Coding::Curve {
                    mosaic.iter().map(|&v| v / 2).collect()
                } else {
                    mosaic.clone()
                };
                (nikon_encode(&vals, w, h, kind), 34713, vec![(0, 0)])
            }
        };
        let data_at = f.len() as u32;
        f.extend(&data);
        if f.len() % 2 == 1 {
            f.push(0);
        }
        // The strips: offsets and byte counts (a packed mosaic has several).
        let (strip_offsets, strip_bytes): (Vec<u32>, Vec<u32>) = if coding == Coding::Packed {
            // `strips` holds each strip's start; the last entry is the end.
            let starts: Vec<u32> = strips.iter().map(|s| s.0).collect();
            let n = starts.len() - 1;
            let mut offs = Vec::new();
            let mut lens = Vec::new();
            // The starts were pushed per two rows; the first is 0.
            let mut ends: Vec<u32> = starts[1..n].to_vec();
            ends.push(starts[n]);
            let mut begin = 0u32;
            for e in &ends {
                offs.push(data_at + begin);
                lens.push(e - begin);
                begin = *e;
            }
            (offs, lens)
        } else {
            (vec![data_at], vec![data.len() as u32])
        };
        let offs_at = blob(
            &mut f,
            &strip_offsets
                .iter()
                .flat_map(|v| le32(*v))
                .collect::<Vec<u8>>(),
        );
        let lens_at = blob(
            &mut f,
            &strip_bytes
                .iter()
                .flat_map(|v| le32(*v))
                .collect::<Vec<u8>>(),
        );
        // The maker note: Nikon's header, a TIFF header, an IFD with the
        // black level and the table that opens the coding.
        let table: Vec<u8> = match coding {
            Coding::Lossless => [&[0x46u8, 0x30][..], &[0; 8], &[0; 2]].concat(),
            Coding::Curve => {
                let mut t = vec![0x41u8, 0x30];
                t.extend([0u8; 8]);
                t.extend(le16(4096));
                for i in 0..4096u32 {
                    t.extend(le16((i * 2).min(4095) as u16));
                }
                t
            }
            _ => Vec::new(),
        };
        let mut mk = b"Nikon\0\x02\x11\0\0".to_vec();
        mk.extend(b"II*\0\x08\0\0\0");
        let n_entries = if table.is_empty() { 1 } else { 2 };
        let ifd_len = 2 + 12 * n_entries + 4;
        let black_at = 8 + ifd_len;
        let table_at = black_at + 8;
        mk.extend(le16(n_entries as u16));
        // The black level is stored for 14 bits.
        mk.extend([0x3D, 0, 3, 0, 4, 0, 0, 0]);
        mk.extend(le32(black_at as u32));
        if !table.is_empty() {
            mk.extend([0x96, 0, 7, 0]);
            mk.extend(le32(table.len() as u32));
            mk.extend(le32(table_at as u32));
        }
        mk.extend(le32(0));
        let black14 = (black * f64::from(1u32 << (14 - bits))) as u16;
        for _ in 0..4 {
            mk.extend(le16(black14));
        }
        mk.extend(&table);
        let mk_at = blob(&mut f, &mk);
        let make_at = blob(&mut f, b"NIKON CORPORATION\0");
        let cfa = u32::from_le_bytes([pattern[0], pattern[1], pattern[2], pattern[3]]);
        let raw_ifd = ifd(
            &mut f,
            &[
                (0x100, 4, 1, w as u32),
                (0x101, 4, 1, h as u32),
                (0x102, 3, 1, bits as u32),
                (0x103, 3, 1, comp),
                (
                    0x111,
                    4,
                    strip_offsets.len() as u32,
                    if strip_offsets.len() == 1 {
                        strip_offsets[0]
                    } else {
                        offs_at
                    },
                ),
                (
                    0x117,
                    4,
                    strip_bytes.len() as u32,
                    if strip_bytes.len() == 1 {
                        strip_bytes[0]
                    } else {
                        lens_at
                    },
                ),
                (0x828E, 1, 4, cfa),
            ],
        );
        let prev_ifd = ifd(
            &mut f,
            &[(0x201, 4, 1, jpg_at), (0x202, 4, 1, jpg.len() as u32)],
        );
        let exif = ifd(&mut f, &[(0x927C, 7, mk.len() as u32, mk_at)]);
        let subs_at = blob(
            &mut f,
            &[le32(prev_ifd as u32), le32(raw_ifd as u32)].concat(),
        );
        let ifd0 = ifd(
            &mut f,
            &[
                (0x10F, 2, 18, make_at),
                (0x14A, 4, 2, subs_at),
                (0x8769, 4, 1, exif as u32),
            ],
        );
        f[4..8].copy_from_slice(&le32(ifd0 as u32));
        f
    }

    const M: M3 = [[1.6, -0.4, -0.2], [-0.3, 1.5, -0.2], [0.0, -0.5, 1.5]];

    /// What the reader must have unpacked: the mosaic as made.
    fn expected(
        w: usize,
        h: usize,
        bits: usize,
        pattern: [u8; 4],
        margin: usize,
        curve: bool,
    ) -> Vec<u16> {
        let range = ((1usize << bits) - 1) as f64;
        let black = (range / 16.0).round();
        let aw = w - margin;
        let mut m = vec![0u16; w * h];
        for y in 0..h {
            for x in 0..w {
                m[y * w + x] = if x >= aw {
                    black as u16
                } else {
                    let c = scene(x, y, aw, h);
                    let color = pattern[(y & 1) * 2 + (x & 1)] as usize;
                    let v = (black + c[color] * range * 0.8 * [1.0, 1.8, 1.0][color] / 1.8).round()
                        as u16;
                    if curve { v & !1 } else { v }
                };
            }
        }
        m
    }

    #[test]
    fn every_way_of_storing_the_samples_is_read_back_exactly() {
        for (coding, bits, curve) in [
            (Coding::Packed, 12, false),
            (Coding::Packed, 14, false),
            (Coding::Lossless, 12, false),
            (Coding::Lossless, 14, false),
            (Coding::Curve, 12, true),
            (Coding::LowFirst, 14, false),
        ] {
            let f = make_nef(120, 80, bits, coding, [0, 1, 1, 2], M, 0);
            assert!(is_nef(&f));
            let raw = read_nef(&f).unwrap_or_else(|e| panic!("{bits} bits: {e}"));
            assert_eq!(
                raw.plane.data,
                expected(120, 80, bits, [0, 1, 1, 2], 0, curve),
                "{bits} bits"
            );
            assert_eq!(raw.cfa, [0, 1, 1, 2]);
        }
    }

    #[test]
    fn the_black_level_is_the_makers_scaled_to_the_samples() {
        for bits in [12, 14] {
            let f = make_nef(64, 64, bits, Coding::Packed, [0, 1, 1, 2], M, 0);
            let raw = read_nef(&f).unwrap();
            let want = (((1usize << bits) - 1) as f64 / 16.0).round();
            assert!(raw.black.iter().all(|&b| (b - want).abs() < 1.0), "{bits}");
        }
    }

    #[test]
    fn the_pattern_comes_from_the_file() {
        for pattern in [[0, 1, 1, 2], [1, 0, 2, 1], [1, 2, 0, 1], [2, 1, 1, 0]] {
            let f = make_nef(120, 80, 12, Coding::Packed, pattern, M, 0);
            assert_eq!(read_nef(&f).unwrap().cfa, pattern);
        }
    }

    #[test]
    fn masked_columns_at_the_edge_are_left_out() {
        let f = make_nef(400, 120, 14, Coding::Packed, [0, 1, 1, 2], M, 8);
        let img = decode_nef(&f).unwrap();
        assert_eq!((img.w, img.h), (392, 120));
    }

    #[test]
    fn the_colors_are_fitted_to_the_preview() {
        let f = make_nef(400, 300, 14, Coding::Lossless, [1, 0, 2, 1], M, 0);
        let img = decode_nef(&f).unwrap();
        assert_eq!((img.w, img.h), (400, 300));
        let mut worst = 0f64;
        for (x, y) in [(40, 40), (200, 150), (340, 250), (100, 250), (300, 40)] {
            let want = apply(M, scene(x, y, 400, 300)).map(|v| encode_srgb(v) as f64);
            let got = img.get(x, y);
            for c in 0..3 {
                worst = worst.max((got[c] as f64 - want[c]).abs());
            }
        }
        assert!(worst < 12.0, "within 12 levels of the preview: {worst}");
    }

    #[test]
    fn a_tiff_from_a_nikon_that_is_not_a_raw_is_left_to_the_tiff_reader() {
        let mut f = make_nef(64, 64, 12, Coding::Packed, [0, 1, 1, 2], M, 0);
        // No pattern tag in the raw IFD: the file has no raw image.
        let pos = f.windows(2).position(|p| p == [0x8E, 0x82]).unwrap();
        f[pos] = 0x00;
        f[pos + 1] = 0x00;
        assert!(!is_nef(&f));
    }

    #[test]
    fn the_open_path_reads_a_nef() {
        let f = make_nef(96, 64, 12, Coding::Lossless, [0, 1, 1, 2], M, 0);
        let img = super::super::load_bytes(&f, None).unwrap();
        assert_eq!((img.w, img.h), (96, 64));
    }

    #[test]
    fn a_coding_with_no_table_says_so() {
        // Compressed (shorter than the samples) but with no table to open it.
        let mut f = make_nef(64, 64, 12, Coding::Lossless, [0, 1, 1, 2], M, 0);
        let pos = f.windows(2).position(|p| p == [0x96, 0x00]).unwrap();
        f[pos] = 0x01;
        let e = decode_nef(&f).unwrap_err().to_string();
        assert!(e.contains("can't be opened yet"), "{e}");
    }

    #[test]
    fn a_damaged_file_never_panics() {
        for coding in [Coding::Packed, Coding::Lossless, Coding::Curve] {
            let f = make_nef(64, 48, 12, coding, [0, 1, 1, 2], M, 0);
            for cut in (0..f.len()).step_by(37) {
                let _ = decode_nef(&f[..cut]);
            }
            let mut seed = 7u32;
            for _ in 0..300 {
                let mut g = f.clone();
                for _ in 0..6 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let i = (seed as usize >> 4) % g.len();
                    g[i] = (seed >> 24) as u8;
                }
                let _ = decode_nef(&g);
            }
        }
    }

    #[test]
    #[ignore]
    fn real_files_are_dumped_for_comparison() {
        super::super::raw::tests::dump_real_files(&["nef"], read_nef);
    }
}
