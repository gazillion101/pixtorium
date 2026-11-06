//! Olympus ORF (F-6e): a TIFF-like file (the magic is "IIRO" or "IIRS")
//! whose first IFD holds the size and where the mosaic is; the mosaic is
//! Olympus's own coding of the difference from a prediction (the sample two
//! columns back, two rows up, or both), or plain 16-bit samples. The black
//! level and the active area are in the maker note's image processing block;
//! the pattern is found from the picture, and the colors are fitted to the
//! file's own JPEG preview. The steps after the mosaic is unpacked are those
//! of a DNG.

use super::raw::{Ifd, M3, Plane, Raw, Tiff, bad, develop, unpack};
use super::raw_fit::{clip_levels, fit_colors, white_level};
use super::{Error, Result};
use crate::core::Image;

const T_WIDTH: u16 = 0x100;
const T_HEIGHT: u16 = 0x101;
const T_STRIP_OFFSETS: u16 = 0x111;
const T_ORIENTATION: u16 = 0x112;
const T_STRIP_BYTES: u16 = 0x117;
const T_EXIF: u16 = 0x8769;
const T_MAKER_NOTE: u16 = 0x927C;

/// In the maker note: the camera settings block (with the preview's place),
/// the image processing block, and, in the oldest files, the black level.
const N_CAMERA_SETTINGS: u16 = 0x2020;
const N_IMAGE_PROCESSING: u16 = 0x2040;
const N_OLD_BLACK: u16 = 0x1012;
const C_PREVIEW_START: u16 = 0x101;
const C_PREVIEW_BYTES: u16 = 0x102;
const P_BLACK: u16 = 0x600;
const P_LEFT: u16 = 0x612;
const P_TOP: u16 = 0x613;
const P_WIDTH: u16 = 0x614;
const P_HEIGHT: u16 = 0x615;

const MAX_PIXELS: usize = 600_000_000;

/// A typical Olympus camera's colors, white balanced, to linear sRGB (every
/// row sums to 1): the fit starts from it.
const OLYMPUS_COLOR: M3 = [[1.6, -0.45, -0.15], [-0.2, 1.45, -0.25], [0.02, -0.4, 1.38]];

const NOT_YET: &str = crate::i18n::n_(
    "This kind of Olympus ORF file can't be opened yet. Export a JPEG or TIFF from Olympus's software, or shoot JPEG too, then open that.",
);

/// Is this an Olympus ORF (a file that starts with "IIRO", "IIRS" or "MMOR")?
pub fn is_orf(b: &[u8]) -> bool {
    b.len() > 64 && (b.starts_with(b"IIRO") || b.starts_with(b"IIRS") || b.starts_with(b"MMOR"))
}

/// Opens an ORF as an sRGB picture.
pub fn decode_orf(bytes: &[u8]) -> Result<Image> {
    Ok(develop(&read_orf(bytes)?))
}

/// Bits, most significant first.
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
                .or_else(|_| bad("the Olympus data is cut short"))?;
            self.pos += 1;
            self.acc = self.acc << 8 | b as u64;
            self.have += 8;
        }
        self.have -= n;
        Ok(((self.acc >> self.have) & ((1u64 << n) - 1)) as u32)
    }

    /// A number written in zeros, then a one (at most 11 zeros; 12 zeros
    /// mean 12 with no one).
    fn unary(&mut self) -> Result<u32> {
        for n in 0..12 {
            if self.take(1)? == 1 {
                return Ok(n);
            }
        }
        Ok(12)
    }
}

