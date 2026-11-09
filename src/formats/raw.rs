//! Camera RAW: Adobe DNG (F-6).
//!
//! A DNG is a TIFF whose main image is the sensor's mosaic (one color per
//! pixel). It is read here, with no outside RAW library (the available ones
//! are copyleft and this program builds from permissive crates only), in
//! four steps: read the tags, unpack the samples (uncompressed, or lossless
//! JPEG), fill in the two missing colors at each pixel by averaging the
//! neighbors that have them, and turn the camera's colors into sRGB with the
//! file's own matrices, white balance and exposure.
//!
//! The other makers' formats have their own readers (`raw_cr2`, `raw_nef`,
//! `raw_arw`, `raw_orf`, `raw_rw2`, `raw_raf`); a Canon CR3's sensor data is
//! not read yet, and it opens from the camera's own JPEG (`raw_cr3`).

use super::{Error, Result};
use crate::core::Image;

/// Most pixels a RAW picture may have (a 400-megapixel camera back is the
/// largest there is); beyond this a file is called corrupt.
const MAX_PIXELS: usize = 600_000_000;

const T_NEW_SUBFILE: u16 = 254;
const T_WIDTH: u16 = 256;
const T_LENGTH: u16 = 257;
const T_BITS: u16 = 258;
const T_COMPRESSION: u16 = 259;
const T_PHOTOMETRIC: u16 = 262;
const T_STRIP_OFFSETS: u16 = 273;
const T_ORIENTATION: u16 = 274;
const T_SAMPLES: u16 = 277;
const T_ROWS_PER_STRIP: u16 = 278;
const T_STRIP_BYTES: u16 = 279;
const T_SUB_IFDS: u16 = 330;
const T_TILE_WIDTH: u16 = 322;
const T_TILE_LENGTH: u16 = 323;
const T_TILE_OFFSETS: u16 = 324;
const T_TILE_BYTES: u16 = 325;
const T_CFA_DIM: u16 = 33421;
const T_CFA_PATTERN: u16 = 33422;
const T_DNG_VERSION: u16 = 50706;
const T_COLOR_MATRIX_1: u16 = 50721;
const T_COLOR_MATRIX_2: u16 = 50722;
const T_LINEARIZATION_TABLE: u16 = 50712;
const T_BLACK_LEVEL: u16 = 50714;
const T_WHITE_LEVEL: u16 = 50717;
const T_DEFAULT_CROP_ORIGIN: u16 = 50719;
const T_DEFAULT_CROP_SIZE: u16 = 50720;
const T_AS_SHOT_NEUTRAL: u16 = 50728;
const T_BASELINE_EXPOSURE: u16 = 50730;
const T_ACTIVE_AREA: u16 = 50829;
const T_FORWARD_MATRIX_1: u16 = 50964;
const T_FORWARD_MATRIX_2: u16 = 50965;

const PHOTOMETRIC_CFA: u32 = 32803;
const PHOTOMETRIC_LINEAR_RAW: u32 = 34892;

const LOSSY_DNG: &str = "DNG files with lossy compression can't be opened yet. In Adobe's DNG Converter choose lossless compression (or uncompressed), or export a JPEG or TIFF from your camera's own software, then open that.";
const JXL_DNG: &str = "DNG files compressed with JPEG XL (the RAW of some newer phones) can't be opened yet. Choose a lossless RAW mode in the camera app, or export a JPEG or TIFF, then open that.";

pub(super) fn bad<T>(what: &str) -> Result<T> {
    Err(Error::Corrupt(format!("camera RAW file: {what}")))
}

/// Is this a DNG (a TIFF that carries the DNG version tag)?
pub fn is_dng(bytes: &[u8]) -> bool {
    let Ok(t) = Tiff::new(bytes) else {
        return false;
    };
    t.ifd(t.first_ifd)
        .is_ok_and(|ifd| ifd.entry(T_DNG_VERSION).is_some())
}

// ---------------------------------------------------------------------------
// TIFF structure

pub(super) struct Tiff<'a> {
    pub(super) b: &'a [u8],
    pub(super) le: bool,
    pub(super) first_ifd: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub(super) tag: u16,
    pub(super) typ: u16,
    pub(super) count: usize,
    /// Where the values are in the file.
    pub(super) at: usize,
}

pub(super) struct Ifd {
    pub(super) entries: Vec<Entry>,
}

impl Ifd {
    pub(super) fn entry(&self, tag: u16) -> Option<Entry> {
        self.entries.iter().copied().find(|e| e.tag == tag)
    }
}

impl<'a> Tiff<'a> {
    pub(super) fn new(b: &'a [u8]) -> Result<Self> {
        if b.len() < 8 {
            return bad("too short");
        }
        let le = match &b[..2] {
            b"II" => true,
            b"MM" => false,
            _ => return bad("not a TIFF"),
        };
        let t = Tiff {
            b,
            le,
            first_ifd: 0,
        };
        if t.u16(2)? != 42 {
            return bad("not a TIFF");
        }
        let first_ifd = t.u32(4)? as usize;
        Ok(Tiff { first_ifd, ..t })
    }

    pub(super) fn u16(&self, o: usize) -> Result<u16> {
        let s = self
            .b
            .get(o..o + 2)
            .ok_or(())
            .or_else(|_| bad("cut short"))?;
        Ok(if self.le {
            u16::from_le_bytes([s[0], s[1]])
        } else {
            u16::from_be_bytes([s[0], s[1]])
        })
    }

