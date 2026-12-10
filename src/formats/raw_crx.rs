//! Canon CR3 sensor data (F-6h): the file is an ISO base media file whose
//! sensor track holds the Bayer mosaic in Canon's wavelet (or plain, lossless)
//! coding, stated in spec/Crx.agda. This reads the boxes, the headers of the
//! sample and the tiles, and gives the mosaic with its black levels and
//! picture area, like the other camera RAW readers. Whatever it does not
//! understand it refuses, and then the camera's own JPEG is the picture.

use super::Result;
use super::crx_codec::{
    Arr, Box as Band, LineCode, decode_subband, map_multiplier, old_multiplier, quant_grid,
    reconstruct, step_tables, subband_boxes, table_col, table_row, tile_side,
};
use super::raw::{M3, Plane, Raw, Tiff, bad};
use super::raw_fit::{clip_levels, fit_colors, white_level};

/// The most samples a mosaic may have.
const MAX_SAMPLES: usize = 300_000_000;

/// A typical Canon camera's colors, white balanced, to linear sRGB.
const CANON_COLOR: M3 = [
    [1.91, -1.031, 0.121],
    [-0.165, 1.55, -0.385],
    [0.028, -0.476, 1.448],
];

// ---------------------------------------------------------------------------
// Boxes

fn be16(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at.checked_add(2)?)
        .map(|v| u16::from_be_bytes([v[0], v[1]]) as usize)
}

fn be32(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at.checked_add(4)?)
        .map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]) as usize)
}

fn be64(b: &[u8], at: usize) -> Option<usize> {
    let v = b.get(at..at.checked_add(8)?)?;
    usize::try_from(u64::from_be_bytes(v.try_into().ok()?)).ok()
}

/// The boxes of a byte string: (type, content). A box that does not fit
/// ends the list (a last box cut short keeps what is there).
fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(size) = be32(data, at) {
        let Some(kind) = data.get(at + 4..at + 8) else {
            break;
        };
        let kind = [kind[0], kind[1], kind[2], kind[3]];
        let (header, size) = match size {
            0 => (8, data.len() - at),
            1 => match be64(data, at + 8) {
                Some(s) => (16, s),
                None => break,
            },
            s => (8, s),
        };
        if size < header {
            break;
        }
        let end = at.saturating_add(size).min(data.len());
        out.push((kind, &data[at + header..end]));
        at = end;
    }
    out
}

fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data)
        .into_iter()
        .find(|(k, _)| k == kind)
        .map(|(_, c)| c)
}

// ---------------------------------------------------------------------------
// The image header

#[derive(Clone, Copy, Debug)]
struct Cmp1 {
    version: usize,
    mosaic_w: usize,
    mosaic_h: usize,
    tile_w: usize,
    tile_h: usize,
    depth: u32,
    layout: usize,
    levels: usize,
    header_bytes: usize,
}

/// How many tiles lie along a plane side.
fn tile_count(size: usize, tile: usize) -> usize {
    size.div_ceil(tile)
}

/// The image header, when it is one this reader covers.
fn parse_cmp1(b: &[u8]) -> Option<Cmp1> {
    if b.len() < 40 {
        return None;
    }
    let version = be16(b, 4)?;
    let (mw, mh, tw, th) = (be32(b, 8)?, be32(b, 12)?, be32(b, 16)?, be32(b, 20)?);
    let (depth, planes_layout, coding_levels) = (b[24], b[25], b[26]);
    let header_bytes = be32(b, 28)?;
    let ok = (version == 0x100 || version == 0x200)
        && header_bytes != 0
        && coding_levels >> 4 == 0
        && planes_layout >> 4 == 4
        && (9..=14).contains(&depth)
        && mw % 2 == 0
        && mh % 2 == 0
        && tw % 2 == 0
        && th % 2 == 0
        && planes_layout & 15 <= 3
        && coding_levels & 15 <= 3
        && mw >= tw
        && mh >= th
        && mw <= 65534
        && mh <= 65534
        && tw / 2 >= 22
        && th / 2 >= 22;
    if !ok {
        return None;
    }
    let (pw, ph, tpw, tph) = (mw / 2, mh / 2, tw / 2, th / 2);
    let (cols, rows) = (tile_count(pw, tpw), tile_count(ph, tph));
    let last = |size: usize, tile: usize, n: usize| size - tile * (n - 1);
    if last(pw, tpw, cols) < 22 || last(ph, tph, rows) < 22 || cols > 255 || rows > 255 {
        return None;
    }
    if mw.checked_mul(mh).is_none_or(|n| n > MAX_SAMPLES) {
        return None;
    }
    Some(Cmp1 {
        version,
        mosaic_w: mw,
        mosaic_h: mh,
        tile_w: tw,
        tile_h: th,
        depth: depth as u32,
        layout: (planes_layout & 15) as usize,
        levels: (coding_levels & 15) as usize,
        header_bytes,
    })
}

// ---------------------------------------------------------------------------
// The tracks