/// Olympus's coding: every sample is a prediction plus a difference; the
/// difference is the sign and two low bits (3 bits), a unary high part and
/// as many low bits as the running average of its size says.
fn olympus_samples(data: &[u8], w: usize, h: usize) -> Result<Vec<u16>> {
    let mut rd = Bits {
        d: data,
        pos: 0,
        acc: 0,
        have: 0,
    };
    let mut out = vec![0u16; w * h];
    for row in 0..h {
        let mut carry = [[0i32; 3]; 2];
        for col in 0..w {
            let c = &mut carry[col & 1];
            let i = if c[2] < 3 { 2 } else { 0 };
            let mut nbits = 2 + i;
            while (c[0] as u16) >> (nbits + i) != 0 {
                nbits += 1;
            }
            let s3 = rd.take(3)?;
            let low = (s3 & 3) as i32;
            let sign = if s3 & 4 != 0 { -1i32 } else { 0 };
            let mut high = rd.unary()? as i32;
            if high == 12 {
                high = (rd.take(16 - nbits)? >> 1) as i32;
            }
            c[0] = high << nbits | rd.take(nbits)? as i32;
            let diff = (c[0] ^ sign) + c[1];
            c[1] = (diff * 3 + c[1]) >> 5;
            c[2] = if c[0] > 16 { 0 } else { c[2] + 1 };
            let at = |r: usize, k: usize| out[r * w + k] as i32;
            let pred = if row < 2 && col < 2 {
                0
            } else if row < 2 {
                at(row, col - 2)
            } else if col < 2 {
                at(row - 2, col)
            } else {
                let (wv, n, nw) = (at(row, col - 2), at(row - 2, col), at(row - 2, col - 2));
                if (wv < nw && nw < n) || (n < nw && nw < wv) {
                    if (wv - nw).abs() > 32 || (n - nw).abs() > 32 {
                        wv + n - nw
                    } else {
                        (wv + n) >> 1
                    }
                } else if (wv - nw).abs() > (n - nw).abs() {
                    wv
                } else {
                    n
                }
            };
            let v = pred + ((diff << 2) | low);
            if !(0..1 << 16).contains(&v) {
                return bad("an Olympus sample is out of range");
            }
            out[row * w + col] = v as u16;
        }
    }
    Ok(out)
}

fn ints(t: &Tiff, ifd: &Ifd, tag: u16) -> Vec<i64> {
    ifd.entry(tag)
        .and_then(|e| t.ints(e).ok())
        .unwrap_or_default()
}

fn first(t: &Tiff, ifd: &Ifd, tag: u16) -> Option<i64> {
    ints(t, ifd, tag).first().copied()
}

/// The maker note's tables, as a TIFF reader over it and its IFD: the
/// newer notes ("OLYMPUS", the byte order, 3) count their offsets from the
/// note's start; the older ones ("OLYMP") from the file's.
fn maker_note<'a>(bytes: &'a [u8], t: &Tiff, ifd0: &Ifd) -> Option<(Tiff<'a>, Ifd, usize)> {
    let exif = t.ifd(first(t, ifd0, T_EXIF)? as usize).ok()?;
    let e = exif.entry(T_MAKER_NOTE)?;
    let head = bytes.get(e.at..e.at.checked_add(12)?)?;
    let (mt, ifd_at, base) = if head.starts_with(b"OLYMPUS\0") {
        let le = &head[8..10] == b"II";
        let mt = Tiff {
            b: bytes.get(e.at..e.at.checked_add(e.count)?.min(bytes.len()))?,
            le,
            first_ifd: 12,
        };
        (mt, 12, e.at)
    } else if head.starts_with(b"OLYMP\0") {
        let mt = Tiff {
            b: bytes,
            le: t.le,
            first_ifd: e.at + 8,
        };
        (mt, e.at + 8, 0)
    } else {
        return None;
    };
    let ifd = mt.ifd(ifd_at).ok()?;
    Some((mt, ifd, base))
}