    pub(super) fn u32(&self, o: usize) -> Result<u32> {
        let s = self
            .b
            .get(o..o + 4)
            .ok_or(())
            .or_else(|_| bad("cut short"))?;
        let a = [s[0], s[1], s[2], s[3]];
        Ok(if self.le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    }

    /// Where the IFD after the one at `off` starts (0: none).
    pub(super) fn next_ifd(&self, off: usize) -> Result<usize> {
        let n = self.u16(off)? as usize;
        Ok(self.u32(off + 2 + n * 12)? as usize)
    }

    pub(super) fn ifd(&self, off: usize) -> Result<Ifd> {
        let n = self.u16(off)? as usize;
        let mut entries = Vec::with_capacity(n);
        for k in 0..n {
            let e = off + 2 + k * 12;
            let tag = self.u16(e)?;
            let typ = self.u16(e + 2)?;
            let count = self.u32(e + 4)? as usize;
            let size = type_size(typ) * count;
            let at = if size <= 4 {
                e + 8
            } else {
                self.u32(e + 8)? as usize
            };
            if type_size(typ) == 0 || at.checked_add(size).is_none_or(|end| end > self.b.len()) {
                continue; // an unknown type or values outside the file: skip the tag
            }
            entries.push(Entry {
                tag,
                typ,
                count,
                at,
            });
        }
        Ok(Ifd { entries })
    }

    /// The integer values of a tag (BYTE, SHORT, LONG, SBYTE, SSHORT, SLONG).
    pub(super) fn ints(&self, e: Entry) -> Result<Vec<i64>> {
        let mut out = Vec::with_capacity(e.count.min(1 << 20));
        for k in 0..e.count.min(1 << 20) {
            out.push(match e.typ {
                1 | 7 => self.b[e.at + k] as i64,
                6 => self.b[e.at + k] as i8 as i64,
                3 => self.u16(e.at + 2 * k)? as i64,
                8 => self.u16(e.at + 2 * k)? as i16 as i64,
                4 | 13 => self.u32(e.at + 4 * k)? as i64,
                9 => self.u32(e.at + 4 * k)? as i32 as i64,
                _ => return bad("a tag of an unexpected type"),
            });
        }
        Ok(out)
    }

    /// The numbers of a tag, rationals included.
    pub(super) fn nums(&self, e: Entry) -> Result<Vec<f64>> {
        match e.typ {
            5 | 10 => {
                let mut out = Vec::with_capacity(e.count.min(1 << 16));
                for k in 0..e.count.min(1 << 16) {
                    let (n, d) = (self.u32(e.at + 8 * k)?, self.u32(e.at + 8 * k + 4)?);
                    let (n, d) = if e.typ == 10 {
                        (n as i32 as f64, d as i32 as f64)
                    } else {
                        (n as f64, d as f64)
                    };
                    out.push(if d == 0.0 { 0.0 } else { n / d });
                }
                Ok(out)
            }
            11 => Ok((0..e.count.min(1 << 16))
                .map(|k| f32::from_bits(self.u32(e.at + 4 * k).unwrap_or(0)) as f64)
                .collect()),
            12 => Ok((0..e.count.min(1 << 16))
                .map(|k| {
                    let lo = self.u32(e.at + 8 * k).unwrap_or(0) as u64;
                    let hi = self.u32(e.at + 8 * k + 4).unwrap_or(0) as u64;
                    let bits = if self.le {
                        hi << 32 | lo
                    } else {
                        lo << 32 | hi
                    };
                    f64::from_bits(bits)
                })
                .collect()),
            _ => Ok(self.ints(e)?.into_iter().map(|v| v as f64).collect()),
        }
    }
}

fn type_size(typ: u16) -> usize {
    match typ {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// Reading the mosaic

/// The sensor data as stored: `spp` samples per pixel (1 for a mosaic, 3 for
/// already-demosaiced "linear" DNGs), 16-bit.
pub(super) struct Plane {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) spp: usize,
    pub(super) data: Vec<u16>,
}

pub(super) struct Raw {
    pub(super) plane: Plane,
    pub(super) cfa: [u8; 4],
    /// An X-Trans sensor: its 6 x 6 cell of colors (0 red, 1 green, 2
    /// blue) from the mosaic's corner; `cfa` then only names the classes
    /// of the color fit. `None`: a 2 x 2 Bayer mosaic.
    pub(super) xtrans: Option<[[u8; 6]; 6]>,
    pub(super) black: [f64; 4],
    pub(super) white: f64,
    /// Rows, columns, in samples: the picture's part that is not margin.
    pub(super) crop: (usize, usize, usize, usize),
    /// The matrix from camera colors, white balanced, to linear sRGB.
    pub(super) to_srgb: [[f64; 3]; 3],
    /// Where each camera color may go in a pixel that has clipped: the
    /// level at which the weakest channel of a white balanced white clips
    /// (the camera's neutral over its largest), so highlights stay neutral.
    pub(super) clip: [f64; 3],
    pub(super) exposure: f64,
    pub(super) orientation: u16,
}

/// Opens a DNG as an sRGB picture.
pub fn decode_dng(bytes: &[u8]) -> Result<Image> {
    let raw = read_dng(bytes)?;
    Ok(develop(&raw))
}

pub(super) fn read_dng(bytes: &[u8]) -> Result<Raw> {
    let t = Tiff::new(bytes)?;
    let ifd0 = t.ifd(t.first_ifd)?;
    if ifd0.entry(T_DNG_VERSION).is_none() {
        return bad("not a DNG");
    }
    // The raw image is the full-resolution IFD of CFA or linear-raw
    // photometric interpretation, in the main IFD or one of its sub-IFDs.
    let mut candidates = vec![ifd0.entries.clone()];
    if let Some(s) = ifd0.entry(T_SUB_IFDS) {
        for off in t.ints(s)?.into_iter().take(16) {
            if let Ok(sub) = t.ifd(off as usize) {
                candidates.push(sub.entries);
            }
        }
    }
    let ifd = candidates
        .into_iter()
        .map(|entries| Ifd { entries })
        .find(|i| {
            let photometric = i
                .entry(T_PHOTOMETRIC)
                .and_then(|e| t.ints(e).ok())
                .and_then(|v| v.first().copied());
            let sub = i
                .entry(T_NEW_SUBFILE)
                .and_then(|e| t.ints(e).ok())
                .and_then(|v| v.first().copied())
                .unwrap_or(0);
            sub & 1 == 0
                && matches!(
                    photometric,
                    Some(p) if p as u32 == PHOTOMETRIC_CFA || p as u32 == PHOTOMETRIC_LINEAR_RAW
                )
        });
    let Some(ifd) = ifd else {
        return Err(Error::Unsupported(
            "this DNG has no mosaic or linear raw image".into(),
        ));
    };
    let get = |tag: u16| -> Option<Vec<f64>> {
        ifd.entry(tag)
            .or_else(|| ifd0.entry(tag))
            .and_then(|e| t.nums(e).ok())
    };
    let one = |tag: u16| get(tag).and_then(|v| v.first().copied());
    let w = one(T_WIDTH).unwrap_or(0.0) as usize;
    let h = one(T_LENGTH).unwrap_or(0.0) as usize;
    let spp = one(T_SAMPLES).unwrap_or(1.0) as usize;
    let bits = one(T_BITS).unwrap_or(16.0) as usize;
    let compression = one(T_COMPRESSION).unwrap_or(1.0) as u32;
    let photometric = one(T_PHOTOMETRIC).unwrap_or(0.0) as u32;
    if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|n| n > MAX_PIXELS) {
        return bad("the picture size is not usable");
    }
    if !(spp == 1 || (spp == 3 && photometric == PHOTOMETRIC_LINEAR_RAW)) {
        return Err(Error::Unsupported(format!(
            "a DNG with {spp} samples per pixel"
        )));
    }
    if !(2..=16).contains(&bits) {
        return Err(Error::Unsupported(format!(
            "a DNG with {bits} bits per sample"
        )));
    }
    let mut plane = read_plane(&t, &ifd, w, h, spp, bits, compression)?;
    // A linearization table (Apple's ProRAW, some cameras): the stored value
    // is an index into it, and the black and white levels are of what it gives.
    if let Some(e) = ifd
        .entry(T_LINEARIZATION_TABLE)
        .or_else(|| ifd0.entry(T_LINEARIZATION_TABLE))
        && let Ok(table) = t.ints(e)
        && table.len() >= 2
    {
        let last = table.len() - 1;
        for v in plane.data.iter_mut() {
            *v = table[(*v as usize).min(last)].clamp(0, 65535) as u16;
        }
    }

    // The color filter pattern: 2 x 2 only (every Bayer sensor).
    let mut cfa = [1u8; 4];
    if photometric == PHOTOMETRIC_CFA {
        let dim = get(T_CFA_DIM).unwrap_or_else(|| vec![2.0, 2.0]);
        if dim.len() != 2 || dim[0] != 2.0 || dim[1] != 2.0 {
            return Err(Error::Unsupported(
                "a DNG whose color filter is not a 2 by 2 pattern (X-Trans and other sensors)"
                    .into(),
            ));
        }
        let pat = ifd
            .entry(T_CFA_PATTERN)
            .and_then(|e| t.ints(e).ok())
            .unwrap_or_default();
        if pat.len() != 4 || pat.iter().any(|&c| !(0..=2).contains(&c)) {
            return bad("the color filter pattern");
        }
        for (k, c) in pat.iter().enumerate() {
            cfa[k] = *c as u8;
        }
    }

    let white = one(T_WHITE_LEVEL)
        .unwrap_or(((1u32 << bits) - 1) as f64)
        .max(1.0);
    let mut black = [0.0; 4];
    if let Some(b) = get(T_BLACK_LEVEL) {
        for (k, v) in black.iter_mut().enumerate() {
            *v = *b.get(if b.len() >= 4 { k } else { 0 }).unwrap_or(&0.0);
        }
    }
    if black.iter().any(|&b| b >= white) {
        return bad("the black level is above the white level");
    }

    // The picture area: the default crop if given, else the active area.
    let mut crop = (0, 0, h, w);
    if let Some(a) = get(T_ACTIVE_AREA)
        && a.len() == 4
        && a[2] > a[0]
        && a[3] > a[1]
        && a[2] as usize <= h
        && a[3] as usize <= w
    {
        crop = (a[0] as usize, a[1] as usize, a[2] as usize, a[3] as usize);
    }
    if let (Some(o), Some(s)) = (get(T_DEFAULT_CROP_ORIGIN), get(T_DEFAULT_CROP_SIZE))
        && o.len() == 2
        && s.len() == 2
        && s[0] >= 1.0
        && s[1] >= 1.0
    {
        let (x0, y0) = (
            crop.1 + o[0].max(0.0) as usize,
            crop.0 + o[1].max(0.0) as usize,
        );
        let (x1, y1) = (x0 + s[0] as usize, y0 + s[1] as usize);
        if x1 <= crop.3 && y1 <= crop.2 {
            crop = (y0, x0, y1, x1);
        }
    }

    // Camera colors to sRGB.
    let neutral = get(T_AS_SHOT_NEUTRAL)
        .filter(|n| n.len() == 3 && n.iter().all(|&v| v > 1e-4 && v.is_finite()))
        .unwrap_or_else(|| vec![1.0; 3]);
    let m3 = |v: Vec<f64>| -> Option<[[f64; 3]; 3]> {
        (v.len() == 9 && v.iter().all(|x| x.is_finite()))
            .then(|| [[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]])
    };
    let wb = [1.0 / neutral[0], 1.0 / neutral[1], 1.0 / neutral[2]];
    // Cameras give two calibrations, usually tungsten (1) and daylight (2);
    // most pictures are daylight, so the second is preferred.
    let to_srgb = if let Some(fm) = get(T_FORWARD_MATRIX_2)
        .or_else(|| get(T_FORWARD_MATRIX_1))
        .and_then(m3)
    {
        // White-balanced camera colors to XYZ (D50), then to sRGB.
        mul(XYZ_D50_TO_SRGB, mul(fm, diag(wb)))
    } else if let Some(cm) = get(T_COLOR_MATRIX_2)
        .or_else(|| get(T_COLOR_MATRIX_1))
        .and_then(m3)
        .and_then(inverse)
    {
        // XYZ to camera, inverted; then scale the rows so the camera's
        // neutral comes out neutral.
        let m = mul(XYZ_D50_TO_SRGB, cm);
        let white = apply(m, [neutral[0], neutral[1], neutral[2]]);
        let mut rows = m;
        for (r, w) in rows.iter_mut().zip(white) {
            if w.abs() > 1e-6 {
                for v in r.iter_mut() {
                    *v /= w;
                }
            }
        }
        rows
    } else {
        diag(wb)
    };
    let exposure = one(T_BASELINE_EXPOSURE).unwrap_or(0.0).clamp(-4.0, 4.0);
    let orientation = ifd0
        .entry(T_ORIENTATION)
        .and_then(|e| t.ints(e).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1) as u16;
    Ok(Raw {
        xtrans: None,
        plane,
        cfa,
        black,
        white,
        crop,
        to_srgb,
        clip: {
            let top = neutral.iter().cloned().fold(f64::MIN, f64::max);
            [neutral[0] / top, neutral[1] / top, neutral[2] / top]
        },
        exposure,
        orientation,
    })
}

fn read_plane(
    t: &Tiff,
    ifd: &Ifd,
    w: usize,
    h: usize,
    spp: usize,
    bits: usize,
    compression: u32,
) -> Result<Plane> {
    match compression {
        1 | 7 => {}
        // Lossy JPEG (Adobe's DNG Converter "lossy" option and some cameras).
        34892 => return Err(Error::NotYet(LOSSY_DNG)),
        // JPEG XL (newer phones' RAW).
        52546 => return Err(Error::NotYet(JXL_DNG)),
        _ => {
            return Err(Error::Unsupported(format!(
                "a DNG compressed with method {compression} (uncompressed and lossless JPEG are read)"
            )));
        }
    }
    let ints = |tag: u16| -> Vec<usize> {
        ifd.entry(tag)
            .and_then(|e| t.ints(e).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|&v| v >= 0)
            .map(|v| v as usize)
            .collect()
    };
    let first = |tag: u16| ints(tag).first().copied();
    let mut data = vec![0u16; w * h * spp];
    // Pieces: (offset, byte count, x0, y0, width, height) in pixels.
    let mut pieces = Vec::new();
    if let (Some(tw), Some(tl)) = (first(T_TILE_WIDTH), first(T_TILE_LENGTH)) {
        let (offs, lens) = (ints(T_TILE_OFFSETS), ints(T_TILE_BYTES));
        if tw == 0 || tl == 0 || offs.len() != lens.len() {
            return bad("the tile table");
        }
        let across = w.div_ceil(tw);
        if offs.len() < across * h.div_ceil(tl) {
            return bad("the tile table is short");
        }
        for (k, (&o, &n)) in offs.iter().zip(&lens).enumerate() {
            pieces.push((o, n, (k % across) * tw, (k / across) * tl, tw, tl));
        }
    } else {
        let (offs, lens) = (ints(T_STRIP_OFFSETS), ints(T_STRIP_BYTES));
        let rps = first(T_ROWS_PER_STRIP).unwrap_or(h).clamp(1, h);
        if offs.len() != lens.len() || offs.len() < h.div_ceil(rps) {
            return bad("the strip table");
        }
        for (k, (&o, &n)) in offs.iter().zip(&lens).enumerate() {
            pieces.push((o, n, 0, k * rps, w, rps.min(h.saturating_sub(k * rps))));
        }
    }
    for (off, len, x0, y0, pw, ph) in pieces {
        if y0 >= h || x0 >= w {
            continue;
        }
        let Some(src) = t.b.get(off..off.saturating_add(len).min(t.b.len())) else {
            return bad("a data block lies outside the file");
        };
        let samples = pw * ph * spp;
        let vals: Vec<u16> = if compression == 7 {
            let v = lossless_jpeg(src)?;
            if v.len() < samples {
                return bad("a lossless JPEG block is short");
            }
            v
        } else {
            unpack(src, bits, pw * spp, ph, t.le)?
        };
        // Copy the piece in, clipped to the picture.
        for y in 0..ph.min(h - y0) {
            let n = (pw.min(w - x0)) * spp;
            let from = y * pw * spp;
            let to = ((y0 + y) * w + x0) * spp;
            data[to..to + n].copy_from_slice(&vals[from..from + n]);
        }
    }
    Ok(Plane { w, h, spp, data })
}

/// Uncompressed samples of `bits` bits, most significant bit first, each row
/// starting on a byte (16-bit samples in the TIFF's byte order are the
/// common case).
pub(super) fn unpack(
    src: &[u8],
    bits: usize,
    per_row: usize,
    rows: usize,
    le: bool,
) -> Result<Vec<u16>> {
    let row_bytes = (per_row * bits).div_ceil(8);
    if src.len() < row_bytes * rows {
        return bad("an uncompressed block is short");
    }
    let mut out = Vec::with_capacity(per_row * rows);
    for r in 0..rows {
        let row = &src[r * row_bytes..(r + 1) * row_bytes];
        if bits == 16 {
            out.extend(row.chunks_exact(2).map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            }));
        } else if bits == 8 {
            out.extend(row.iter().map(|&b| b as u16));
        } else {
            let mut acc = 0u32;
            let mut have = 0usize;
            let mut it = row.iter();
            for _ in 0..per_row {
                while have < bits {
                    acc = acc << 8 | *it.next().unwrap_or(&0) as u32;
                    have += 8;
                }
                have -= bits;
                out.push(((acc >> have) & ((1 << bits) - 1)) as u16);
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Lossless JPEG (ITU T.81 Annex H), what DNG calls compression 7

pub(super) struct Huff {
    /// For code lengths 1..=16: the largest code of that length (or -1), the
    /// index of its first symbol, and the smallest code.
    pub(super) max: [i32; 17],
    pub(super) min: [i32; 17],
    pub(super) first: [usize; 17],
    pub(super) symbols: Vec<u8>,
}

impl Huff {
    pub(super) fn new(counts: &[u8], symbols: &[u8]) -> Result<Huff> {
        let mut h = Huff {
            max: [-1; 17],
            min: [0; 17],
            first: [0; 17],
            symbols: symbols.to_vec(),
        };
        let (mut code, mut k) = (0i32, 0usize);
        for len in 1..=16 {
            let n = counts[len - 1] as usize;
            h.first[len] = k;
            h.min[len] = code;
            if n > 0 {
                code += n as i32;
                k += n;
                h.max[len] = code - 1;
                if code > (1 << len) {
                    return bad("a Huffman table");
                }
            }
            code <<= 1;
        }
        if k > symbols.len() {
            return bad("a Huffman table is short");
        }
        Ok(h)
    }
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    acc: u32,
    have: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<u32> {
        if self.have == 0 {
            let b = *self
                .d
                .get(self.pos)
                .ok_or(())
                .or_else(|_| bad("cut short"))?;
            self.pos += 1;
            if b == 0xFF {
                // A stuffed zero follows a data 0xFF; anything else is a marker.
                match self.d.get(self.pos) {
                    Some(0) => self.pos += 1,
                    _ => return bad("a marker inside lossless JPEG data"),
                }
            }
            self.acc = b as u32;
            self.have = 8;
        }
        self.have -= 1;
        Ok((self.acc >> self.have) & 1)
    }

    fn bits(&mut self, n: u32) -> Result<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | self.bit()?;
        }
        Ok(v)
    }

    fn symbol(&mut self, h: &Huff) -> Result<u8> {
        let mut code = 0i32;
        for len in 1..=16 {
            code = code << 1 | self.bit()? as i32;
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

    /// Skips to the next byte and past a restart marker.
    fn restart(&mut self) -> Result<()> {
        self.have = 0;
        if self.d.get(self.pos) == Some(&0xFF)
            && self
                .d
                .get(self.pos + 1)
                .is_some_and(|m| (0xD0..=0xD7).contains(m))
        {
            self.pos += 2;
            Ok(())
        } else {
            bad("a restart marker is missing")
        }
    }
}

/// Decodes one lossless-JPEG frame to its samples, interleaved by component
/// as stored (row after row, `components` values per column).
fn lossless_jpeg(d: &[u8]) -> Result<Vec<u16>> {
    lossless_jpeg_frame(d).map(|(v, _)| v)
}

/// A lossless JPEG frame's (precision, lines, width, components).
pub(super) type FrameShape = (usize, usize, usize, usize);

/// The samples of a lossless JPEG and its (precision, lines, width,
/// components); the samples are rows of `width x components` values.
pub(super) fn lossless_jpeg_frame(d: &[u8]) -> Result<(Vec<u16>, FrameShape)> {
    let u16be = |o: usize| -> Result<usize> {
        match d.get(o..o + 2) {
            Some(s) => Ok((s[0] as usize) << 8 | s[1] as usize),
            None => bad("cut short"),
        }
    };
    if d.len() < 4 || d[0] != 0xFF || d[1] != 0xD8 {
        return bad("not a JPEG block");
    }
    let mut pos = 2;
    let mut tables: [Option<Huff>; 4] = [None, None, None, None];
    let (mut precision, mut lines, mut width, mut comps) = (0usize, 0usize, 0usize, 0usize);
    let mut restart = 0usize;
    loop {
        if d.get(pos) != Some(&0xFF) {
            return bad("a JPEG marker was expected");
        }
        let marker = *d.get(pos + 1).ok_or(()).or_else(|_| bad("cut short"))?;
        if marker == 0xFF {
            pos += 1;
            continue;
        }
        let len = u16be(pos + 2)?;
        let body = pos + 4;
        let end = pos + 2 + len;
        if len < 2 || end > d.len() {
            return bad("a JPEG segment is cut short");
        }
        match marker {
            0xC4 => {
                let mut p = body;
                while p + 17 <= end {
                    let (tc, th) = (d[p] >> 4, (d[p] & 15) as usize);
                    let counts = &d[p + 1..p + 17];
                    let n: usize = counts.iter().map(|&c| c as usize).sum();
                    if p + 17 + n > end || th > 3 || tc != 0 {
                        return bad("a Huffman table");
                    }
                    tables[th] = Some(Huff::new(counts, &d[p + 17..p + 17 + n])?);
                    p += 17 + n;
                }
            }
            0xC3 => {
                if len < 8 {
                    return bad("the frame header");
                }
                precision = d[body] as usize;
                lines = u16be(body + 1)?;
                width = u16be(body + 3)?;
                comps = d[body + 5] as usize;
                if !(2..=16).contains(&precision)
                    || lines == 0
                    || width == 0
                    || !(1..=4).contains(&comps)
                    || len < 8 + 3 * comps
                {
                    return bad("the frame header");
                }
                for c in 0..comps {
                    if d[body + 6 + 3 * c + 1] != 0x11 {
                        return Err(Error::Unsupported(
                            "a lossless JPEG with subsampled components".into(),
                        ));
                    }
                }
            }
            0xC0..=0xCF if marker != 0xC4 && marker != 0xC8 && marker != 0xCC => {
                return Err(Error::Unsupported(
                    "a DNG compressed with lossy or arithmetic-coded JPEG".into(),
                ));
            }
            0xDD => restart = u16be(body)?,
            0xDA => {
                if comps == 0 || len < 6 {
                    return bad("the scan comes before the frame");
                }
                let ns = d[body] as usize;
                if ns != comps || len < 6 + 2 * ns {
                    return Err(Error::Unsupported(
                        "a lossless JPEG in several scans".into(),
                    ));
                }
                let mut sel = Vec::new();
                for c in 0..ns {
                    let td = (d[body + 2 + 2 * c] >> 4) as usize;
                    sel.push(td.min(3));
                }
                let predictor = d[body + 1 + 2 * ns] as usize;
                let pt = (d[body + 3 + 2 * ns] & 15) as u32;
                if !(1..=7).contains(&predictor) || pt as usize >= precision {
                    return bad("the scan header");
                }
                if restart > 0 && !restart.is_multiple_of(width) {
                    return Err(Error::Unsupported(
                        "a lossless JPEG restarting inside a row".into(),
                    ));
                }
                let total = width
                    .checked_mul(lines)
                    .and_then(|n| n.checked_mul(comps))
                    .filter(|&n| n <= MAX_PIXELS)
                    .ok_or(())
                    .or_else(|_| bad("the frame size"))?;
                return scan(
                    &d[end..],
                    &tables,
                    &sel,
                    (precision, lines, width, comps),
                    (predictor, pt, restart),
                    total,
                )
                .map(|v| (v, (precision, lines, width, comps)));
            }
            0xD9 => return bad("no scan"),
            _ => {}
        }
        pos = end;
    }
}

fn scan(
    data: &[u8],
    tables: &[Option<Huff>; 4],
    sel: &[usize],
    (precision, lines, width, comps): (usize, usize, usize, usize),
    (predictor, pt, restart): (usize, u32, usize),
    total: usize,
) -> Result<Vec<u16>> {
    let mut out = vec![0u16; total];
    let mut r = Bits {
        d: data,
        pos: 0,
        acc: 0,
        have: 0,
    };
    let tab: Vec<&Huff> = sel
        .iter()
        .map(|&s| {
            tables[s]
                .as_ref()
                .ok_or(())
                .or_else(|_| bad("a Huffman table is missing"))
        })
        .collect::<Result<_>>()?;
    let start = 1i64 << (precision as u32 - pt - 1);
    // A restart (whole rows only) starts prediction over, as at the top.
    let mut top = 0usize;
    for y in 0..lines {
        if restart > 0 && y > 0 && (y * width) % restart == 0 {
            r.restart()?;
            top = y;
        }
        for x in 0..width {
            for c in 0..comps {
                let s = r.symbol(tab[c])? as u32;
                let diff: i64 = match s {
                    0 => 0,
                    16 => 32768,
                    1..=15 => {
                        let v = r.bits(s)? as i64;
                        if v < (1 << (s - 1)) {
                            v - ((1 << s) - 1)
                        } else {
                            v
                        }
                    }
                    _ => return bad("a difference category"),
                };
                let at = |xx: usize, yy: usize| out[(yy * width + xx) * comps + c] as i64;
                let pred = if y == top {
                    if x == 0 { start } else { at(x - 1, y) }
                } else if x == 0 {
                    at(x, y - 1)
                } else {
                    let (ra, rb, rc) = (at(x - 1, y), at(x, y - 1), at(x - 1, y - 1));
                    match predictor {
                        1 => ra,
                        2 => rb,
                        3 => rc,
                        4 => ra + rb - rc,
                        5 => ra + ((rb - rc) >> 1),
                        6 => rb + ((ra - rc) >> 1),
                        _ => (ra + rb) >> 1,
                    }
                };
                out[(y * width + x) * comps + c] = ((pred + diff) & 0xFFFF) as u16;
            }
        }
    }
    if pt > 0 {
        for v in &mut out {
            *v <<= pt;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// From the mosaic to a picture

pub(super) type M3 = [[f64; 3]; 3];

/// XYZ (D50) to linear sRGB (Bradford-adapted).
const XYZ_D50_TO_SRGB: M3 = [
    [3.1338561, -1.6168667, -0.4906146],
    [-0.9787684, 1.9161415, 0.0334540],
    [0.0719453, -0.2289914, 1.4052427],
];

fn mul(a: M3, b: M3) -> M3 {
    let mut m = [[0.0; 3]; 3];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

fn diag(d: [f64; 3]) -> M3 {
    [[d[0], 0.0, 0.0], [0.0, d[1], 0.0], [0.0, 0.0, d[2]]]
}

pub(super) fn apply(m: M3, v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

pub(super) fn inverse(m: M3) -> Option<M3> {
    let cof = [
        [
            m[1][1] * m[2][2] - m[1][2] * m[2][1],
            -(m[1][0] * m[2][2] - m[1][2] * m[2][0]),
            m[1][0] * m[2][1] - m[1][1] * m[2][0],
        ],
        [
            -(m[0][1] * m[2][2] - m[0][2] * m[2][1]),
            m[0][0] * m[2][2] - m[0][2] * m[2][0],
            -(m[0][0] * m[2][1] - m[0][1] * m[2][0]),
        ],
        [
            m[0][1] * m[1][2] - m[0][2] * m[1][1],
            -(m[0][0] * m[1][2] - m[0][2] * m[1][0]),
            m[0][0] * m[1][1] - m[0][1] * m[1][0],
        ],
    ];
    let det = m[0][0] * cof[0][0] + m[0][1] * cof[0][1] + m[0][2] * cof[0][2];
    if det.abs() < 1e-12 {
        return None;
    }
    let mut inv = [[0.0; 3]; 3];
    for (i, row) in inv.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = cof[j][i] / det;
        }
    }
    Some(inv)
}

fn srgb(v: f64) -> u8 {
    (srgb_f(v) * 255.0 + 0.5) as u8
}

/// The sRGB tone curve, linear 0..1 to encoded 0..1.
fn srgb_f(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// The developed picture, 8 bits per channel.
pub(super) fn develop(raw: &Raw) -> Image {
    let (w, h) = crop_size(raw);
    // sRGB tone values for linear 0..1 in 4096 steps.
    let lut: Vec<u8> = (0..4096).map(|i| srgb(i as f64 / 4095.0)).collect();
    let mut out = Image::new(w, h, [0, 0, 0]);
    linear_srgb(raw, |x, y, rgb| {
        out.set(
            x,
            y,
            rgb.map(|v| lut[(v.clamp(0.0, 1.0) * 4095.0 + 0.5) as usize]),
        );
    });
    orient(out, raw.orientation)
}

/// The developed picture at 16 bits per channel (#304): the sensor's 12 to
/// 16 bits reach the layer with the tone curve's stretch of the shadows
/// intact, as the picture and the fractions of a 16-bit layer (L-110).
pub(super) fn develop_deep(raw: &Raw) -> (Image, crate::depth::Deep) {
    let (w, h) = crop_size(raw);
    // The same curve in 65536 steps.
    let lut: Vec<u16> = (0..65536)
        .map(|i| (srgb_f(i as f64 / 65535.0) * 65535.0 + 0.5) as u16)
        .collect();
    let mut px = vec![[0u16; 3]; w * h];
    linear_srgb(raw, |x, y, rgb| {
        px[y * w + x] = rgb.map(|v| lut[(v.clamp(0.0, 1.0) * 65535.0 + 0.5) as usize]);
    });
    let (px, tw, th) = turned(&px, w, h, raw.orientation);
    crate::depth::Deep::from_u16(tw, th, &px)
}

fn crop_size(raw: &Raw) -> (usize, usize) {
    let (y0, x0, y1, x1) = raw.crop;
    (x1 - x0, y1 - y0)
}

/// Each pixel of the crop as linear sRGB (white balanced, clipped channels
/// held neutral, baseline exposure applied), to `f(x, y, rgb)`.
fn linear_srgb(raw: &Raw, mut f: impl FnMut(usize, usize, [f64; 3])) {
    let p = &raw.plane;
    let (y0, x0, y1, x1) = raw.crop;
    let (w, h) = (x1 - x0, y1 - y0);
    let gain = 2f64.powf(raw.exposure);
    let level = |x: usize, y: usize, s: usize| -> f64 {
        let v = p.data[(y * p.w + x) * p.spp + s] as f64;
        let b = raw.black[(y & 1) * 2 + (x & 1)];
        (v - b) / (raw.white - b)
    };
    // The mosaic as 0..1 sensor values (black level off), for the demosaic.
    let norm: Vec<f32> = if p.spp == 1 {
        let mut v = Vec::with_capacity(p.w * p.h);
        for y in 0..p.h {
            for x in 0..p.w {
                v.push(level(x, y, 0) as f32);
            }
        }
        v
    } else {
        Vec::new()
    };
    for y in 0..h {
        let sy = y + y0;
        for x in 0..w {
            let sx = x + x0;
            let cam = if p.spp == 3 {
                [level(sx, sy, 0), level(sx, sy, 1), level(sx, sy, 2)]
            } else if let Some(cell) = &raw.xtrans {
                xtrans_colors(&norm, p.w, p.h, cell, sx, sy).map(|v| v.max(0.0) as f64)
            } else {
                mhc(&norm, p.w, p.h, &raw.cfa, sx, sy).map(|v| v.max(0.0) as f64)
            };
            // A pixel with a clipped channel: the white balance would make
            // its other channels brighter than the clipped one, a magenta
            // (or green) cast on skies and lights. Its channels are held to
            // what a white at the clipped level would have, so it stays
            // neutral. Pixels with no clipped channel are untouched.
            let mut cam = cam;
            if cam.iter().cloned().fold(0.0, f64::max) >= 0.98 {
                for c in 0..3 {
                    cam[c] = cam[c].min(raw.clip[c]);
                }
            }
            let rgb = apply(raw.to_srgb, cam).map(|v| v * gain);
            f(x, y, rgb);
        }
    }
}

/// The three colors at (x, y) of a Bayer mosaic of 0..1 values, by the
/// Malvar-He-Cutler method: the missing colors are interpolated from the
/// pixel's own color too (a 5 x 5 filter), which keeps edges and fine detail
/// free of the colored fringes plain averaging of neighbors makes. Beyond the
/// picture's edge the mosaic is mirrored (which keeps the pattern).
fn mhc(norm: &[f32], w: usize, h: usize, cfa: &[u8; 4], x: usize, y: usize) -> [f32; 3] {
    let interior = x >= 2 && y >= 2 && x + 2 < w && y + 2 < h;
    let mirror = |v: i64, n: usize| -> usize {
        let n = n as i64;
        let v = if v < 0 { -v } else { v };
        let v = if v >= n { 2 * (n - 1) - v } else { v };
        v.clamp(0, n - 1) as usize
    };
    let p = |dx: i64, dy: i64| -> f32 {
        if interior {
            norm[(y as i64 + dy) as usize * w + (x as i64 + dx) as usize]
        } else {
            norm[mirror(y as i64 + dy, h) * w + mirror(x as i64 + dx, w)]
        }
    };
    let color = |xx: usize, yy: usize| cfa[(yy & 1) * 2 + (xx & 1)] as usize;
    let c0 = p(0, 0);
    let cross = p(-1, 0) + p(1, 0) + p(0, -1) + p(0, 1);
    let far_h = p(-2, 0) + p(2, 0);
    let far_v = p(0, -2) + p(0, 2);
    let diag = p(-1, -1) + p(1, -1) + p(-1, 1) + p(1, 1);
    let here = color(x, y);
    let mut out = [0.0f32; 3];
    out[here] = c0;
    if here == 1 {
        // Green: red and blue come from the neighbors along the row and the
        // column; the color on the left and right is `side`.
        let side = color(x + 1, y);
        let along_row = (4.0 * (p(-1, 0) + p(1, 0)) + 5.0 * c0 + 0.5 * far_v - diag - far_h) / 8.0;
        let along_col = (4.0 * (p(0, -1) + p(0, 1)) + 5.0 * c0 + 0.5 * far_h - diag - far_v) / 8.0;
        out[side] = along_row;
        out[2 - side] = along_col;
    } else {
        // Red or blue: green from the cross, the other of red and blue from
        // the diagonals.
        out[1] = (4.0 * c0 + 2.0 * cross - far_h - far_v) / 8.0;
        out[2 - here] = (6.0 * c0 + 2.0 * diag - 1.5 * (far_h + far_v)) / 8.0;
    }
    out
}

/// The three colors at (x, y) of an X-Trans mosaic of 0..1 values, whose
/// `cell` (6 x 6, from the mosaic's corner) says each sample's color: the
/// pixel's own color as is, each other color the mean of its samples among
/// the 8 neighbors (every 3 x 3 of the cell holds all three colors; a
/// cell that does not reaches 2 further). Beyond the picture's edge the
/// mosaic is mirrored, each sample keeping its own color.
fn xtrans_colors(
    norm: &[f32],
    w: usize,
    h: usize,
    cell: &[[u8; 6]; 6],
    x: usize,
    y: usize,
) -> [f32; 3] {
    let mirror = |v: i64, n: usize| -> usize {
        let n = n as i64;
        let v = if v < 0 { -v } else { v };
        let v = if v >= n { 2 * (n - 1) - v } else { v };
        v.clamp(0, n - 1) as usize
    };
    let here = cell[y % 6][x % 6] as usize;
    let mut out = [0f32; 3];
    out[here] = norm[y * w + x];
    let mut done = 1 << here;
    for reach in [1i64, 2] {
        let (mut sum, mut n) = ([0f32; 3], [0f32; 3]);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (xx, yy) = (mirror(x as i64 + dx, w), mirror(y as i64 + dy, h));
                let c = cell[yy % 6][xx % 6] as usize;
                sum[c] += norm[yy * w + xx];
                n[c] += 1.0;
            }
        }
        for c in 0..3 {
            if done & (1 << c) == 0 && n[c] > 0.0 {
                out[c] = sum[c] / n[c];
                done |= 1 << c;
            }
        }
        if done == 7 {
            break;
        }
    }
    out
}

/// Turns the picture upright by the TIFF orientation (1 to 8).
fn orient(img: Image, o: u16) -> Image {
    let (px, w, h) = turned(&img.px, img.w, img.h, o);
    let mut out = Image::new(w, h, [0, 0, 0]);
    out.px = px;
    out
}

/// The samples of a `w` x `h` picture turned upright by the EXIF
/// orientation `o`, with the upright size.
fn turned<T: Copy + Default>(px: &[T], w: usize, h: usize, o: u16) -> (Vec<T>, usize, usize) {
    if !(2..=8).contains(&o) {
        return (px.to_vec(), w, h);
    }
    let swap = o >= 5;
    let (nw, nh) = if swap { (h, w) } else { (w, h) };
    let mut out = vec![T::default(); nw * nh];
    for y in 0..h {
        for x in 0..w {
            // Where the pixel goes in the upright picture.
            let (tx, ty) = match o {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (h - 1 - y, x),
                7 => (h - 1 - y, w - 1 - x),
                _ => (y, w - 1 - x),
            };
            out[ty * nw + tx] = px[y * w + x];
        }
    }
    (out, nw, nh)
}

#[cfg(test)]
pub(super) mod tests {
    /// Real files (public-domain samples from raw.pixls.us): with
    /// PIXTORIUM_RAW_SAMPLES set to a folder of files with one of `exts` and
    /// PIXTORIUM_RAW_OUT to an empty one, writes what `read` made of each
    /// (the mosaic, the numbers, the picture) for a comparison with a
    /// reference decoder.
    pub(in crate::formats) fn dump_real_files(exts: &[&str], read: fn(&[u8]) -> Result<Raw>) {
        let (Some(dir), Some(out)) = (
            std::env::var_os("PIXTORIUM_RAW_SAMPLES"),
            std::env::var_os("PIXTORIUM_RAW_OUT"),
        ) else {
            return;
        };
        let mut paths: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| exts.iter().any(|e| x.eq_ignore_ascii_case(e)))
            })
            .collect();
        paths.sort();
        for p in paths {
            let stem = p.file_stem().unwrap().to_string_lossy().to_string();
            let bytes = std::fs::read(&p).unwrap();
            let t = std::time::Instant::now();
            let raw = match read(&bytes) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("{stem}: ERROR {e}");
                    continue;
                }
            };
            let out = std::path::Path::new(&out);
            let mosaic: Vec<u8> = raw
                .plane
                .data
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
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
            let img = develop(&raw);
            eprintln!("{stem}: {} x {} in {:?}", img.w, img.h, t.elapsed());
            std::fs::write(
                out.join(format!("{stem}.png")),
                super::super::encode(&img, super::super::Format::Png).unwrap(),
            )
            .unwrap();
        }
    }