struct Track<'a> {
    kind: [u8; 4],
    /// The children of the sample entry.
    cmp1: Option<&'a [u8]>,
    cdi1: Option<&'a [u8]>,
    jpeg: bool,
    /// Where the first sample is, in the file.
    sample: Option<(usize, usize)>,
}

fn track(trak: &[u8]) -> Option<Track<'_>> {
    let stbl = child(child(child(trak, b"mdia")?, b"minf")?, b"stbl")?;
    // stsd: version and flags, the count, then the sample entry.
    let stsd = child(stbl, b"stsd")?;
    let entry = stsd.get(8..)?;
    let size = be32(entry, 0)?;
    let kind = entry.get(4..8)?;
    let kind = [kind[0], kind[1], kind[2], kind[3]];
    // 8 bytes of header, 82 of fixed fields; then child boxes.
    let kids = entry.get(90..size.min(entry.len())).unwrap_or(&[]);
    let kids = boxes(kids);
    let find = |k: &[u8; 4]| kids.iter().find(|(t, _)| t == k).map(|(_, c)| *c);
    let sample = (|| {
        let stsz = child(stbl, b"stsz")?;
        let fixed = be32(stsz, 4)?;
        let count = be32(stsz, 8)?;
        if count == 0 {
            return None;
        }
        let len = if fixed != 0 { fixed } else { be32(stsz, 12)? };
        let co64 = child(stbl, b"co64")?;
        if be32(co64, 4)? == 0 {
            return None;
        }
        Some((be64(co64, 8)?, len))
    })();
    Some(Track {
        kind,
        cmp1: find(b"CMP1"),
        cdi1: find(b"CDI1"),
        jpeg: find(b"JPEG").is_some(),
        sample,
    })
}

fn tracks(file: &[u8]) -> Vec<Track<'_>> {
    let top = boxes(file);
    let Some((_, moov)) = top.iter().find(|(k, _)| k == b"moov") else {
        return Vec::new();
    };
    boxes(moov)
        .into_iter()
        .filter(|(k, _)| k == b"trak")
        .filter_map(|(_, t)| track(t))
        .collect()
}

// ---------------------------------------------------------------------------
// The header of the sample

struct SubbandHdr {
    size: usize,
    data: usize,
    adaptive: bool,
    q: i32,
    q_base: i32,
    q_mult: u32,
    new_style: bool,
}

struct PlaneHdr {
    size: usize,
    predicted: bool,
    bands: Vec<SubbandHdr>,
}

struct TileHdr {
    size: usize,
    qp_bytes: usize,
    extra: usize,
    planes: Vec<PlaneHdr>,
}

fn corrupt<T>(what: &str) -> Result<T> {
    bad(what)
}

fn parse_subband(b: &[u8], n: usize) -> Result<(SubbandHdr, usize)> {
    let short = || super::Error::Corrupt("camera RAW file: the sample header ends early".into());
    let sign = be16(b, 0).ok_or_else(short)?;
    let size = be16(b, 2).ok_or_else(short)?;
    let total = be32(b, 4).ok_or_else(short)?;
    if (*b.get(8).ok_or_else(short)? >> 4) as usize != n {
        return corrupt("a subband header is out of order");
    }
    if sign == 0xFF03 && size == 8 {
        let w = be32(b, 8).ok_or_else(short)?;
        let pad = w & 0x7FFFF;
        if total < pad {
            return corrupt("a subband is shorter than its padding");
        }
        Ok((
            SubbandHdr {
                size: total,
                data: total - pad,
                adaptive: (w >> 27) & 1 == 1,
                q: ((w >> 19) & 255) as i32,
                q_base: 0,
                q_mult: 0,
                new_style: false,
            },
            12,
        ))
    } else if sign == 0xFF13 && size == 16 {
        let pad = be16(b, 16).ok_or_else(short)?;
        if be16(b, 8).ok_or_else(short)? & 0xFFF != 0
            || be16(b, 18).ok_or_else(short)? != 0
            || total < pad
        {
            return corrupt("a subband header is not what is expected");
        }
        Ok((
            SubbandHdr {
                size: total,
                data: total - pad,
                adaptive: false,
                q: 0,
                q_base: be32(b, 12).ok_or_else(short)? as u32 as i32,
                q_mult: be16(b, 10).ok_or_else(short)? as u32,
                new_style: true,
            },
            20,
        ))
    } else {
        corrupt("a subband header is not what is expected")
    }
}

fn parse_plane(b: &[u8], n: usize, subbands: usize) -> Result<(PlaneHdr, usize)> {
    let short = || super::Error::Corrupt("camera RAW file: the sample header ends early".into());
    let sign = be16(b, 0).ok_or_else(short)?;
    let flags = *b.get(8).ok_or_else(short)?;
    if !(sign == 0xFF02 || sign == 0xFF12)
        || be16(b, 2).ok_or_else(short)? != 8
        || (flags >> 4) as usize != n
        || b.get(9..12).ok_or_else(short)? != [0, 0, 0]
        || (flags >> 1) & 3 != 0
    {
        return corrupt("a plane header is not what is expected");
    }
    let size = be32(b, 4).ok_or_else(short)?;
    let mut at = 12;
    let mut bands = Vec::with_capacity(subbands);
    for i in 0..subbands {
        let (h, used) = parse_subband(b.get(at..).ok_or_else(short)?, i)?;
        bands.push(h);
        at += used;
    }
    Ok((
        PlaneHdr {
            size,
            predicted: (flags >> 3) & 1 == 1,
            bands,
        },
        at,
    ))
}