pub(super) fn read_orf(bytes: &[u8]) -> Result<Raw> {
    let le = bytes.starts_with(b"II");
    let t = Tiff {
        b: bytes,
        le,
        first_ifd: 0,
    };
    let first_ifd = t.u32(4)? as usize;
    let t = Tiff { first_ifd, ..t };
    let ifd0 = t.ifd(first_ifd)?;
    let dim = |tag| {
        first(&t, &ifd0, tag)
            .filter(|&v| v > 0)
            .map(|v| v as usize)
            .ok_or(())
            .or_else(|_| bad("the raw image's size"))
    };
    let (w, h) = (dim(T_WIDTH)?, dim(T_HEIGHT)?);
    if w.checked_mul(h).is_none_or(|n| n > MAX_PIXELS) || w < 16 || h < 16 {
        return bad("the picture size is not usable");
    }
    let (off, len) = (dim(T_STRIP_OFFSETS)?, dim(T_STRIP_BYTES)?);
    let Some(data) = off
        .checked_add(len)
        .and_then(|e| bytes.get(off..e.min(bytes.len())))
    else {
        return bad("the raw data lies outside the file");
    };
    let mosaic = if len == w * h * 2 {
        unpack(data, 16, w, h, t.le)?
    } else if len < w * h * 2 && data.len() > 7 {
        // The coded data starts 7 bytes in.
        // A coding this does not follow (some compact cameras', and the
        // oldest files') ends in an error that says so.
        olympus_samples(&data[7..], w, h).map_err(|_| Error::NotYet(NOT_YET))?
    } else {
        return Err(Error::NotYet(NOT_YET));
    };

    let note = maker_note(bytes, &t, &ifd0);
    let sub = |tag: u16| -> Option<(&Tiff, Ifd)> {
        let (mt, ifd, _) = note.as_ref()?;
        // The block's place: a word, whatever type the file says.
        let at = mt.u32(ifd.entry(tag)?.at).ok()? as usize;
        Some((mt, mt.ifd(at).ok()?))
    };
    let ip = sub(N_IMAGE_PROCESSING);
    let black_of =
        |v: Vec<i64>| -> Option<f64> { (v.len() == 4).then(|| v.iter().sum::<i64>() as f64 / 4.0) };
    let black = ip
        .as_ref()
        .and_then(|(mt, i)| black_of(ints(mt, i, P_BLACK)))
        .or_else(|| {
            let (mt, ifd, _) = note.as_ref()?;
            black_of(ints(mt, ifd, N_OLD_BLACK))
        })
        .unwrap_or(0.0);
    let area = ip
        .as_ref()
        .and_then(|(mt, i)| {
            let g = |k| first(mt, i, k).filter(|&v| v >= 0).map(|v| v as usize);
            let (l, tp, aw, ah) = (g(P_LEFT)?, g(P_TOP)?, g(P_WIDTH)?, g(P_HEIGHT)?);
            (aw >= 16 && ah >= 16 && l + aw <= w && tp + ah <= h).then_some((
                tp,
                l,
                tp + ah,
                l + aw,
            ))
        })
        .unwrap_or((0, 0, h, w));
    let white = white_level(&mosaic, w, area, 4095.0);
    let orientation = first(&t, &ifd0, T_ORIENTATION)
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
        cfa: [0, 1, 1, 2],
        black: [black; 4],
        white,
        crop: area,
        to_srgb: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        clip: [1.0; 3],
        exposure: 0.0,
        orientation,
    };
    // The preview's place is in the camera settings block, counted from the
    // maker note's start.
    let preview = note.as_ref().and_then(|(_, _, base)| {
        let (mt, cs) = sub(N_CAMERA_SETTINGS)?;
        let o = first(mt, &cs, C_PREVIEW_START)? as usize;
        let n = first(mt, &cs, C_PREVIEW_BYTES)? as usize;
        let s = base.checked_add(o)?;
        bytes.get(s..s.checked_add(n)?.min(bytes.len()))
    });
    let preview = preview
        .and_then(|j| image::load_from_memory_with_format(j, image::ImageFormat::Jpeg).ok())
        .map(|i| i.to_rgb8());
    let (cfa, m) = fit_colors(&raw, preview.as_ref(), OLYMPUS_COLOR, None);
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
    const BLACK: u32 = 64;

    /// The coding of a mosaic: what the decoder's state machine reads, run
    /// backward (the differences must be small enough for the unary part).
    fn olympus_encode(px: &[u16], w: usize, h: usize) -> Vec<u8> {
        let mut bw = Bw::new();
        let mut carry = [[0i32; 3]; 2];
        for row in 0..h {
            carry = [[0; 3]; 2];
            for col in 0..w {
                let c = &mut carry[col & 1];
                let i = if c[2] < 3 { 2 } else { 0 };
                let mut nbits = 2 + i;
                while (c[0] as u16) >> (nbits + i) != 0 {
                    nbits += 1;
                }
                let at = |r: usize, k: usize| px[r * w + k] as i32;
                let pred = if row < 2 && col < 2 {
                    0
                } else if row < 2 {
                    at(row, col - 2)
                } else if col < 2 {
                    at(row - 2, col)
                } else {
                    let (wv, n, nw) = (at(row, col - 2), at(row - 2, col), at(row - 2, col - 2));
                    if (wv < nw && nw < n) || (n < nw && nw < wv) {
                        if (wv - nw).abs() > 32 || (n - nw).abs() > 32 {
                            wv + n - nw
                        } else {
                            (wv + n) >> 1
                        }
                    } else if (wv - nw).abs() > (n - nw).abs() {
                        wv
                    } else {
                        n
                    }
                };
                let delta = at(row, col) - pred;
                let (low, diff) = (delta & 3, delta >> 2);
                let d = diff - c[1];
                let (sign, c0) = if d >= 0 { (0, d) } else { (-1, !d) };
                let high = c0 >> nbits;
                bw.put(((sign != 0) as u32) << 2 | low as u32, 3);
                if high < 12 {
                    bw.put(0, high as u32);
                    bw.put(1, 1);
                } else {
                    // Twelve zeros, then the high part (twice) in the rest.
                    bw.put(0, 12);
                    assert!((high << 1) < 1 << (16 - nbits));
                    bw.put((high << 1) as u32, 16 - nbits);
                }
                bw.put((c0 & ((1 << nbits) - 1)) as u32, nbits);
                c[0] = c0;
                c[1] = (diff * 3 + c[1]) >> 5;
                c[2] = if c0 > 16 { 0 } else { c[2] + 1 };
            }
        }
        let _ = carry;
        let mut out = vec![0u8; 7];
        out.extend(bw.finish());
        out
    }

    fn mosaic_of(w: usize, h: usize, pattern: [u8; 4]) -> Vec<u16> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let c = scene(x, y, w, h);
                let k = pattern[(y & 1) * 2 + (x & 1)] as usize;
                (BLACK as f64 + 3000.0 * c[k] * [1.0, 1.7, 1.0][k] + ((x * 7 + y * 13) % 5) as f64)
                    as u16
            })
            .collect()
    }

    /// A synthetic ORF: `w` x `h`, an active area 8 in from the top and left
    /// (and 4 from the bottom and right), a black level in the maker note's
    /// image processing block, a JPEG preview of the active area in the note.
    fn make_orf(w: usize, h: usize, coded: bool, pattern: [u8; 4]) -> Vec<u8> {
        let mosaic = mosaic_of(w, h, pattern);
        let data: Vec<u8> = if coded {
            olympus_encode(&mosaic, w, h)
        } else {
            mosaic.iter().flat_map(|v| v.to_le_bytes()).collect()
        };
        let (aw, ah) = (w - 12, h - 12);
        let (pw, ph) = (aw / 2, ah / 2);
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
        // The maker note: "OLYMPUS", the byte order, 3, then an IFD at 12 of
        // two block pointers (type 13); the blocks and the preview follow.
        let ifd_len = 2 + 2 * 12 + 4;
        let cs_at = 12 + ifd_len;
        let cs_len = 2 + 2 * 12 + 4;
        let ip_at = cs_at + cs_len;
        let ip_len = 2 + 5 * 12 + 4;
        let black_at = ip_at + ip_len;
        let jpg_in_note = black_at + 8;
        let mut mk = b"OLYMPUS\0II\x03\0".to_vec();
        mk.extend(le16(2));
        for (tag, at) in [(0x2020u16, cs_at), (0x2040, ip_at)] {
            mk.extend(le16(tag));
            mk.extend(le16(13));
            mk.extend(le32(1));
            mk.extend(le32(at as u32));
        }
        mk.extend(le32(0));
        let mut block = |entries: &[(u16, u16, u32, u32)]| {
            mk.extend(le16(entries.len() as u16));
            for &(t, ty, c, v) in entries {
                mk.extend(le16(t));
                mk.extend(le16(ty));
                mk.extend(le32(c));
                mk.extend(le32(v));
            }
            mk.extend(le32(0));
        };
        block(&[
            (0x101, 4, 1, jpg_in_note as u32),
            (0x102, 4, 1, jpg.len() as u32),
        ]);
        block(&[
            (0x600, 3, 4, black_at as u32),
            (0x612, 3, 1, 8),
            (0x613, 3, 1, 8),
            (0x614, 4, 1, aw as u32),
            (0x615, 4, 1, ah as u32),
        ]);
        for _ in 0..4 {
            mk.extend(le16(BLACK as u16));
        }
        mk.extend(&jpg);

        // The file: header, IFD0 (6), the Exif IFD (1), the note, the data.
        let ifd0_at = 8usize;
        let exif_at = ifd0_at + 2 + 6 * 12 + 4;
        let mk_at = exif_at + 2 + 12 + 4;
        let data_at = mk_at + mk.len() + mk.len() % 2;
        let mut f = b"IIRO".to_vec();
        f.extend(le32(ifd0_at as u32));
        ifd(
            &mut f,
            &[
                (0x100, 4, 1, w as u32),
                (0x101, 4, 1, h as u32),
                (0x111, 4, 1, data_at as u32),
                (0x112, 3, 1, 1),
                (0x117, 4, 1, data.len() as u32),
                (0x8769, 4, 1, exif_at as u32),
            ],
        );
        ifd(&mut f, &[(0x927C, 7, mk.len() as u32, mk_at as u32)]);
        f.extend(&mk);
        if mk.len() % 2 == 1 {
            f.push(0);
        }
        f.extend(data);
        f
    }

    #[test]
    fn the_coding_and_plain_samples_are_read_back_exactly() {
        for coded in [true, false] {
            let f = make_orf(96, 64, coded, [0, 1, 1, 2]);
            assert!(is_orf(&f));
            let raw = read_orf(&f).unwrap();
            assert_eq!(raw.plane.data, mosaic_of(96, 64, [0, 1, 1, 2]), "{coded}");
        }
    }

    #[test]
    fn the_black_level_and_the_area_come_from_the_note() {
        let f = make_orf(96, 64, true, [0, 1, 1, 2]);
        let raw = read_orf(&f).unwrap();
        assert_eq!(raw.black, [BLACK as f64; 4]);
        assert_eq!(raw.crop, (8, 8, 60, 92));
    }

    #[test]
    fn the_pattern_is_found_from_the_picture() {
        for pattern in [[0, 1, 1, 2], [1, 0, 2, 1], [1, 2, 0, 1], [2, 1, 1, 0]] {
            let f = make_orf(400, 300, false, pattern);
            let raw = read_orf(&f).unwrap();
            let img = develop(&raw);
            assert_eq!((img.w, img.h), (388, 288));
            let mut worst = 0f64;
            for (x, y) in [(40, 40), (190, 140), (340, 240), (100, 240), (300, 40)] {
                let want = apply(M, scene(x + 8, y + 8, 400, 300)).map(|v| encode_srgb(v) as f64);
                let got = img.get(x, y);
                for c in 0..3 {
                    worst = worst.max((got[c] as f64 - want[c]).abs());
                }
            }
            assert!(worst < 16.0, "{pattern:?}: {worst}");
        }
    }

    #[test]
    fn a_coding_that_is_not_followed_says_so() {
        let mut f = make_orf(96, 64, true, [0, 1, 1, 2]);
        let n = f.len();
        // Garbage where the coded samples are.
        for (i, b) in f[n - 600..].iter_mut().enumerate() {
            *b = (i * 37 + 11) as u8;
        }
        match decode_orf(&f) {
            Ok(_) => {}
            Err(e) => assert!(e.to_string().contains("can't be opened yet"), "{e}"),
        }
    }

    #[test]
    fn the_open_path_reads_an_orf() {
        let f = make_orf(96, 64, true, [0, 1, 1, 2]);
        let img = super::super::load_bytes(&f, None).unwrap();
        assert_eq!((img.w, img.h), (84, 52));
    }

    #[test]
    fn a_damaged_file_never_panics() {
        for coded in [true, false] {
            let f = make_orf(64, 48, coded, [0, 1, 1, 2]);
            for cut in (0..f.len()).step_by(43) {
                let _ = decode_orf(&f[..cut]);
            }
            let mut seed = 11u32;
            for _ in 0..300 {
                let mut g = f.clone();
                for _ in 0..6 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let i = (seed as usize >> 4) % g.len();
                    g[i] = (seed >> 24) as u8;
                }
                let _ = decode_orf(&g);
            }
        }
    }

    #[test]
    #[ignore]
    fn real_files_are_dumped_for_comparison() {
        super::super::raw::tests::dump_real_files(&["orf"], super::read_orf);
    }
}