    use super::*;

    fn le16(v: u16) -> Vec<u8> {
        v.to_le_bytes().to_vec()
    }
    fn le32(v: u32) -> Vec<u8> {
        v.to_le_bytes().to_vec()
    }
    fn rationals(v: &[(u32, u32)]) -> Vec<u8> {
        v.iter()
            .flat_map(|&(n, d)| [le32(n), le32(d)].concat())
            .collect()
    }

    /// A little-endian DNG with one strip: `data` is the strip as stored.
    struct Spec {
        w: usize,
        h: usize,
        bits: u16,
        comp: u16,
        data: Vec<u8>,
        extra: Vec<(u16, u16, Vec<u8>)>,
    }

    impl Spec {
        fn new(w: usize, h: usize, data: Vec<u8>) -> Spec {
            Spec {
                w,
                h,
                bits: 16,
                comp: 1,
                data,
                extra: Vec::new(),
            }
        }
        fn with(mut self, tag: u16, typ: u16, v: Vec<u8>) -> Spec {
            self.extra.retain(|e| e.0 != tag);
            self.extra.push((tag, typ, v));
            self
        }
        fn build(&self) -> Vec<u8> {
            let mut e: Vec<(u16, u16, Vec<u8>)> = vec![
                (254, 4, le32(0)),
                (256, 4, le32(self.w as u32)),
                (257, 4, le32(self.h as u32)),
                (258, 3, le16(self.bits)),
                (259, 3, le16(self.comp)),
                (262, 3, le16(32803)),
                (273, 4, le32(0)),
                (277, 3, le16(1)),
                (278, 4, le32(self.h as u32)),
                (279, 4, le32(self.data.len() as u32)),
                (33421, 3, [le16(2), le16(2)].concat()),
                (33422, 1, vec![0, 1, 1, 2]),
                (50706, 1, vec![1, 4, 0, 0]),
                (50717, 3, le16(4000)),
            ];
            for x in &self.extra {
                e.retain(|k| k.0 != x.0);
                if x.1 != 0 {
                    // A type of 0 removes the tag.
                    e.push(x.clone());
                }
            }
            e.sort_by_key(|k| k.0);
            let size = |t: u16| match t {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 | 13 => 4,
                _ => 8,
            };
            let ifd_len = 2 + 12 * e.len() + 4;
            let extras: usize = e
                .iter()
                .map(|k| {
                    if k.2.len() > 4 {
                        k.2.len().next_multiple_of(2)
                    } else {
                        0
                    }
                })
                .sum();
            let data_off = 8 + ifd_len + extras;
            let mut out = b"II*\0".to_vec();
            out.extend(le32(8));
            out.extend(le16(e.len() as u16));
            let mut tail = Vec::new();
            for (tag, typ, v) in &e {
                out.extend(le16(*tag));
                out.extend(le16(*typ));
                out.extend(le32((v.len() / size(*typ)) as u32));
                let v = if *tag == 273 {
                    le32(data_off as u32)
                } else if *tag == 324 {
                    // Tile offsets are given from the start of the data.
                    v.chunks(4)
                        .flat_map(|c| {
                            le32(u32::from_le_bytes([c[0], c[1], c[2], c[3]]) + data_off as u32)
                        })
                        .collect()
                } else {
                    v.clone()
                };
                if v.len() <= 4 {
                    let mut p = v.clone();
                    p.resize(4, 0);
                    out.extend(p);
                } else {
                    out.extend(le32((8 + ifd_len + tail.len()) as u32));
                    tail.extend(&v);
                    if v.len() % 2 == 1 {
                        tail.push(0);
                    }
                }
            }
            out.extend(le32(0));
            out.extend(tail);
            out.extend(&self.data);
            out
        }
    }