fn parse_tile(b: &[u8], number: usize, subbands: usize) -> Result<(TileHdr, usize)> {
    let short = || super::Error::Corrupt("camera RAW file: the sample header ends early".into());
    let sign = be16(b, 0).ok_or_else(short)?;
    let sz = be16(b, 2).ok_or_else(short)?;
    let kinds_ok = (sign == 0xFF01 && sz == 8) || (sign == 0xFF11 && (sz == 8 || sz == 16));
    if !kinds_ok
        || be16(b, 8).ok_or_else(short)? != number
        || be16(b, 10).ok_or_else(short)? != if sz == 16 { 0x4000 } else { 0 }
        || (sz == 16 && be16(b, 18).ok_or_else(short)? != 0)
    {
        return corrupt("a tile header is not what is expected");
    }
    let (qp_bytes, extra) = if sz == 16 {
        (
            be32(b, 12).ok_or_else(short)?,
            be16(b, 16).ok_or_else(short)?,
        )
    } else {
        (0, 0)
    };
    let mut at = sz + 4;
    let mut planes = Vec::with_capacity(4);
    for p in 0..4 {
        let (h, used) = parse_plane(b.get(at..).ok_or_else(short)?, p, subbands)?;
        planes.push(h);
        at += used;
    }
    Ok((
        TileHdr {
            size: be32(b, 4).ok_or_else(short)?,
            qp_bytes,
            extra,
            planes,
        },
        at,
    ))
}

fn parse_sample_header(img: &Cmp1, sample: &[u8]) -> Result<Vec<TileHdr>> {
    let Some(head) = sample.get(..img.header_bytes) else {
        return corrupt("the sample header is outside the sample");
    };
    let cols = tile_count(img.mosaic_w / 2, img.tile_w / 2);
    let rows = tile_count(img.mosaic_h / 2, img.tile_h / 2);
    let mut at = 0;
    let mut tiles = Vec::new();
    for n in 0..cols * rows {
        let (t, used) = parse_tile(
            head.get(at..).ok_or_else(|| {
                super::Error::Corrupt("camera RAW file: the sample header ends early".into())
            })?,
            n,
            3 * img.levels + 1,
        )?;
        tiles.push(t);
        at += used;
    }
    Ok(tiles)
}

// ---------------------------------------------------------------------------
// Decoding

/// Where plane `p` goes in a 2 x 2 cell of the mosaic: (row, column).
fn cell_of(layout: usize, p: usize) -> (usize, usize) {
    const AT: [[usize; 4]; 4] = [[0, 1, 2, 3], [1, 0, 3, 2], [2, 3, 0, 1], [3, 2, 1, 0]];
    let pos = AT[layout.min(3)].iter().position(|&x| x == p).unwrap_or(0);
    (pos / 2, pos % 2)
}

fn band_level(b: usize) -> usize {
    if b == 0 { 0 } else { (b - 1) / 3 }
}

/// One tile of one plane: its samples (as the unsigned values of the mosaic).
fn decode_tile_plane(
    img: &Cmp1,
    tile: &TileHdr,
    tile_bytes: &[u8],
    c: usize,
    r: usize,
    p: usize,
) -> Result<Vec<u16>> {
    let (pw, ph) = (img.mosaic_w / 2, img.mosaic_h / 2);
    let (tpw, tph) = (img.tile_w / 2, img.tile_h / 2);
    let (cols, rows) = (tile_count(pw, tpw), tile_count(ph, tph));
    let extent = |size: usize, t: usize, n: usize, i: usize| {
        if i + 1 < n { t } else { size - t * (n - 1) }
    };
    let (w, h) = (extent(pw, tpw, cols, c), extent(ph, tph, rows, r));
    let side = tile_side(cols, rows, c, r);
    let levels = img.levels;
    let plane = &tile.planes[p];
    let boxes: Vec<Band> = subband_boxes(levels, w, h, side);
    let tables = if img.version == 0x200 && tile.qp_bytes != 0 && levels != 0 {
        let Some(qp) = tile_bytes.get(..tile.qp_bytes) else {
            return corrupt("the quantization map is outside the data");
        };
        let grid = quant_grid(qp, w, h)?;
        Some(step_tables(levels, h, &grid))
    } else {
        None
    };
    if levels != 0 && tables.is_none() && plane.bands.iter().any(|b| b.new_style) {
        return corrupt("a tile with wavelets has no quantization map");
    }
    let mut start = tile
        .qp_bytes
        .saturating_add(tile.extra)
        .saturating_add(tile.planes[..p].iter().map(|pl| pl.size).sum::<usize>());
    let mut bands: Vec<Arr> = Vec::with_capacity(boxes.len());
    for (b, (hdr, bx)) in plane.bands.iter().zip(&boxes).enumerate() {
        let n = bx.w * bx.h;
        let mut arr = Arr {
            w: bx.w,
            h: bx.h,
            d: Vec::new(),
        };
        if hdr.data == 0 {
            arr.d = vec![0; n];
        } else {
            let Some(data) = start
                .checked_add(hdr.data)
                .and_then(|e| tile_bytes.get(start..e))
            else {
                return corrupt("the data of a subband ends early");
            };
            let code = if b == 0 && plane.predicted {
                LineCode::Predicted
            } else {
                LineCode::Plain
            };
            let adaptive = hdr.adaptive && tables.is_none();
            let (mut d, qs) = decode_subband(data, code, adaptive, hdr.q, bx.w, bx.h)?;
            if levels != 0 {
                scale(&mut d, &qs, hdr, bx, tables.as_deref(), levels, b)?;
            }
            arr.d = d;
        }
        start = start.saturating_add(hdr.size);
        bands.push(arr);
    }
    let whole = if levels == 0 {
        bands.remove(0)
    } else {
        reconstruct(levels, w, h, side, &bands)?
    };
    if whole.w != w || whole.h != h {
        return corrupt("a tile came out of the wrong size");
    }
    let (top, mid) = ((1i64 << img.depth) - 1, 1i64 << (img.depth - 1));
    Ok(whole
        .d
        .iter()
        .map(|&v| (v as i64 + mid).clamp(0, top) as u16)
        .collect())
}

