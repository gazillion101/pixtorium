//! Fujifilm RAF (F-6f): a file of its own shape, "FUJIFILMCCD-RAW" at the
//! start, with a directory (big-endian words from byte 84) that says where
//! the camera's JPEG, a block of tagged records and the sensor data lie. The
//! records give the crop and, for an X-Trans sensor, its 6 x 6 pattern. The
//! sensor data is a little-endian TIFF whose sub-IFD holds the size, the
//! bits, the black levels and where the samples are: plain 16-bit words.
//! Fujifilm's compressed samples are not read yet. The colors are fitted to
//! the camera's JPEG, which also gives the orientation; the steps after the
//! mosaic is unpacked are those of a DNG, with the X-Trans demosaic where
//! the pattern says so.

use super::raw::{M3, Plane, Raw, Tiff, bad, develop, unpack};
use super::raw_fit::{XTRANS_CLASSES, clip_levels, fit_colors, white_level};
use super::{Error, Result};
use crate::core::Image;

/// Records in the tagged block.
const R_CROP_ORIGIN: u16 = 0x110;
const R_CROP_SIZE: u16 = 0x111;
const R_XTRANS: u16 = 0x131;

/// Tags of the sensor data's TIFF: the sub-IFD and what it holds.
const T_SENSOR_IFD: u16 = 0xf000;
const T_WIDTH: u16 = 0xf001;
const T_HEIGHT: u16 = 0xf002;
const T_BITS: u16 = 0xf003;
const T_DATA_OFFSET: u16 = 0xf007;
const T_DATA_BYTES: u16 = 0xf008;
const T_BLACK: u16 = 0xf00a;

const MAX_PIXELS: usize = 600_000_000;

const NOT_YET: &str = crate::i18n::n_(
    "This Fujifilm RAF file stores its sensor data in a way that can't be read yet. Set the camera to uncompressed RAW, or convert the file to DNG with Adobe's free DNG Converter, then open that.",
);

/// A typical Fujifilm camera's colors, white balanced, to linear sRGB
/// (every row sums to 1): the fit starts from it.
const FUJI_COLOR: M3 = [
    [1.58, -0.42, -0.16],
    [-0.18, 1.42, -0.24],
    [0.02, -0.42, 1.4],
];

pub fn is_raf(b: &[u8]) -> bool {
    b.starts_with(b"FUJIFILMCCD-RAW")
}

/// Opens a Fujifilm RAF as an sRGB picture.
pub fn decode_raf(bytes: &[u8]) -> Result<Image> {
    let raw = read_raf(bytes)?;
    Ok(develop(&raw))
}

fn be32(b: &[u8], at: usize) -> Result<usize> {
    b.get(at..at + 4)
        .map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]) as usize)
        .ok_or(())
        .or_else(|_| bad("the file is too short"))
}

fn be16(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at + 2)
        .map(|v| u16::from_be_bytes([v[0], v[1]]) as usize)
}

/// The tagged records: (tag, data).
fn records(b: &[u8], at: usize, len: usize) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let end = at.saturating_add(len).min(b.len());
    let Some(n) = be32(b, at).ok() else {
        return out;
    };
    let mut o = at + 4;
    for _ in 0..n.min(512) {
        let (Some(tag), Some(size)) = (be16(b, o), be16(b, o + 2)) else {
            break;
        };
        let Some(data) = b.get(o + 4..(o + 4 + size).min(end)) else {
            break;
        };
        out.push((tag as u16, data));
        o += 4 + size;
    }
    out
}

/// The X-Trans pattern of a record: the file lists the 6 x 6 cell last
/// position first.
fn xtrans_of(data: &[u8]) -> Option<[[u8; 6]; 6]> {
    if data.len() != 36 || data.iter().any(|&c| c > 2) {
        return None;
    }
    let mut p = [[0u8; 6]; 6];
    for (i, row) in p.iter_mut().enumerate() {
        for (j, c) in row.iter_mut().enumerate() {
            *c = data[35 - (i * 6 + j)];
        }
    }
    let seen = p.iter().flatten().fold(0u8, |s, &c| s | (1 << c));
    (seen == 7).then_some(p)
}