    /// An RGGB mosaic of a flat scene whose camera colors are `rgb`.
    fn flat(w: usize, h: usize, rgb: [u16; 3]) -> Vec<u16> {
        let cfa = [0usize, 1, 1, 2];
        (0..w * h)
            .map(|i| rgb[cfa[((i / w) & 1) * 2 + ((i % w) & 1)]])
            .collect()
    }
    fn words(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    fn near(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 1)
    }

    /// F-6: a flat gray mosaic with no matrices opens as flat gray at the
    /// sRGB value of half scale, at the picture's size.
    #[test]
    fn a_flat_mosaic_opens_as_flat_gray() {
        let dng = Spec::new(8, 6, words(&flat(8, 6, [2000, 2000, 2000]))).build();
        assert!(is_dng(&dng));
        let img = decode_dng(&dng).unwrap();
        assert_eq!((img.w, img.h), (8, 6));
        for y in 0..6 {
            for x in 0..8 {
                assert!(
                    near(img.get(x, y), [188; 3]),
                    "{x},{y}: {:?}",
                    img.get(x, y)
                );
            }
        }
    }

    /// The black level comes off and the camera's neutral is made neutral:
    /// a scene that is red 1000, green 2000, blue 500 over a black level of
    /// 100 with the neutral (1/2, 1, 1/4) is gray all over.
    #[test]
    fn black_level_and_white_balance_are_applied() {
        let m: Vec<u16> = flat(8, 8, [1100, 2100, 600]);
        let neutral = rationals(&[(1, 2), (1, 1), (1, 4)]);
        let dng = Spec::new(8, 8, words(&m))
            .with(50714, 3, le16(100))
            .with(50728, 5, neutral)
            .build();
        let img = decode_dng(&dng).unwrap();
        // (2100 - 100) / (4000 - 100) = 0.513 linear.
        let g = img.get(4, 4);
        assert!(
            g[0].abs_diff(g[1]) <= 1 && g[1].abs_diff(g[2]) <= 1,
            "{g:?}"
        );
        assert!(g[1].abs_diff(190) <= 2, "{g:?}");
        // The edges are as even as the middle (the average uses what is there).
        assert!(near(img.get(0, 0), g) && near(img.get(7, 7), g));
    }