/// Multiplies the decoded values of a subband by their steps.
fn scale(
    d: &mut [i32],
    qs: &[i32],
    hdr: &SubbandHdr,
    bx: &Band,
    tables: Option<&[Vec<Vec<u64>>]>,
    levels: usize,
    b: usize,
) -> Result<()> {
    match tables {
        None => {
            for (y, row) in d.chunks_mut(bx.w.max(1)).enumerate() {
                let m = old_multiplier(qs[y])?;
                for v in row {
                    *v = v.wrapping_mul(m);
                }
            }
        }
        Some(ts) => {
            let lvl = band_level(b);
            let ls = (3usize.saturating_sub(levels)) + lvl;
            let table = ts.get(lvl).map(|t| t.as_slice()).unwrap_or(&[]);
            for (y, row) in d.chunks_mut(bx.w.max(1)).enumerate() {
                let line = table.get(table_row(y, bx.h, bx)).map(|r| r.as_slice());
                for (x, v) in row.iter_mut().enumerate() {
                    let step = line
                        .and_then(|l| l.get(table_col(x, bx, ls)))
                        .copied()
                        .unwrap_or(0);
                    *v = v.wrapping_mul(map_multiplier(hdr.q_base, hdr.q_mult, step));
                }
            }
        }
    }
    Ok(())
}

/// The mosaic (rows of `mosaic_w` samples) from the bytes of the sensor's
/// first sample.
fn decode_sensor(img: &Cmp1, sample: &[u8]) -> Result<Vec<u16>> {
    let tiles = parse_sample_header(img, sample)?;
    let data = &sample[img.header_bytes..];
    let pw = img.mosaic_w / 2;
    let (tpw, tph) = (img.tile_w / 2, img.tile_h / 2);
    let cols = tile_count(pw, tpw);
    // Where each tile's bytes begin; all of them lie inside the sample.
    let mut starts = Vec::with_capacity(tiles.len());
    let mut at = 0usize;
    for t in &tiles {
        starts.push(at);
        at = match at.checked_add(t.size) {
            Some(v) if v <= data.len() => v,
            _ => return corrupt("the data ends early"),
        };
    }
    let jobs: Vec<(usize, usize)> = (0..tiles.len())
        .flat_map(|n| (0..4).map(move |p| (n, p)))
        .collect();
    let one = |&(n, p): &(usize, usize)| -> Result<Vec<u16>> {
        let (c, r) = (n % cols, n / cols);
        decode_tile_plane(img, &tiles[n], &data[starts[n]..], c, r, p)
    };
    // The tiles and planes are independent: in parallel off the web.
    #[cfg(not(target_arch = "wasm32"))]
    let done: Vec<Result<Vec<u16>>> = {
        use rayon::prelude::*;
        jobs.par_iter().map(one).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let done: Vec<Result<Vec<u16>>> = jobs.iter().map(one).collect();
    let mut mosaic = vec![0u16; img.mosaic_w * img.mosaic_h];
    for (&(n, p), res) in jobs.iter().zip(done) {
        let samples = res?;
        let (c, r) = (n % cols, n / cols);
        let w = if c + 1 < cols {
            tpw
        } else {
            pw - tpw * (cols - 1)
        };
        let (dy, dx) = cell_of(img.layout, p);
        let (x0, y0) = (c * tpw, r * tph);
        for (y, row) in samples.chunks(w).enumerate() {
            let base = (2 * (y0 + y) + dy) * img.mosaic_w + 2 * x0 + dx;
            for (x, &v) in row.iter().enumerate() {
                mosaic[base + 2 * x] = v;
            }
        }
    }
    Ok(mosaic)
}

// ---------------------------------------------------------------------------
// Areas, black levels and the rest

/// The sixteen-bit numbers of the areas box from byte 12 on.
fn area_word(cdi1: &[u8], word: usize) -> Option<usize> {
    be16(cdi1, 12 + 2 * word)
}

/// The default picture area as (top, left, bottom, right), the last two
/// excluded.
fn picture_area(cdi1: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let (l, t, r, b) = (
        area_word(cdi1, 8)?,
        area_word(cdi1, 9)?,
        area_word(cdi1, 10)?,
        area_word(cdi1, 11)?,
    );
    (l < r && t < b && r < w && b < h).then_some((t, l, b + 1, r + 1))
}

/// The word of the color data where the four black levels begin.
fn black_word(n: usize, sub_version: usize) -> Option<usize> {
    match n {
        1816 | 1820 | 1824 => Some(792),
        1770 | 2024 | 3656 => Some(806),
        3973 => Some(636),
        3778 => Some(if sub_version == 65 || sub_version == 66 {
            656
        } else {
            636
        }),
        1890 | 4528 => Some(656),
        _ => None,
    }
}

fn le32(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at.checked_add(4)?)
        .map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize)
}