/// 12-bit samples packed two in three bytes, least significant bits first
/// (the older cameras' files).
fn unpack12(data: &[u8], w: usize, h: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(w * h);
    for b in data.as_chunks::<3>().0.iter().take(w * h / 2) {
        out.push(b[0] as u16 | ((b[1] as u16 & 0x0f) << 8));
        out.push((b[1] as u16 >> 4) | ((b[2] as u16) << 4));
    }
    out
}

/// 14-bit samples packed most significant bit first within little-endian
/// 32-bit words (the X-A5 and X-T100): the bytes of each word reversed,
/// then a plain packing.
fn unpack14_words(data: &[u8], w: usize, h: usize) -> Result<Vec<u16>> {
    let swapped: Vec<u8> = data
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|c| [c[3], c[2], c[1], c[0]])
        .collect();
    unpack(&swapped, 14, w, h, true)
}

/// The camera's JPEG: its picture, and the orientation its EXIF gives.
fn preview(jpeg: &[u8]) -> (Option<image::RgbImage>, u16) {
    let Ok(mut dec) = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(jpeg)) else {
        return (None, 1);
    };
    let orientation = image::ImageDecoder::orientation(&mut dec)
        .map_or(1, |o| o.to_exif() as u16)
        .clamp(1, 8);
    let img = image::DynamicImage::from_decoder(dec)
        .ok()
        .map(|i| i.to_rgb8());
    (img, orientation)
}