    /// Uncompressed 12-bit samples are packed, most significant bit first,
    /// and read back the same as 16-bit ones.
    #[test]
    fn packed_twelve_bit_samples_are_read() {
        let samples = flat(8, 4, [3000, 1500, 750]);
        let mut packed = Vec::new();
        for row in samples.chunks(8) {
            let mut acc = 0u32;
            let mut have = 0;
            for &v in row {
                acc = acc << 12 | v as u32;
                have += 12;
                while have >= 8 {
                    have -= 8;
                    packed.push((acc >> have) as u8);
                }
            }
            if have > 0 {
                packed.push((acc << (8 - have)) as u8);
            }
        }
        let a = Spec {
            bits: 12,
            ..Spec::new(8, 4, packed)
        }
        .build();
        let b = Spec::new(8, 4, words(&samples)).build();
        assert_eq!(decode_dng(&a).unwrap().px, decode_dng(&b).unwrap().px);
    }
    /// A plain 16-bit DNG of a smooth mosaic, `w` x `h` (both even), with
    /// the EXIF orientation `o`: for tests elsewhere.
    pub(crate) fn sample_dng(w: usize, h: usize, o: u16) -> Vec<u8> {
        let data: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let v = 300 + (x * 3000 / w) + (y * 600 / h);
                (v as u16).to_le_bytes()
            })
            .collect();
        Spec::new(w, h, data).with(274, 3, le16(o)).build()
    }

    /// #304: the 16-bit picture agrees with the 8-bit one and carries more
    /// than its top 8 bits; it is turned upright the same way.
    #[test]
    fn sixteen_bits_follow_the_eight_with_more_between() {
        let raw = read_dng(&sample_dng(40, 30, 1)).unwrap();
        let lo = develop(&raw);
        let (img, deep) = develop_deep(&raw);
        assert_eq!((img.w, img.h), (lo.w, lo.h));
        let hi = deep.to_u16(&img);
        let mut fine = 0;
        for (i, p) in hi.iter().enumerate() {
            let q = lo.px[i];
            for c in 0..3 {
                let top = (p[c] >> 8) as i32;
                assert!((top - q[c] as i32).abs() <= 1, "at {i}: {p:?} vs {q:?}");
                if p[c] % 257 != 0 {
                    fine += 1;
                }
            }
        }
        assert!(fine > hi.len(), "only whole 8-bit values: {fine}");
        let raw = read_dng(&sample_dng(40, 30, 6)).unwrap();
        let (img, deep) = develop_deep(&raw);
        assert_eq!((img.w, img.h), (30, 40));
        let turned = deep.to_u16(&img);
        // The top-left source pixel lands top-right, as for 8 bits.
        assert_eq!(turned[29], hi[0]);
    }

    /// The crop and the orientation: the default crop is taken out, and an
    /// orientation of 6 turns the picture a quarter turn.
    #[test]
    fn crop_and_orientation_are_applied() {
        let m = words(&flat(8, 6, [2000, 2000, 2000]));
        let dng = Spec::new(8, 6, m.clone())
            .with(50719, 5, rationals(&[(2, 1), (1, 1)]))
            .with(50720, 5, rationals(&[(4, 1), (3, 1)]))
            .build();
        let img = decode_dng(&dng).unwrap();
        assert_eq!((img.w, img.h), (4, 3));
        let turned = Spec::new(8, 6, m).with(274, 3, le16(6)).build();
        let img = decode_dng(&turned).unwrap();
        assert_eq!((img.w, img.h), (6, 8));
        // All eight orientations keep every pixel exactly once.
        let mut src = Image::new(3, 2, [0, 0, 0]);
        for y in 0..2 {
            for x in 0..3 {
                src.set(x, y, [(y * 3 + x) as u8, 0, 0]);
            }
        }
        for o in 1..=8 {
            let r = orient(src.clone(), o);
            let mut seen: Vec<u8> = r.px.iter().map(|p| p[0]).collect();
            seen.sort();
            assert_eq!(seen, [0, 1, 2, 3, 4, 5], "orientation {o}");
            assert_eq!(r.w * r.h, 6);
        }
        let r = orient(src, 6);
        assert_eq!((r.w, r.h), (2, 3));
        assert_eq!(
            r.get(1, 0)[0],
            0,
            "the top-left pixel goes to the top-right"
        );
    }

    /// Writes `samples` (`comps` per column, `width` columns) as a lossless
    /// JPEG with one fixed 5-bit Huffman table, any predictor.
    pub(in crate::formats) fn encode_ljpeg(
        samples: &[u16],
        width: usize,
        comps: usize,
        precision: u8,
        predictor: u8,
    ) -> Vec<u8> {
        let lines = samples.len() / (width * comps);
        let mut out = vec![0xFF, 0xD8];
        // DHT: 17 symbols (the categories 0 to 16) all of length 5.
        out.extend([0xFF, 0xC4, 0, 2 + 17 + 17, 0x00]);
        let mut counts = [0u8; 16];
        counts[4] = 17;
        out.extend(counts);
        out.extend(0..=16u8);
        out.extend([0xFF, 0xC3, 0, 8 + 3 * comps as u8, precision]);
        out.extend((lines as u16).to_be_bytes());
        out.extend((width as u16).to_be_bytes());
        out.push(comps as u8);
        for c in 0..comps {
            out.extend([c as u8 + 1, 0x11, 0]);
        }
        out.extend([0xFF, 0xDA, 0, 6 + 2 * comps as u8, comps as u8]);
        for c in 0..comps {
            out.extend([c as u8 + 1, 0x00]);
        }
        out.extend([predictor, 0, 0]);
        let mut st = (0u32, 0u32);
        let put = |out: &mut Vec<u8>, st: &mut (u32, u32), v: u32, n: u32| {
            for k in (0..n).rev() {
                st.0 = st.0 << 1 | (v >> k) & 1;
                st.1 += 1;
                if st.1 == 8 {
                    out.push(st.0 as u8);
                    if st.0 as u8 == 0xFF {
                        out.push(0);
                    }
                    st.0 = 0;
                    st.1 = 0;
                }
            }
        };
        let at = |x: usize, y: usize, c: usize| samples[(y * width + x) * comps + c] as i64;
        for y in 0..lines {
            for x in 0..width {
                for c in 0..comps {
                    let pred = if y == 0 && x == 0 {
                        1i64 << (precision - 1)
                    } else if y == 0 {
                        at(x - 1, y, c)
                    } else if x == 0 {
                        at(x, y - 1, c)
                    } else {
                        let (ra, rb, rc) = (at(x - 1, y, c), at(x, y - 1, c), at(x - 1, y - 1, c));
                        match predictor {
                            1 => ra,
                            2 => rb,
                            3 => rc,
                            4 => ra + rb - rc,
                            5 => ra + ((rb - rc) >> 1),
                            6 => rb + ((ra - rc) >> 1),
                            _ => (ra + rb) >> 1,
                        }
                    };
                    let mut diff = (at(x, y, c) - pred) & 0xFFFF;
                    if diff >= 32768 {
                        diff -= 65536;
                    }
                    if diff == -32768 {
                        put(&mut out, &mut st, 16, 5);
                        continue;
                    }
                    let mag = diff.unsigned_abs() as u32;
                    let s = 32 - mag.leading_zeros();
                    put(&mut out, &mut st, s, 5);
                    if s > 0 {
                        let bits = if diff < 0 {
                            (diff + (1 << s) - 1) as u32
                        } else {
                            diff as u32
                        };
                        put(&mut out, &mut st, bits, s);
                    }
                }
            }
        }
        if st.1 > 0 {
            let pad = 8 - st.1;
            put(&mut out, &mut st, (1 << pad) - 1, pad);
        }
        out.extend([0xFF, 0xD9]);
        out
    }

    /// Lossless JPEG gives back exactly what went in, for every predictor,
    /// one to four components, and byte-stuffed 0xFF in the data.
    #[test]
    fn lossless_jpeg_round_trips_every_predictor() {
        let mut seed = 12345u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as u16
        };
        for comps in 1..=4 {
            for predictor in 1..=7u8 {
                let (w, h) = (9, 5);
                let mut v: Vec<u16> = (0..w * h * comps).map(|_| next() & 0x0FFF).collect();
                // Make it smooth in places and push extremes in others.
                for k in 0..v.len() / 3 {
                    v[k] = 2000 + (k as u16 % 7);
                }
                v[5] = 0;
                v[6] = 0x0FFF;
                let enc = encode_ljpeg(&v, w, comps, 12, predictor);
                assert_eq!(
                    lossless_jpeg(&enc).unwrap(),
                    v,
                    "{comps} components, predictor {predictor}"
                );
            }
        }
        // 16-bit precision with the biggest steps (category 16).
        let v: Vec<u16> = vec![0, 65535, 0, 65535, 32768, 0, 1, 65534];
        let enc = encode_ljpeg(&v, 4, 1, 16, 1);
        assert_eq!(lossless_jpeg(&enc).unwrap(), v);
    }

    /// A DNG compressed with lossless JPEG opens as the uncompressed one.
    #[test]
    fn a_lossless_jpeg_dng_matches_the_uncompressed_one() {
        let m = flat(16, 8, [3000, 1800, 900]);
        // Two components per column, the way cameras store a mosaic.
        let comp = Spec {
            comp: 7,
            bits: 14,
            ..Spec::new(16, 8, encode_ljpeg(&m, 8, 2, 14, 1))
        }
        .build();
        let plain = Spec::new(16, 8, words(&m)).build();
        assert_eq!(
            decode_dng(&comp).unwrap().px,
            decode_dng(&plain).unwrap().px
        );
    }

    /// The camera matrices turn the camera's colors into sRGB: for a scene
    /// that is the camera's own neutral, both the forward matrix and the
    /// color matrix come out gray, and the same gray.
    #[test]
    fn matrices_keep_the_neutral_neutral() {
        // A camera whose primaries are XYZ and whose neutral is the D50 white.
        let d50 = rationals(&[(9642, 10000), (1, 1), (8249, 10000)]);
        let scene = flat(8, 8, [1928, 2000, 1650]);
        let id = rationals(&[
            (1, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (1, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (1, 1),
        ]);
        let fm = rationals(&[
            (9642, 10000),
            (0, 1),
            (0, 1),
            (0, 1),
            (1, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (8249, 10000),
        ]);
        let a = Spec::new(8, 8, words(&scene))
            .with(50964, 5, fm)
            .with(50728, 5, d50.clone())
            .build();
        let b = Spec::new(8, 8, words(&scene))
            .with(50722, 10, id)
            .with(50728, 5, d50)
            .build();
        for dng in [a, b] {
            let g = decode_dng(&dng).unwrap().get(3, 3);
            assert!(near2(g, [188; 3]), "{g:?}");
        }
    }

    /// With two calibrations the second (daylight) is used: a wrong first
    /// matrix next to a right second one still gives gray.
    #[test]
    fn the_second_calibration_is_preferred() {
        let d50 = rationals(&[(9642, 10000), (1, 1), (8249, 10000)]);
        let scene = flat(8, 8, [1928, 2000, 1650]);
        let good = rationals(&[
            (9642, 10000),
            (0, 1),
            (0, 1),
            (0, 1),
            (1, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (8249, 10000),
        ]);
        let wrong = rationals(&[
            (2, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (1, 2),
            (0, 1),
            (0, 1),
            (0, 1),
            (1, 1),
        ]);
        let dng = Spec::new(8, 8, words(&scene))
            .with(50964, 5, wrong)
            .with(50965, 5, good)
            .with(50728, 5, d50)
            .build();
        let g = decode_dng(&dng).unwrap().get(3, 3);
        assert!(near2(g, [188; 3]), "{g:?}");
    }

    fn near2(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 3)
    }

    /// Tiled data (with partial tiles at the right and bottom) gives the same
    /// picture as the same mosaic in one strip.
    #[test]
    fn tiles_match_a_single_strip() {
        let (w, h, t) = (10usize, 6usize, 4usize);
        let m: Vec<u16> = (0..w * h)
            .map(|i| 1000 + 250 * ((i % w) / 2) as u16 + 20 * ((i / w) / 2) as u16)
            .collect();
        let mut tiles = Vec::new();
        for ty in 0..h.div_ceil(t) {
            for tx in 0..w.div_ceil(t) {
                for y in 0..t {
                    for x in 0..t {
                        let (sx, sy) = (tx * t + x, ty * t + y);
                        // Outside the picture a tile is padded.
                        let v = if sx < w && sy < h { m[sy * w + sx] } else { 0 };
                        tiles.extend(v.to_le_bytes());
                    }
                }
            }
        }
        let n = w.div_ceil(t) * h.div_ceil(t);
        let offsets: Vec<u8> = (0..n).flat_map(|k| le32((k * t * t * 2) as u32)).collect();
        let counts: Vec<u8> = (0..n).flat_map(|_| le32((t * t * 2) as u32)).collect();
        let tiled = Spec::new(w, h, tiles)
            .with(322, 4, le32(t as u32))
            .with(323, 4, le32(t as u32))
            .with(324, 4, offsets)
            .with(325, 4, counts)
            .with(273, 0, vec![])
            .with(278, 0, vec![])
            .with(279, 0, vec![])
            .build();
        let strip = Spec::new(w, h, words(&m)).build();
        let a = decode_dng(&tiled).unwrap();
        assert_eq!((a.w, a.h), (w, h));
        assert_eq!(a.px, decode_dng(&strip).unwrap().px);
    }

    /// A linear-raw DNG (three samples per pixel, no mosaic) opens without
    /// demosaicing.
    #[test]
    fn linear_raw_dngs_open() {
        let (w, h) = (6usize, 4usize);
        let data = words(&vec![2000u16; w * h * 3]);
        let dng = Spec::new(w, h, data)
            .with(262, 3, le16(34892))
            .with(277, 3, le16(3))
            .with(258, 3, [le16(16), le16(16), le16(16)].concat())
            .with(33421, 0, vec![])
            .with(33422, 0, vec![])
            .build();
        assert!(is_dng(&dng));
        let img = decode_dng(&dng).unwrap();
        assert_eq!((img.w, img.h), (w, h));
        assert!(img.px.iter().all(|&p| near(p, [188; 3])), "{:?}", img.px[0]);
        // Each channel keeps its own value (no averaging across colors).
        let mut rgb = Vec::new();
        for _ in 0..w * h {
            rgb.extend([1000u16, 2000, 3000]);
        }
        let dng = Spec::new(w, h, words(&rgb))
            .with(262, 3, le16(34892))
            .with(277, 3, le16(3))
            .with(258, 3, [le16(16), le16(16), le16(16)].concat())
            .build();
        let p = decode_dng(&dng).unwrap().get(2, 2);
        assert!(p[0] < p[1] && p[1] < p[2], "{p:?}");
    }

    /// Appends a TIFF directory (and its out-of-line values) to `f`, returns
    /// where it starts.
    fn append_ifd(f: &mut Vec<u8>, mut entries: Vec<(u16, u16, Vec<u8>)>) -> usize {
        let size = |t: u16| match t {
            1 | 7 => 1,
            3 => 2,
            4 => 4,
            _ => 8,
        };
        if f.len() % 2 == 1 {
            f.push(0);
        }
        entries.sort_by_key(|e| e.0);
        let at = f.len();
        let n = entries.len();
        let ifd_len = 2 + 12 * n + 4;
        let mut ifd = le16(n as u16);
        let mut tail = Vec::new();
        for (tag, typ, v) in entries {
            ifd.extend(le16(tag));
            ifd.extend(le16(typ));
            ifd.extend(le32((v.len() / size(typ)) as u32));
            if v.len() <= 4 {
                let mut p = v;
                p.resize(4, 0);
                ifd.extend(p);
            } else {
                ifd.extend(le32((at + ifd_len + tail.len()) as u32));
                tail.extend(&v);
                if v.len() % 2 == 1 {
                    tail.push(0);
                }
            }
        }
        ifd.extend(le32(0));
        f.extend(ifd);
        f.extend(tail);
        at
    }

    /// The layout real DNGs have: the first directory is a small RGB
    /// preview and the DNG color tags, and the mosaic is in a sub-directory
    /// it points to. The raw image is found there, the preview is not
    /// mistaken for it, and the color tags come from the first directory.
    #[test]
    fn a_dng_with_its_mosaic_in_a_sub_directory_opens() {
        // The mosaic's own directory (black level there), as the file's
        // first directory at offset 8; it becomes the sub-directory.
        let m = flat(8, 8, [1100, 2100, 600]);
        let mut f = Spec::new(8, 8, words(&m))
            .with(50714, 3, le16(100))
            .with(50706, 0, vec![])
            .build();
        let sub = 8u32;
        // A 2 x 2 RGB preview strip, then the new first directory.
        if f.len() % 2 == 1 {
            f.push(0);
        }
        let preview_at = f.len() as u32;
        f.extend([200u8; 12]);
        let first = append_ifd(
            &mut f,
            vec![
                (254, 4, le32(1)),
                (256, 4, le32(2)),
                (257, 4, le32(2)),
                (258, 3, [le16(8), le16(8), le16(8)].concat()),
                (259, 3, le16(1)),
                (262, 3, le16(2)),
                (273, 4, le32(preview_at)),
                (277, 3, le16(3)),
                (278, 4, le32(2)),
                (279, 4, le32(12)),
                (330, 4, le32(sub)),
                (50706, 1, vec![1, 4, 0, 0]),
                (50728, 5, rationals(&[(1, 2), (1, 1), (1, 4)])),
            ],
        );
        f[4..8].copy_from_slice(&le32(first as u32));
        assert!(is_dng(&f));
        let img = decode_dng(&f).unwrap();
        assert_eq!((img.w, img.h), (8, 8), "the mosaic, not the 2 x 2 preview");
        // The camera's neutral from the first directory makes it gray.
        let g = img.get(4, 4);
        assert!(
            g[0].abs_diff(g[1]) <= 1 && g[1].abs_diff(g[2]) <= 1,
            "{g:?}"
        );
        assert!(g[1].abs_diff(190) <= 2, "{g:?}");
    }

    /// A picture to test the demosaic with: smooth in red, green and blue
    /// differently, so a swapped or misplaced color shows.
    fn ramps(x: usize, y: usize) -> [f32; 3] {
        [
            0.15 + 0.012 * x as f32,
            0.25 + 0.010 * y as f32,
            0.60 - 0.006 * x as f32 + 0.004 * y as f32,
        ]
    }

    /// The mosaic of `scene` in each of the four Bayer layouts.
    fn mosaic_of(
        scene: &dyn Fn(usize, usize) -> [f32; 3],
        w: usize,
        h: usize,
        cfa: [u8; 4],
    ) -> Vec<f32> {
        (0..w * h)
            .map(|i| scene(i % w, i / w)[cfa[((i / w) & 1) * 2 + ((i % w) & 1)] as usize])
            .collect()
    }

    const LAYOUTS: [[u8; 4]; 4] = [[0, 1, 1, 2], [1, 0, 2, 1], [1, 2, 0, 1], [2, 1, 1, 0]];

    /// The reference the new method replaced: the average of the same-color
    /// samples in the 3 x 3.
    fn bilinear(norm: &[f32], w: usize, h: usize, cfa: &[u8; 4], x: usize, y: usize) -> [f32; 3] {
        let mut sum = [0.0f32; 3];
        let mut n = [0u32; 3];
        for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let c = cfa[(yy & 1) * 2 + (xx & 1)] as usize;
                sum[c] += norm[yy * w + xx];
                n[c] += 1;
            }
        }
        [0, 1, 2].map(|c| if n[c] > 0 { sum[c] / n[c] as f32 } else { 0.0 })
    }

    /// Malvar-He-Cutler gives a smooth (linear) picture back exactly, whichever
    /// of the four layouts the sensor has: the colors are in the right places.
    #[test]
    fn the_demosaic_returns_smooth_pictures_in_every_layout() {
        let (w, h) = (24, 20);
        for cfa in LAYOUTS {
            let m = mosaic_of(&ramps, w, h, cfa);
            for y in 3..h - 3 {
                for x in 3..w - 3 {
                    let got = mhc(&m, w, h, &cfa, x, y);
                    let want = ramps(x, y);
                    for c in 0..3 {
                        assert!(
                            (got[c] - want[c]).abs() < 1e-4,
                            "layout {cfa:?} at {x},{y} color {c}: {} vs {}",
                            got[c],
                            want[c]
                        );
                    }
                }
            }
        }
    }

    /// At the picture's edges (mirrored) it stays close, and on a sharp gray
    /// edge it makes less color fringe than averaging neighbors did.
    #[test]
    fn the_demosaic_is_better_at_edges_and_safe_at_the_border() {
        let (w, h) = (32, 32);
        // A gray picture with a slanted step edge and a thin line.
        let scene = |x: usize, y: usize| -> [f32; 3] {
            let v = if x + y / 2 > 20 { 0.8 } else { 0.2 };
            let v = if x == 6 { 0.9 } else { v };
            [v; 3]
        };
        let (mut err_new, mut err_old) = (0.0f32, 0.0f32);
        for cfa in LAYOUTS {
            let m = mosaic_of(&scene, w, h, cfa);
            for y in 0..h {
                for x in 0..w {
                    let want = scene(x, y);
                    let (a, b) = (mhc(&m, w, h, &cfa, x, y), bilinear(&m, w, h, &cfa, x, y));
                    for c in 0..3 {
                        err_new += (a[c] - want[c]).abs();
                        err_old += (b[c] - want[c]).abs();
                    }
                    // Always finite and near the scene's range, even at a corner.
                    assert!(
                        a.iter().all(|v| v.is_finite() && *v > -0.5 && *v < 1.5),
                        "{a:?} at {x},{y}"
                    );
                }
            }
        }
        assert!(err_new < err_old * 0.8, "new {err_new} vs old {err_old}");
    }

    /// Clipped highlights stay neutral: with the camera's neutral (1/2, 1, 1/4)
    /// the green channel clips first, so a bright white pixel (red and blue
    /// still below clipping) came out magenta through a camera matrix; it is
    /// now white. A saturated color with no clipped channel is unchanged.
    #[test]
    fn clipped_highlights_stay_neutral() {
        // Camera = XYZ (D50) primaries with the D50 white as its neutral
        // scaled so green is the largest: (0.4821, 1, 0.4125).
        let fm = rationals(&[
            (9642, 10000),
            (0, 1),
            (0, 1),
            (0, 1),
            (1, 1),
            (0, 1),
            (0, 1),
            (0, 1),
            (8249, 10000),
        ]);
        let neutral = rationals(&[(4821, 10000), (1, 1), (4125, 10000)]);
        let dng = |rgb: [u16; 3]| {
            Spec::new(8, 8, words(&flat(8, 8, rgb)))
                .with(50964, 5, fm.clone())
                .with(50728, 5, neutral.clone())
                .build()
        };
        // White, brighter than the sensor can hold: green at its limit, red
        // and blue at their share of it (twice the neutral would be 2 x).
        let hot = decode_dng(&dng([3857, 4000, 3300])).unwrap().get(3, 3);
        assert!(
            hot.iter().all(|&v| v >= 250),
            "bright white stays white: {hot:?}"
        );
        // The same white, dimmer and not clipped, is a neutral gray.
        let mid = decode_dng(&dng([964, 2000, 825])).unwrap().get(3, 3);
        assert!(
            mid[0].abs_diff(mid[1]) <= 3 && mid[1].abs_diff(mid[2]) <= 3,
            "{mid:?}"
        );
        // A strongly colored pixel with nothing clipped is not turned
        // neutral: its channels still differ widely.
        let colored = decode_dng(&dng([3000, 400, 300])).unwrap().get(3, 3);
        let spread = colored.iter().max().unwrap() - colored.iter().min().unwrap();
        assert!(spread > 100, "{colored:?}");
    }

    /// A linearization table maps the stored values to the real ones (what
    /// Apple's ProRAW stores: samples near 1,500 for a white level of 65,535):
    /// a table that multiplies by 4 gives the picture of samples four times
    /// as large.
    #[test]
    fn a_linearization_table_expands_the_stored_values() {
        let table: Vec<u8> = (0u32..4096)
            .flat_map(|i| le16((i * 4).min(65535) as u16))
            .collect();
        let stored = Spec::new(8, 8, words(&flat(8, 8, [500, 500, 500])))
            .with(50712, 3, table)
            .build();
        let direct = Spec::new(8, 8, words(&flat(8, 8, [2000, 2000, 2000]))).build();
        assert_eq!(
            decode_dng(&stored).unwrap().px,
            decode_dng(&direct).unwrap().px
        );
        // A stored value beyond the table uses the table's last entry.
        let big = Spec::new(8, 8, words(&flat(8, 8, [9000, 9000, 9000])))
            .with(
                50712,
                3,
                (0u32..4096)
                    .flat_map(|i| le16((i * 4).min(65535) as u16))
                    .collect(),
            )
            .build();
        assert!(decode_dng(&big).is_ok());
    }

    /// What can't be read says what it is, never a panic.
    #[test]
    fn unsupported_dngs_say_so() {
        let m = words(&flat(8, 8, [2000, 2000, 2000]));
        let xtrans = Spec::new(8, 8, m.clone())
            .with(33421, 3, [le16(6), le16(6)].concat())
            .build();
        let e = decode_dng(&xtrans).unwrap_err().to_string();
        assert!(e.contains("2 by 2"), "{e}");
        for (comp, start) in [
            (34892u16, "DNG files with lossy compression"),
            (52546, "DNG files compressed with JPEG XL"),
        ] {
            let f = Spec {
                comp,
                ..Spec::new(8, 8, m.clone())
            }
            .build();
            let e = decode_dng(&f).unwrap_err().to_string();
            assert!(
                e.starts_with(start) && e.contains(crate::formats::NOT_YET),
                "{e}"
            );
        }
        let deflate = Spec {
            comp: 8,
            ..Spec::new(8, 8, m.clone())
        }
        .build();
        let e = decode_dng(&deflate).unwrap_err().to_string();
        assert!(e.contains("compressed with method 8"), "{e}");
        let huge = Spec::new(8, 8, m)
            .with(256, 4, le32(100_000))
            .with(257, 4, le32(100_000))
            .build();
        assert!(decode_dng(&huge).is_err());
        // A plain TIFF is not a DNG.
        assert!(!is_dng(b"II*\0\x08\0\0\0\0\0\0\0\0\0"));
        assert!(!is_dng(b"not a tiff at all"));
    }

    /// Every cut of a DNG, and thousands of damaged ones, are errors or
    /// pictures, never a panic or a hang.
    #[test]
    fn damaged_dngs_never_panic() {
        let m = flat(16, 8, [3000, 1800, 900]);
        let files = [
            Spec::new(16, 8, words(&m)).build(),
            Spec {
                comp: 7,
                bits: 14,
                ..Spec::new(16, 8, encode_ljpeg(&m, 8, 2, 14, 1))
            }
            .build(),
        ];
        for f in &files {
            for n in 0..f.len() {
                let _ = decode_dng(&f[..n]);
            }
        }
        let mut state = 0x2545F4914F6CDD1Du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for f in &files {
            for _ in 0..3000 {
                let mut b = f.clone();
                for _ in 0..1 + next() % 4 {
                    let at = (next() as usize) % b.len();
                    b[at] = match next() % 3 {
                        0 => b[at] ^ (1 << (next() % 8)),
                        1 => 0xFF,
                        _ => (next() & 0xFF) as u8,
                    };
                }
                let _ = decode_dng(&b);
            }
        }
    }
}

#[cfg(test)]
mod xtrans_tests {
    use super::*;

    const CELL: [[u8; 6]; 6] = [
        [0, 2, 1, 2, 0, 1],
        [1, 1, 0, 1, 1, 2],
        [1, 1, 2, 1, 1, 0],
        [2, 0, 1, 0, 2, 1],
        [1, 1, 2, 1, 1, 0],
        [1, 1, 0, 1, 1, 2],
    ];

    /// Every 3 x 3 of the cell holds all three colors, so the demosaic
    /// needs no farther reach; a gradient of 1 % per pixel comes back within
    /// 2 % (the neighbors of a color lie up to a pixel and a half to one
    /// side), at the edges too.
    #[test]
    fn a_smooth_picture_comes_back_from_the_neighbors() {
        for y in 0..6 {
            for x in 0..6 {
                let mut seen = 0u8;
                for dy in 0..3 {
                    for dx in 0..3 {
                        seen |= 1 << CELL[(y + dy + 5) % 6][(x + dx + 5) % 6];
                    }
                }
                assert_eq!(seen, 7, "at {x},{y}");
            }
        }
        let (w, h) = (48, 36);
        let scene = |x: usize, y: usize| -> [f32; 3] {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            [0.2 + 0.5 * fx, 0.6 - 0.3 * fy, 0.3 + 0.2 * fx * fy]
        };
        let norm: Vec<f32> = (0..w * h)
            .map(|i| scene(i % w, i / w)[CELL[(i / w) % 6][(i % w) % 6] as usize])
            .collect();
        let mut worst = 0f32;
        for y in 0..h {
            for x in 0..w {
                let got = xtrans_colors(&norm, w, h, &CELL, x, y);
                let want = scene(x, y);
                for c in 0..3 {
                    worst = worst.max((got[c] - want[c]).abs());
                }
            }
        }
        assert!(worst < 0.02, "{worst}");
    }
}