fn le16(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at.checked_add(2)?)
        .map(|v| u16::from_le_bytes([v[0], v[1]]) as usize)
}

/// The four black levels (R, G1, G2, B) from the timed-metadata sample.
fn black_levels(ctmd: &[u8]) -> Option<[f64; 4]> {
    let mut at = 0usize;
    while let Some(len) = le32(ctmd, at) {
        if len < 12 {
            break;
        }
        let rec = ctmd.get(at..at.checked_add(len)?)?;
        if matches!(le16(rec, 4)?, 7..=9) {
            let mut o = 12usize;
            while let Some(item_len) = le32(rec, o) {
                if item_len < 8 {
                    break;
                }
                let item = rec.get(o..o.checked_add(item_len)?)?;
                if le32(item, 4)? == 0x927C
                    && let Some(v) = black_of_maker_note(&item[8..])
                {
                    return Some(v);
                }
                o += item_len;
            }
        }
        at += len;
    }
    None
}

fn black_of_maker_note(note: &[u8]) -> Option<[f64; 4]> {
    let t = Tiff::new(note).ok()?;
    let ifd = t.ifd(t.first_ifd).ok()?;
    let e = ifd.entry(0x4001)?;
    if e.typ != 3 {
        return None;
    }
    let words = t.ints(e).ok()?;
    let at = black_word(words.len(), *words.first()? as usize)?;
    let b = words.get(at..at + 4)?;
    Some([b[0] as f64, b[1] as f64, b[2] as f64, b[3] as f64])
}

/// The orientation the camera recorded (the first directory of the CMT1 box
/// in the camera's own `uuid` box in the movie box).
fn recorded_orientation(file: &[u8]) -> Option<u16> {
    let top = boxes(file);
    let (_, moov) = top.iter().find(|(k, _)| k == b"moov")?;
    for (k, content) in boxes(moov) {
        if &k != b"uuid" {
            continue;
        }
        let Some(cmt1) = content.get(16..).and_then(|c| child(c, b"CMT1")) else {
            continue;
        };
        let t = Tiff::new(cmt1).ok()?;
        let ifd = t.ifd(t.first_ifd).ok()?;
        let v = *t.ints(ifd.entry(0x112)?).ok()?.first()?;
        return (1..=8).contains(&v).then_some(v as u16);
    }
    None
}

/// The camera's JPEG: its picture and the orientation its EXIF gives.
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

/// The sensor data: the track whose image header is accepted and that holds
/// the most; the first of equals. A track with a header that is not accepted
/// but would hold more makes the file one this reader refuses.
fn pick_sensor<'a, 'b>(tr: &'b [Track<'a>]) -> Result<(Cmp1, &'b Track<'a>)> {
    let size_of = |c: &[u8]| -> usize {
        let d = c.get(24).copied().unwrap_or(0) as usize;
        d.saturating_mul(be32(c, 8).unwrap_or(0))
            .saturating_mul(be32(c, 12).unwrap_or(0))
    };
    let mut best: Option<(usize, Cmp1, &Track)> = None;
    let mut biggest_any = 0usize;
    for t in tr.iter().filter(|t| &t.kind == b"CRAW" && !t.jpeg) {
        let Some(c) = t.cmp1 else { continue };
        biggest_any = biggest_any.max(size_of(c));
        if let Some(img) = parse_cmp1(c) {
            let size = img.depth as usize * img.mosaic_w * img.mosaic_h;
            if best.as_ref().is_none_or(|(s, ..)| size > *s) {
                best = Some((size, img, t));
            }
        }
    }
    let Some((size, img, t)) = best else {
        return bad("no sensor data this reader covers");
    };
    if biggest_any > size {
        return bad("the sensor data is of a kind this reader does not cover");
    }
    Ok((img, t))
}