pub(super) fn read_raf(bytes: &[u8]) -> Result<Raw> {
    if !is_raf(bytes) || bytes.len() < 160 {
        return bad("not a Fujifilm RAF file");
    }
    let (jpeg_off, jpeg_len) = (be32(bytes, 84)?, be32(bytes, 88)?);
    let (rec_off, rec_len) = (be32(bytes, 92)?, be32(bytes, 96)?);
    let (cfa_off, cfa_len) = (be32(bytes, 100)?, be32(bytes, 104)?);
    let recs = records(bytes, rec_off, rec_len);
    let rec = |tag: u16| recs.iter().find(|(t, _)| *t == tag).map(|(_, d)| *d);
    let pair = |d: &[u8]| Some((be16(d, 0)?, be16(d, 2)?));
    let crop_origin = rec(R_CROP_ORIGIN).and_then(pair);
    let crop_size = rec(R_CROP_SIZE).and_then(pair);
    let xtrans = rec(R_XTRANS).and_then(xtrans_of);

    let Some(cfa) = bytes.get(cfa_off..cfa_off.saturating_add(cfa_len).min(bytes.len())) else {
        return bad("the sensor data lies outside the file");
    };
    let t = Tiff::new(cfa).map_err(|_| Error::NotYet(NOT_YET))?;
    let ifd0 = t.ifd(t.first_ifd)?;
    let sub = ifd0
        .entry(T_SENSOR_IFD)
        .and_then(|e| t.ints(e).ok())
        .and_then(|v| v.first().copied())
        .ok_or(())
        .or_else(|_| bad("the sensor data has no description"))?;
    let ifd = t.ifd(sub as usize)?;
    let int = |tag: u16| -> Option<usize> {
        let v = t.ints(ifd.entry(tag)?).ok()?;
        v.first().filter(|&&v| v >= 0).map(|&v| v as usize)
    };
    let (Some(w), Some(h)) = (int(T_WIDTH), int(T_HEIGHT)) else {
        return bad("the raw image's size");
    };
    if w.checked_mul(h).is_none_or(|n| n > MAX_PIXELS) || w < 16 || h < 16 {
        return bad("the picture size is not usable");
    }
    let bits = int(T_BITS).unwrap_or(16).clamp(8, 16);
    let (Some(off), Some(len)) = (int(T_DATA_OFFSET), int(T_DATA_BYTES)) else {
        return bad("where the raw data is");
    };
    let Some(data) = off
        .checked_add(len)
        .and_then(|e| cfa.get(off..e.min(cfa.len())))
    else {
        return bad("the raw data lies outside the file");
    };
    let mosaic = if len == w * h * 2 {
        unpack(data, 16, w, h, t.le)?
    } else if bits == 12 && w % 2 == 0 && len == w * h * 3 / 2 {
        unpack12(data, w, h)
    } else if bits == 14 && (w * 14) % 32 == 0 && len == w * h * 14 / 8 {
        unpack14_words(data, w, h)?
    } else if let Some(hd) = super::raf_compressed::header(data) {
        if (hd.width, hd.height) != (w, h)
            || hd.bits as usize != bits
            || hd.xtrans != xtrans.is_some()
        {
            return bad("the compressed sensor data does not match the picture");
        }
        super::raf_compressed::decode(data, &hd, xtrans.as_ref())?
    } else {
        return Err(Error::NotYet(NOT_YET));
    };
    let black = ifd
        .entry(T_BLACK)
        .and_then(|e| t.ints(e).ok())
        .filter(|v| !v.is_empty())
        .map_or(0.0, |v| v.iter().sum::<i64>() as f64 / v.len() as f64);
    let crop = match (crop_origin, crop_size) {
        (Some((top, left)), Some((ch, cw)))
            if cw >= 16 && ch >= 16 && left + cw <= w && top + ch <= h =>
        {
            (top, left, top + ch, left + cw)
        }
        _ => (0, 0, h, w),
    };
    let white = white_level(&mosaic, w, crop, ((1u32 << bits) - 1) as f64);
    let (preview, orientation) = jpeg_off
        .checked_add(jpeg_len)
        .and_then(|e| bytes.get(jpeg_off..e.min(bytes.len())))
        .map_or((None, 1), preview);
    let mut raw = Raw {
        xtrans,
        plane: Plane {
            w,
            h,
            spp: 1,
            data: mosaic,
        },
        cfa: [0, 1, 1, 2],
        black: [black; 4],
        white,
        crop,
        to_srgb: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        clip: [1.0; 3],
        exposure: 0.0,
        orientation,
    };
    let known = xtrans.map(|_| XTRANS_CLASSES);
    let (cfa, m) = fit_colors(&raw, preview.as_ref(), FUJI_COLOR, known);
    raw.cfa = cfa;
    raw.to_srgb = m;
    raw.clip = clip_levels(m);
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::super::raw::apply;
    use super::super::raw_fit::testing::{encode_srgb, le16, le32, scene};
    use super::*;

    const M: M3 = [[1.6, -0.4, -0.2], [-0.3, 1.5, -0.2], [0.0, -0.5, 1.5]];
    const BLACK: u16 = 1024;

    /// The X-Trans cell as a camera lists it: the last position first.
    const XTRANS_RECORD: [u8; 36] = [
        2, 1, 1, 0, 1, 1, 0, 1, 1, 2, 1, 1, 1, 2, 0, 1, 0, 2, 0, 1, 1, 2, 1, 1, 2, 1, 1, 0, 1, 1,
        1, 0, 2, 1, 2, 0,
    ];

    /// The cell that record means, by row from the mosaic's corner.
    const XTRANS: [[u8; 6]; 6] = [
        [0, 2, 1, 2, 0, 1],
        [1, 1, 0, 1, 1, 2],
        [1, 1, 2, 1, 1, 0],
        [2, 0, 1, 0, 2, 1],
        [1, 1, 2, 1, 1, 0],
        [1, 1, 0, 1, 1, 2],
    ];

    fn color_at(x: usize, y: usize, xtrans: bool) -> usize {
        if xtrans {
            XTRANS[y % 6][x % 6] as usize
        } else {
            [0, 1, 1, 2][(y & 1) * 2 + (x & 1)]
        }
    }

    fn mosaic_of(w: usize, h: usize, xtrans: bool) -> Vec<u16> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let c = scene(x, y, w, h);
                let k = color_at(x, y, xtrans);
                (BLACK as f64 + 12000.0 * c[k] * [1.0, 1.7, 1.0][k] + ((x * 7 + y * 13) % 5) as f64)
                    as u16
            })
            .collect()
    }

    /// A JPEG of the crop (12 in from the left and top, 4 from the right and
    /// bottom) as the camera would make it, with an EXIF orientation.
    fn camera_jpeg(w: usize, h: usize, orientation: u16) -> Vec<u8> {
        let (aw, ah) = (w - 16, h - 16);
        let (pw, ph) = (aw / 2, ah / 2);
        let mut prev = image::RgbImage::new(pw as u32, ph as u32);
        for y in 0..ph {
            for x in 0..pw {
                let lin = apply(M, scene(12 + x * 2 + 1, 12 + y * 2 + 1, w, h));
                prev.put_pixel(x as u32, y as u32, image::Rgb(lin.map(encode_srgb)));
            }
        }
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 98)
            .encode_image(&prev)
            .unwrap();
        // An EXIF segment after the start marker: a little-endian TIFF with
        // one IFD holding the orientation.
        let mut tiff = b"II*\0".to_vec();
        tiff.extend(le32(8));
        tiff.extend(le16(1));
        tiff.extend(le16(0x112));
        tiff.extend(le16(3));
        tiff.extend(le32(1));
        tiff.extend(le16(orientation));
        tiff.extend(le16(0));
        tiff.extend(le32(0));
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut out = jpg[..2].to_vec();
        out.extend([0xff, 0xe1]);
        out.extend(((app1.len() + 2) as u16).to_be_bytes());
        out.extend(app1);
        out.extend(&jpg[2..]);
        out
    }

    /// A synthetic RAF: `w` x `h` of `bits` bits, the crop 12 in from the
    /// left and top (4 from the right and bottom), a camera JPEG with
    /// `orientation`; `short` drops bytes from the samples, as a compressed
    /// file is shorter.
    fn make_raf(
        w: usize,
        h: usize,
        xtrans: bool,
        bits: u16,
        orientation: u16,
        short: bool,
    ) -> Vec<u8> {
        let mosaic = mosaic_of(w, h, xtrans);
        // 12 bits: packed two in three bytes, low bits first.
        let mut data: Vec<u8> = if bits == 12 {
            mosaic
                .chunks(2)
                .flat_map(|p| {
                    let (a, b) = (p[0] / 4, p[1] / 4);
                    [a as u8, ((a >> 8) | (b << 4)) as u8, (b >> 4) as u8]
                })
                .collect()
        } else {
            mosaic.iter().flat_map(|v| v.to_le_bytes()).collect()
        };
        if short {
            data.truncate(data.len() / 2);
        }
        let jpg = camera_jpeg(w, h, orientation);
        // The records: crop origin and size, and the X-Trans cell.
        let mut recs = Vec::new();
        let mut rec = |tag: u16, d: &[u8]| {
            recs.extend((tag).to_be_bytes());
            recs.extend((d.len() as u16).to_be_bytes());
            recs.extend_from_slice(d);
        };
        rec(R_CROP_ORIGIN, &[0, 12, 0, 12]);
        rec(
            R_CROP_SIZE,
            &[
                ((h - 16) >> 8) as u8,
                (h - 16) as u8,
                ((w - 16) >> 8) as u8,
                (w - 16) as u8,
            ],
        );
        if xtrans {
            rec(R_XTRANS, &XTRANS_RECORD);
        }
        let n_recs = if xtrans { 3u32 } else { 2 };
        let mut block = n_recs.to_be_bytes().to_vec();
        block.extend(recs);
        // The sensor TIFF: IFD0 points at the sub-IFD; the black levels
        // (36 for X-Trans, 4 otherwise) lie after it, then the samples.
        let n_black = if xtrans { 36 } else { 4 };
        let sub_at = 8 + 2 + 12 + 4;
        let black_at = sub_at + 2 + 6 * 12 + 4;
        let data_at = (black_at + 2 * n_black + 15) & !15;
        let mut tiff = b"II*\0".to_vec();
        tiff.extend(le32(8));
        tiff.extend(le16(1));
        tiff.extend(le16(T_SENSOR_IFD));
        tiff.extend(le16(4));
        tiff.extend(le32(1));
        tiff.extend(le32(sub_at as u32));
        tiff.extend(le32(0));
        assert_eq!(tiff.len(), sub_at);
        tiff.extend(le16(6));
        for (tag, typ, count, value) in [
            (T_WIDTH, 4u16, 1u32, w as u32),
            (T_HEIGHT, 4, 1, h as u32),
            (T_BITS, 4, 1, bits as u32),
            (T_DATA_OFFSET, 4, 1, data_at as u32),
            (T_DATA_BYTES, 4, 1, data.len() as u32),
            (T_BLACK, 3, n_black as u32, black_at as u32),
        ] {
            tiff.extend(le16(tag));
            tiff.extend(le16(typ));
            tiff.extend(le32(count));
            tiff.extend(le32(value));
        }
        tiff.extend(le32(0));
        assert_eq!(tiff.len(), black_at);
        for _ in 0..n_black {
            tiff.extend(le16(BLACK));
        }
        tiff.resize(data_at, 0);
        tiff.extend(data);
        // The file: the header, the directory, then the three parts.
        let mut f = b"FUJIFILMCCD-RAW 0201FF393103".to_vec();
        f.resize(28, 0);
        f.extend_from_slice(b"X-Test");
        f.resize(60, 0);
        f.extend_from_slice(b"0100");
        f.resize(84, 0);
        let jpeg_off = 148usize;
        let rec_off = jpeg_off + jpg.len();
        let cfa_off = rec_off + block.len();
        for v in [
            jpeg_off,
            jpg.len(),
            rec_off,
            block.len(),
            cfa_off,
            tiff.len(),
        ] {
            f.extend((v as u32).to_be_bytes());
        }
        f.resize(jpeg_off, 0);
        f.extend(jpg);
        f.extend(block);
        f.extend(tiff);
        f
    }

    #[test]
    fn the_file_is_read_as_it_says() {
        let f = make_raf(96, 64, true, 14, 1, false);
        let raw = read_raf(&f).unwrap();
        assert_eq!((raw.plane.w, raw.plane.h), (96, 64));
        assert_eq!(raw.plane.data, mosaic_of(96, 64, true));
        assert_eq!(raw.black, [BLACK as f64; 4]);
        assert_eq!(raw.crop, (12, 12, 60, 92));
        assert_eq!(raw.xtrans, Some(XTRANS), "the cell is listed last first");
        assert_eq!(raw.cfa, XTRANS_CLASSES);
        assert!(raw.white <= 16383.0 && raw.white > 12000.0, "{}", raw.white);
        let bayer = read_raf(&make_raf(96, 64, false, 16, 1, false)).unwrap();
        assert_eq!(bayer.xtrans, None);
        assert_eq!(bayer.black, [BLACK as f64; 4]);
        // 12 bits, packed: the samples at a quarter, and the white within 4095.
        let packed = read_raf(&make_raf(96, 64, true, 12, 1, false)).unwrap();
        let want: Vec<u16> = mosaic_of(96, 64, true).iter().map(|v| v / 4).collect();
        assert_eq!(packed.plane.data, want);
        assert!(packed.white <= 4095.0, "{}", packed.white);
    }

    #[test]
    fn x_trans_and_bayer_pictures_come_out_as_the_camera_s_jpeg() {
        for xtrans in [true, false] {
            let f = make_raf(400, 300, xtrans, 14, 1, false);
            let img = decode_raf(&f).unwrap();
            assert_eq!((img.w, img.h), (384, 284));
            let mut worst = 0f64;
            for (x, y) in [(40, 40), (190, 140), (340, 240), (100, 240), (300, 40)] {
                let want = apply(M, scene(x + 12, y + 12, 400, 300)).map(|v| encode_srgb(v) as f64);
                let got = img.get(x, y);
                for c in 0..3 {
                    worst = worst.max((got[c] as f64 - want[c]).abs());
                }
            }
            assert!(worst < 16.0, "xtrans {xtrans}: {worst}");
        }
    }

    #[test]
    fn the_camera_s_orientation_turns_the_picture() {
        let img = decode_raf(&make_raf(96, 64, false, 16, 6, false)).unwrap();
        assert_eq!((img.w, img.h), (48, 80));
    }

    #[test]
    fn data_in_an_unknown_form_says_so() {
        let f = make_raf(96, 64, true, 14, 1, true);
        let e = decode_raf(&f).unwrap_err().to_string();
        assert!(e.contains("can't be read yet"), "{e}");
    }

    #[test]
    fn damaged_files_are_errors_not_crashes() {
        let f = make_raf(64, 48, true, 14, 1, false);
        for cut in (16..f.len()).step_by(97) {
            let _ = decode_raf(&f[..cut]);
        }
        let mut g = f.clone();
        for (i, b) in g[84..108].iter_mut().enumerate() {
            *b = (i * 31) as u8;
        }
        assert!(decode_raf(&g).is_err());
    }
}