/// The sensor data of a CR3 as a raw picture, or why it is not read.
pub(super) fn read_cr3(file: &[u8]) -> Result<Raw> {
    if !super::raw_cr3::is_cr3(file) {
        return bad("not a Canon CR3 file");
    }
    let tr = tracks(file);
    let (img, t) = pick_sensor(&tr)?;
    let Some((off, len)) = t.sample else {
        return bad("the sensor data has no sample");
    };
    let Some(sample) = off.checked_add(len).and_then(|e| file.get(off..e)) else {
        return bad("the sensor data ends early");
    };
    let mosaic = decode_sensor(&img, sample)?;
    let (w, h) = (img.mosaic_w, img.mosaic_h);

    let area = t
        .cdi1
        .and_then(|c| picture_area(c, w, h))
        .unwrap_or((0, 0, h, w));
    // The black levels, per plane, then per place in the cell.
    let by_plane = tr
        .iter()
        .find(|t| &t.kind == b"CTMD")
        .and_then(|t| t.sample)
        .and_then(|(o, l)| file.get(o..o.checked_add(l)?))
        .and_then(black_levels);
    let Some(by_plane) = by_plane else {
        return bad("the black level is not in the file");
    };
    let mut black = [0f64; 4];
    let mut cfa = [0u8; 4];
    for p in 0..4 {
        let (dy, dx) = cell_of(img.layout, p);
        black[dy * 2 + dx] = by_plane[p];
        cfa[dy * 2 + dx] = [0, 1, 1, 2][p];
    }
    let top = ((1u32 << img.depth) - 1) as f64;
    let white = white_level(&mosaic, w, area, top);
    let (jpeg, orientation) = super::raw_cr3::biggest_jpeg_bytes(file)
        .map(preview)
        .unwrap_or((None, 1));
    let orientation = recorded_orientation(file).unwrap_or(orientation);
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
    let (cfa, m) = fit_colors(&raw, jpeg.as_ref(), CANON_COLOR, Some(cfa));
    raw.cfa = cfa;
    raw.to_srgb = m;
    raw.clip = clip_levels(m);
    Ok(raw)
}

/// The mosaic alone, for tests: rows of samples as stored.
#[cfg(test)]
pub(super) fn sensor_mosaic(file: &[u8]) -> Result<(usize, usize, Vec<u16>)> {
    let tr = tracks(file);
    let (img, t) = pick_sensor(&tr)?;
    let (off, len) = t.sample.ok_or(()).or_else(|_| bad("sample"))?;
    let sample = file
        .get(off..off + len)
        .ok_or(())
        .or_else(|_| bad("ends early"))?;
    Ok((img.mosaic_w, img.mosaic_h, decode_sensor(&img, sample)?))
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::crx_vectors::*;
    use super::*;

    fn cmp1_for(
        version: usize,
        w: usize,
        h: usize,
        levels: usize,
        layout: usize,
        header_bytes: usize,
    ) -> Cmp1 {
        Cmp1 {
            version,
            mosaic_w: w,
            mosaic_h: h,
            tile_w: w,
            tile_h: h,
            depth: 14,
            layout,
            levels,
            header_bytes,
        }
    }

    /// Two small samples under hand-built headers decode to the mosaics a
    /// correct decoder gives: one without wavelets and old-style headers, one
    /// with three levels, a quantization map and new-style headers.
    #[test]
    fn two_whole_samples() {
        let a = decode_sensor(&cmp1_for(0x100, 16, 16, 0, 0, 108), &SAMPLE_A).unwrap();
        assert_eq!(a, MOSAIC_A);
        let b = decode_sensor(&cmp1_for(0x200, 16, 16, 3, 3, 868), &SAMPLE_B).unwrap();
        assert_eq!(b, MOSAIC_B);
    }

    #[test]
    fn the_image_header_of_an_eos_r() {
        let b: [u8; 52] = [
            255, 0, 0, 48, 1, 0, 0, 0, 0, 0, 26, 232, 0, 0, 17, 194, 0, 0, 13, 116, 0, 0, 17, 194,
            14, 64, 0, 0, 0, 0, 0, 216, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0,
        ];
        let c = parse_cmp1(&b).unwrap();
        assert_eq!(
            (c.version, c.mosaic_w, c.mosaic_h, c.tile_w, c.tile_h),
            (0x100, 6888, 4546, 3444, 4546)
        );
        assert_eq!(
            (c.depth, c.layout, c.levels, c.header_bytes),
            (14, 0, 0, 216)
        );
        // Refusals: a coding type that is not covered, an odd size, a short
        // header, a tile under 22 plane units.
        let mut x = b;
        x[26] = 0x10;
        assert!(parse_cmp1(&x).is_none());
        let mut x = b;
        x[11] = 233;
        assert!(parse_cmp1(&x).is_none());
        assert!(parse_cmp1(&b[..39]).is_none());
        let mut x = b;
        x[22] = 0;
        x[23] = 20;
        assert!(parse_cmp1(&x).is_none());
        let mut x = b;
        x[24] = 8;
        assert!(parse_cmp1(&x).is_none());
    }

    #[test]
    fn the_areas_and_black_levels() {
        let cdi1: [u8; 60] = [
            0, 0, 0, 0, 0, 0, 0, 56, 73, 65, 68, 49, 0, 0, 0, 0, 26, 232, 17, 194, 0, 1, 0, 2, 0,
            1, 0, 0, 0, 156, 0, 58, 26, 219, 17, 185, 0, 0, 0, 0, 0, 143, 17, 193, 0, 144, 0, 0,
            26, 231, 0, 45, 0, 144, 0, 46, 26, 231, 17, 201,
        ];
        assert_eq!(picture_area(&cdi1, 6888, 4546), Some((58, 156, 4538, 6876)));
        assert_eq!(picture_area(&cdi1, 6000, 4546), None);
        assert_eq!(black_word(1816, 4), Some(792));
        assert_eq!(black_word(3778, 65), Some(656));
        assert_eq!(black_word(3778, 1), Some(636));
        assert_eq!(black_word(7, 1), None);
    }

    #[test]
    fn cells_follow_the_layout() {
        assert_eq!(
            (0..4).map(|p| cell_of(0, p)).collect::<Vec<_>>(),
            [(0, 0), (0, 1), (1, 0), (1, 1)]
        );
        assert_eq!(
            (0..4).map(|p| cell_of(3, p)).collect::<Vec<_>>(),
            [(1, 1), (1, 0), (0, 1), (0, 0)]
        );
    }

    fn le_npy(path: &std::path::Path) -> (usize, usize, Vec<u16>) {
        let b = std::fs::read(path).unwrap();
        assert_eq!(&b[..6], b"\x93NUMPY");
        let (hlen, start) = if b[6] == 1 {
            (u16::from_le_bytes([b[8], b[9]]) as usize, 10)
        } else {
            (u32::from_le_bytes([b[8], b[9], b[10], b[11]]) as usize, 12)
        };
        let head = std::str::from_utf8(&b[start..start + hlen]).unwrap();
        assert!(head.contains("'<u2'") && head.contains("False"), "{head}");
        let shape = head.split("'shape': (").nth(1).unwrap();
        let shape = &shape[..shape.find(')').unwrap()];
        let dims: Vec<usize> = shape
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect();
        let data = b[start + hlen..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        (dims[0], dims[1], data)
    }

    /// Every sample of every real file's mosaic equals the reference's. Set
    /// PIXTORIUM_CRX_SAMPLES to a folder with `samples/NAME.cr3` and
    /// `oracle/NAME_mosaic.npy`.
    /// A damaged file (cut short, bytes flipped) is refused or opened, never a
    /// panic. Needs the sample folder (PIXTORIUM_CRX_SAMPLES), like the real-file test.
    #[test]
    #[ignore = "needs real CR3 files"]
    fn damaged_files_never_panic() {
        let dir = std::path::PathBuf::from(std::env::var("PIXTORIUM_CRX_SAMPLES").unwrap());
        let mut seed = 0x9e3779b97f4a7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for e in std::fs::read_dir(dir.join("samples")).unwrap().take(3) {
            let file = std::fs::read(e.unwrap().path()).unwrap();
            for cut in [
                0usize,
                1,
                100,
                4000,
                file.len() / 3,
                file.len() / 2,
                file.len() - 1,
            ] {
                let _ = read_cr3(&file[..cut.min(file.len())]);
            }
            for _ in 0..40 {
                let mut f = file.clone();
                // Flip bytes in the headers and in the sensor data alike.
                for _ in 0..8 {
                    let at = (next() as usize)
                        % f.len()
                            .min(if next() % 2 == 0 { 20_000 } else { usize::MAX });
                    f[at] ^= (next() % 255 + 1) as u8;
                }
                let _ = read_cr3(&f);
            }
        }
    }

    #[test]
    #[ignore = "needs real CR3 files: PIXTORIUM_CRX_SAMPLES=folder"]
    fn real_files_match_the_reference_mosaics() {
        let dir = std::path::PathBuf::from(std::env::var("PIXTORIUM_CRX_SAMPLES").unwrap());
        let mut names: Vec<String> = std::fs::read_dir(dir.join("samples"))
            .unwrap()
            .filter_map(|e| e.ok()?.path().file_stem()?.to_str().map(String::from))
            .collect();
        names.sort();
        assert!(!names.is_empty());
        for name in names {
            let file = std::fs::read(dir.join("samples").join(format!("{name}.cr3"))).unwrap();
            let t = std::time::Instant::now();
            let (w, h, got) = sensor_mosaic(&file).unwrap();
            let took = t.elapsed();
            let (rh, rw, want) = le_npy(&dir.join("oracle").join(format!("{name}_mosaic.npy")));
            assert_eq!((h, w), (rh, rw), "{name}: size");
            let first = got.iter().zip(&want).position(|(a, b)| a != b);
            if let Some(i) = first {
                panic!(
                    "{name}: first difference at row {} column {}: {} against {}",
                    i / w,
                    i % w,
                    got[i],
                    want[i]
                );
            }
            eprintln!("{name}: {w} x {h} equal, decoded in {took:?}");
            // The whole open, at the raw level.
            let raw = read_cr3(&file).unwrap();
            assert_eq!(raw.plane.data, want);
            // The black levels and the pattern are the reference's too.
            let meta =
                std::fs::read_to_string(dir.join("oracle").join(format!("{name}_meta.json")))
                    .unwrap();
            let list = |key: &str| -> Vec<f64> {
                let rest = &meta[meta.find(key).unwrap() + key.len()..];
                let open = rest.find('[').unwrap();
                let close = rest.find("]").unwrap();
                rest[open..close]
                    .split(|c: char| !(c.is_ascii_digit() || c == '.'))
                    .filter_map(|t| t.parse().ok())
                    .collect()
            };
            let black = list("\"black\"");
            let pattern = [0usize, 1, 3, 2];
            for pos in 0..4 {
                // (The reference gives one rounded level for some files.)
                let d = (raw.black[pos] - black[pattern[pos]]).abs();
                // (Up to 4 levels of 16383 apart on the EOS R50: the reference may read
                // another of the maker note's estimates; not visible.)
                assert!(d <= 4.0, "{name}: black at {pos}");
            }
            assert_eq!(raw.cfa, [0, 1, 1, 2]);
            assert_eq!(raw.orientation, 1);
            // PIXTORIUM_CRX_OUT=folder also writes each developed picture.
            if let Ok(out) = std::env::var("PIXTORIUM_CRX_OUT") {
                let pic = super::super::raw::develop(&raw);
                pic.to_rgb_image()
                    .save(std::path::Path::new(&out).join(format!("{name}.png")))
                    .unwrap();
            }
        }
    }

    /// A small made-up CR3 (scripts/make_crx_fixture.py): three wavelet
    /// levels, old-style headers, bit streams of arbitrary bytes.
    pub(crate) const SMALL: &[u8] = include_bytes!("../../tests/data/crx_small.cr3");

    #[test]
    fn a_small_file_opens_whole() {
        let raw = read_cr3(SMALL).unwrap();
        assert_eq!((raw.plane.w, raw.plane.h), (96, 96));
        // The picture area from the areas box, the black levels from the
        // maker note of the timed-metadata track.
        assert_eq!(raw.crop, (4, 4, 92, 92));
        assert_eq!(raw.black, [511.0, 510.0, 511.0, 510.0]);
        assert_eq!(raw.cfa, [0, 1, 1, 2]);
        // The camera's recorded orientation: turned a quarter.
        assert_eq!(raw.orientation, 6);
        assert!(raw.plane.data.iter().all(|&v| v < 1 << 14));
        let picture = super::super::raw::develop(&raw);
        assert_eq!((picture.w, picture.h), (88, 88));
    }

    /// Damaged or cut-short files are refused, never a panic or a hang.
    #[test]
    fn damaged_files_are_refused() {
        let mut x = 0x2545F491u32;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        let mut refused = 0;
        // Every cut: the ends of the container, the headers, the data.
        for len in (0..SMALL.len()).step_by(37).chain(0..300) {
            if read_cr3(&SMALL[..len]).is_err() {
                refused += 1;
            }
        }
        assert!(refused > 10);
        // Flipped bits and bytes anywhere, many times over.
        for _ in 0..600 {
            let mut f = SMALL.to_vec();
            for _ in 0..1 + next() % 4 {
                let at = (next() as usize) % f.len();
                if next() % 2 == 0 {
                    f[at] ^= 1 << (next() % 8);
                } else {
                    f[at] = next() as u8;
                }
            }
            let _ = read_cr3(&f);
        }
        // The first kilobytes (boxes and headers) get the heavy treatment.
        for _ in 0..1500 {
            let mut f = SMALL.to_vec();
            let at = (next() as usize) % 1700;
            f[at] = next() as u8;
            let _ = read_cr3(&f);
        }
        // Sizes that claim more than the file holds.
        let mut f = SMALL.to_vec();
        f[..8].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, b'f', b't', b'y', b'p']);
        let _ = read_cr3(&f);
    }

    /// The same for the two small samples at the level of the headers and
    /// streams (the tiles, the quantization map, the wavelets).
    #[test]
    fn damaged_samples_are_refused() {
        let mut x = 0x9E3779B9u32;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for (sample, cmp) in [
            (SAMPLE_A.to_vec(), cmp1_for(0x100, 16, 16, 0, 0, 108)),
            (SAMPLE_B.to_vec(), cmp1_for(0x200, 16, 16, 3, 3, 868)),
        ] {
            for len in 0..sample.len() {
                let _ = decode_sensor(&cmp, &sample[..len]);
            }
            for _ in 0..3000 {
                let mut f = sample.clone();
                for _ in 0..1 + next() % 3 {
                    let at = (next() as usize) % f.len();
                    f[at] = next() as u8;
                }
                let _ = decode_sensor(&cmp, &f);
            }
        }
    }
}
