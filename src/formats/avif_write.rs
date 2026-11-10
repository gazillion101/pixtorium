//! Writing AVIF (F-26): the picture through the AV1 encoder, and for a
//! picture with light a second picture (the gain map) and the ISO 21496-1
//! `tmap` item that ties them, put into one file.

use super::{Error, Result, gainmap};
use crate::core::{Image, Mask};
use std::io::Cursor;
use zune_heic::zune_core::bytestream::ZCursor;
use zune_heic::{Av1Image, HeifDecoder};

/// The PQ curve's inverse: nits to a signal from 0 to 1 (10,000 nits and
/// more are 1).
fn pq_signal(nits: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 4096.0 * 128.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 4096.0 * 32.0;
    const C3: f32 = 2392.0 / 4096.0 * 32.0;
    let y = (nits.max(0.0) / 10_000.0).min(1.0).powf(M1);
    ((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2)
}

/// Encoder effort (1 slowest, 10 fastest): the speed an export waits for. The
/// browser has one thread for it, so it takes a faster setting there.
#[cfg(not(target_arch = "wasm32"))]
const SPEED: u8 = 6;
#[cfg(target_arch = "wasm32")]
const SPEED: u8 = 8;

fn bad(what: &str, e: &dyn std::fmt::Display) -> Error {
    Error::Unsupported(format!("AVIF: {what} ({e})"))
}

/// The picture (with coverage when given, and the photo's EXIF block) as an
/// AVIF at `quality` (1..100).
pub fn encode(
    img: &Image,
    alpha: Option<&Mask>,
    quality: u8,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>> {
    use image::ImageEncoder;
    if img.w == 0 || img.h == 0 || img.px.len() != img.w * img.h {
        return Err(Error::Unsupported("empty image".into()));
    }
    let mut out = Cursor::new(Vec::new());
    let mut enc = image::codecs::avif::AvifEncoder::new_with_speed_quality(
        &mut out,
        SPEED,
        quality.clamp(1, 100),
    );
    if let Some(e) = exif {
        // Refused is not a failure: the picture goes without it.
        let _ = enc.set_exif_metadata(e.to_vec());
    }
    let (raw, color) = match alpha {
        Some(a) => (
            img.px
                .iter()
                .zip(&a.data)
                .flat_map(|(p, a)| [p[0], p[1], p[2], *a])
                .collect::<Vec<u8>>(),
            image::ExtendedColorType::Rgba8,
        ),
        None => (
            img.px.iter().flatten().copied().collect(),
            image::ExtendedColorType::Rgb8,
        ),
    };
    enc.write_image(&raw, img.w as u32, img.h as u32, color)
        .map_err(|e| bad("encoding", &e))?;
    Ok(out.into_inner())
}

/// The gain map as an AVIF picture.
fn encode_map(map: &image::GrayImage) -> Result<Vec<u8>> {
    use image::ImageEncoder;
    let mut out = Cursor::new(Vec::new());
    image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut out, SPEED, 90)
        .write_image(
            map.as_raw(),
            map.width(),
            map.height(),
            image::ExtendedColorType::L8,
        )
        .map_err(|e| bad("encoding the gain map", &e))?;
    Ok(out.into_inner())
}

/// The coded pictures of an AVIF file made by the encoder: the color
/// picture and, when it has one, the alpha plane.
fn parts(bytes: &[u8]) -> Result<(Av1Image, Option<Av1Image>)> {
    let mut dec = HeifDecoder::new(ZCursor::new(bytes));
    let e = |e: zune_heic::HeicErrors| bad("reading its own file", &format!("{e:?}"));
    dec.decode_headers().map_err(e)?;
    let color = dec
        .av1_image(false)
        .map_err(e)?
        .ok_or_else(|| bad("reading its own file", &"no picture"))?;
    let alpha = dec.av1_image(true).map_err(e)?;
    Ok((color, alpha))
}

// --- boxes -----------------------------------------------------------------

fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut b = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
    b.extend_from_slice(kind);
    b.extend_from_slice(payload);
    b
}

fn full(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = (u32::from(version) << 24 | flags).to_be_bytes().to_vec();
    p.extend_from_slice(payload);
    boxed(kind, &p)
}

/// One item of the file: its type, whether it is hidden, its data and the
/// properties it has (boxes, to be listed once in the property container).
struct Item {
    id: u16,
    kind: [u8; 4],
    hidden: bool,
    data: Vec<u8>,
    props: Vec<Vec<u8>>,
}

/// The ISO 21496-1 metadata of a gain map of one channel (what F-24 reads).
fn tmap_payload(min: f32, max: f32) -> Vec<u8> {
    const D: u32 = 1_000_000;
    let u = |v: f32| {
        let mut b = ((v.max(0.0) * D as f32).round() as u32)
            .to_be_bytes()
            .to_vec();
        b.extend_from_slice(&D.to_be_bytes());
        b
    };
    let s = |v: f32| {
        let mut b = ((v * D as f32).round() as i32).to_be_bytes().to_vec();
        b.extend_from_slice(&D.to_be_bytes());
        b
    };
    let off = (gainmap::GAIN_OFFSET * 64.0).round() as u32;
    let mut b = vec![0, 0, 0, 0, 0];
    // Version 0, minimum and writer versions 0, flags: one channel, the
    // gain map is in the base's color space.
    b.push(0x40);
    b.extend(u(0.0));
    b.extend(u(max));
    b.extend(s(min));
    b.extend(s(max));
    b.extend(u(1.0));
    let frac = |n: u32, d: u32| {
        let mut x = n.to_be_bytes().to_vec();
        x.extend_from_slice(&d.to_be_bytes());
        x
    };
    b.extend(frac(off, 64));
    b.extend(frac(off, 64));
    b
}

fn ispe(w: usize, h: usize) -> Vec<u8> {
    let mut p = (w as u32).to_be_bytes().to_vec();
    p.extend_from_slice(&(h as u32).to_be_bytes());
    full(b"ispe", 0, 0, &p)
}

/// The file: its items, in the order of their numbers; the first is the
/// primary item; `groups` are (group type, entity ids) alternatives;
/// `refs` are (type, from, to ids).
fn assemble(
    brands: &[u8],
    items: &[Item],
    groups: &[(&[u8; 4], Vec<u16>)],
    refs: &[(&[u8; 4], u16, Vec<u16>)],
) -> Vec<u8> {
    // The property container, each distinct box once, and each item's
    // 1-based indexes of its properties.
    let mut container: Vec<&Vec<u8>> = Vec::new();
    let mut ipma = Vec::new();
    for it in items {
        let mut idx = Vec::new();
        for p in &it.props {
            let at = container.iter().position(|c| *c == p).unwrap_or_else(|| {
                container.push(p);
                container.len() - 1
            });
            let essential = matches!(&p[4..8], b"av1C" | b"ispe" | b"auxC");
            idx.push((at as u8 + 1) | if essential { 0x80 } else { 0 });
        }
        ipma.extend_from_slice(&it.id.to_be_bytes());
        ipma.push(idx.len() as u8);
        ipma.extend(idx);
    }
    let mut ipma_all = (items.len() as u32).to_be_bytes().to_vec();
    ipma_all.extend(ipma);
    let ipco: Vec<u8> = container.iter().flat_map(|c| c.iter().copied()).collect();
    let iprp = boxed(
        b"iprp",
        &[boxed(b"ipco", &ipco), full(b"ipma", 0, 0, &ipma_all)].concat(),
    );
    let mut infe = Vec::new();
    for it in items {
        let mut p = it.id.to_be_bytes().to_vec();
        p.extend_from_slice(&[0, 0]);
        p.extend_from_slice(&it.kind);
        p.push(0);
        infe.extend(full(b"infe", 2, u32::from(it.hidden), &p));
    }
    let mut iinf_p = (items.len() as u16).to_be_bytes().to_vec();
    iinf_p.extend(infe);
    let iinf = full(b"iinf", 0, 0, &iinf_p);
    let mut iref_p = Vec::new();
    for (kind, from, to) in refs {
        let mut p = from.to_be_bytes().to_vec();
        p.extend_from_slice(&(to.len() as u16).to_be_bytes());
        for t in to {
            p.extend_from_slice(&t.to_be_bytes());
        }
        iref_p.extend(boxed(kind, &p));
    }
    let iref = full(b"iref", 0, 0, &iref_p);
    let mut grpl_p = Vec::new();
    for (n, (kind, ids)) in groups.iter().enumerate() {
        let mut p = (1000 + n as u32).to_be_bytes().to_vec();
        p.extend_from_slice(&(ids.len() as u32).to_be_bytes());
        for i in ids {
            p.extend_from_slice(&u32::from(*i).to_be_bytes());
        }
        grpl_p.extend(full(kind, 0, 0, &p));
    }
    let grpl = boxed(b"grpl", &grpl_p);
    let hdlr = full(
        b"hdlr",
        0,
        0,
        &[&[0u8; 4][..], b"pict", &[0u8; 12], &[0]].concat(),
    );
    let pitm = full(b"pitm", 0, 0, &items[0].id.to_be_bytes());
    let ftyp = boxed(b"ftyp", brands);
    let meta = |offsets: &[u32]| {
        let mut iloc = vec![0x44, 0x00];
        iloc.extend_from_slice(&(items.len() as u16).to_be_bytes());
        for (it, off) in items.iter().zip(offsets) {
            iloc.extend_from_slice(&it.id.to_be_bytes());
            iloc.extend_from_slice(&[0, 0, 0, 1]);
            iloc.extend_from_slice(&off.to_be_bytes());
            iloc.extend_from_slice(&(it.data.len() as u32).to_be_bytes());
        }
        let mut p = hdlr.clone();
        p.extend(&pitm);
        p.extend(full(b"iloc", 0, 0, &iloc));
        p.extend(&iinf);
        if !refs.is_empty() {
            p.extend(&iref);
        }
        p.extend(&iprp);
        if !groups.is_empty() {
            p.extend(&grpl);
        }
        full(b"meta", 0, 0, &p)
    };
    let start = (ftyp.len() + meta(&vec![0; items.len()]).len() + 8) as u32;
    let mut offsets = Vec::new();
    let mut at = start;
    for it in items {
        offsets.push(at);
        at += it.data.len() as u32;
    }
    let mdat: Vec<u8> = items.iter().flat_map(|i| i.data.iter().copied()).collect();
    [ftyp, meta(&offsets), boxed(b"mdat", &mdat)].concat()
}

/// The coded picture of `a` as an item with its properties.
fn av1_item(id: u16, a: &Av1Image, hidden: bool, extra: Vec<Vec<u8>>) -> Result<Item> {
    let [tile] = &a.tiles[..] else {
        return Err(bad("its own file", &"more than one picture"));
    };
    if tile.config.len() < 4 {
        return Err(bad("its own file", &"no configuration"));
    }
    let mut props = vec![boxed(b"av1C", &tile.config), ispe(a.width, a.height)];
    props.extend(extra);
    Ok(Item {
        id,
        kind: *b"av01",
        hidden,
        data: tile.data.clone(),
        props,
    })
}

fn pixi(channels: u8) -> Vec<u8> {
    pixi_bits(channels, 8)
}

fn pixi_bits(channels: u8, bits: u8) -> Vec<u8> {
    let mut p = vec![channels];
    p.extend(std::iter::repeat_n(bits, channels as usize));
    full(b"pixi", 0, 0, &p)
}

fn nclx(a: &Av1Image) -> Option<Vec<u8>> {
    let n = a.nclx?;
    let mut p = b"nclx".to_vec();
    p.extend_from_slice(&n.primaries.to_be_bytes());
    p.extend_from_slice(&n.transfer.to_be_bytes());
    p.extend_from_slice(&n.matrix.to_be_bytes());
    p.push(if n.full_range { 0x80 } else { 0 });
    Some(boxed(b"colr", &p))
}

/// The picture as shown (`sdr`, with coverage `alpha` when it has some) and
/// its `light` as an AVIF with a gain map, or `None` when nothing is
/// brighter than the picture as shown (then `encode` does).
pub fn encode_with_light(
    sdr: &Image,
    alpha: Option<&Mask>,
    light: &[crate::depth::RgbLight],
    quality: u8,
    exif: Option<&[u8]>,
) -> Result<Option<Vec<u8>>> {
    let Some(g) = gainmap::gain_map_of(sdr, light) else {
        return Ok(None);
    };
    // The encoder's own files, taken apart.
    let (base, base_alpha) = parts(&encode(sdr, alpha, quality, None)?)?;
    let (gain, _) = parts(&encode_map(&g.map)?)?;
    let mut items = Vec::new();
    let mut refs: Vec<(&[u8; 4], u16, Vec<u16>)> = Vec::new();
    let mut base_extra = vec![pixi(3)];
    base_extra.extend(nclx(&base));
    items.push(av1_item(1, &base, false, base_extra)?);
    let mut next = 2u16;
    if let Some(a) = &base_alpha {
        let aux = full(
            b"auxC",
            0,
            0,
            b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0",
        );
        items.push(av1_item(next, a, true, vec![pixi(1), aux])?);
        refs.push((b"auxl", next, vec![1]));
        next += 1;
    }
    let gain_id = next;
    items.push(av1_item(gain_id, &gain, true, vec![pixi(1)])?);
    let tmap_id = gain_id + 1;
    items.push(Item {
        id: tmap_id,
        kind: *b"tmap",
        hidden: true,
        data: tmap_payload(g.min, g.max),
        props: vec![ispe(sdr.w, sdr.h)],
    });
    refs.push((b"dimg", tmap_id, vec![1, gain_id]));
    if let Some(e) = exif {
        let id = tmap_id + 1;
        // The block is preceded by the offset of its TIFF header (0).
        let data = [&[0u8; 4][..], e].concat();
        items.push(Item {
            id,
            kind: *b"Exif",
            hidden: true,
            data,
            props: vec![],
        });
        refs.push((b"cdsc", id, vec![1]));
    }
    Ok(Some(assemble(
        b"avif\0\0\0\0avifmif1miaftmap",
        &items,
        &[(b"altr", vec![tmap_id, 1])],
        &refs,
    )))
}

// --- 10 bits and HDR (F-28) ----------------------------------------------

/// How a picture's numbers are to be read (the container's `colr` box):
/// the CICP code points and the range.
#[derive(Clone, Copy)]
struct Colors {
    primaries: u16,
    transfer: u16,
    matrix: u16,
}

impl Colors {
    /// sRGB colors on the BT.709 matrix, studio range.
    const SRGB: Colors = Colors {
        primaries: 1,
        transfer: 13,
        matrix: 1,
    };
    /// HDR10: BT.2020 primaries and matrix, the PQ transfer.
    const PQ: Colors = Colors {
        primaries: 9,
        transfer: 16,
        matrix: 9,
    };

    fn colr(self) -> Vec<u8> {
        let mut p = b"nclx".to_vec();
        for v in [self.primaries, self.transfer, self.matrix] {
            p.extend_from_slice(&v.to_be_bytes());
        }
        // Studio range.
        p.push(0);
        boxed(b"colr", &p)
    }
}

/// A picture as 10-bit studio-range Y'CbCr, chroma halved each way.
struct Planes10 {
    w: usize,
    h: usize,
    y: Vec<u16>,
    u: Vec<u16>,
    v: Vec<u16>,
}

/// The planes of a picture whose non-linear R'G'B' (0 to 1) `rgb` gives for
/// each pixel, on the matrix of luma coefficients `kr`, `kb`.
fn planes_10(
    w: usize,
    h: usize,
    kr: f32,
    kb: f32,
    rgb: impl Fn(usize) -> [f32; 3] + Sync,
) -> Planes10 {
    // On every core, except in the browser, which has one thread here.
    #[cfg(not(target_arch = "wasm32"))]
    use rayon::prelude::*;
    let kg = 1.0 - kr - kb;
    #[cfg(not(target_arch = "wasm32"))]
    let indices = (0..w * h).into_par_iter();
    #[cfg(target_arch = "wasm32")]
    let indices = 0..w * h;
    let ycc: Vec<[f32; 3]> = indices
        .map(|i| {
            let [r, g, b] = rgb(i);
            let y = kr * r + kg * g + kb * b;
            [
                y,
                (b - y) / (2.0 * (1.0 - kb)),
                (r - y) / (2.0 * (1.0 - kr)),
            ]
        })
        .collect();
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let code = |v: f32, zero: f32, span: f32| (zero + v * span).round().clamp(64.0, 960.0) as u16;
    let y = ycc.iter().map(|p| code(p[0], 64.0, 876.0)).collect();
    let (mut u, mut v) = (Vec::with_capacity(cw * ch), Vec::with_capacity(cw * ch));
    for cy in 0..ch {
        for cx in 0..cw {
            let (mut su, mut sv, mut n) = (0.0, 0.0, 0.0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, yy) = ((cx * 2 + dx).min(w - 1), (cy * 2 + dy).min(h - 1));
                let p = ycc[yy * w + x];
                su += p[1];
                sv += p[2];
                n += 1.0;
            }
            u.push(code(su / n, 512.0, 896.0));
            v.push(code(sv / n, 512.0, 896.0));
        }
    }
    Planes10 { w, h, y, u, v }
}

/// Codes the planes as one AV1 picture, 10 bits, studio range, with the
/// colors `c` in its own header. Returns the `av1C` record and the picture.
fn code_10_bit(p: &Planes10, c: Colors, quality: u8) -> Result<(Vec<u8>, Vec<u8>)> {
    use rav1e::prelude::*;
    let mut enc = EncoderConfig::with_speed_preset(SPEED);
    enc.width = p.w;
    enc.height = p.h;
    enc.bit_depth = 10;
    enc.chroma_sampling = ChromaSampling::Cs420;
    enc.pixel_range = PixelRange::Limited;
    enc.still_picture = true;
    enc.quantizer = usize::from(100 - quality.clamp(1, 100)) * 255 / 100;
    enc.color_description = Some(ColorDescription {
        color_primaries: if c.primaries == 9 {
            ColorPrimaries::BT2020
        } else {
            ColorPrimaries::BT709
        },
        transfer_characteristics: if c.transfer == 16 {
            TransferCharacteristics::SMPTE2084
        } else {
            TransferCharacteristics::SRGB
        },
        matrix_coefficients: if c.matrix == 9 {
            MatrixCoefficients::BT2020NCL
        } else {
            MatrixCoefficients::BT709
        },
    });
    #[cfg(not(target_arch = "wasm32"))]
    let threads = rayon::current_num_threads();
    #[cfg(target_arch = "wasm32")]
    let threads = 1;
    let cfg = Config::new().with_encoder_config(enc).with_threads(threads);
    let mut ctx: Context<u16> = cfg.new_context().map_err(|e| bad("the encoder", &e))?;
    let mut frame = ctx.new_frame();
    let bytes = |v: &[u16]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let cw = p.w.div_ceil(2);
    frame.planes[0].copy_from_raw_u8(&bytes(&p.y), p.w * 2, 2);
    frame.planes[1].copy_from_raw_u8(&bytes(&p.u), cw * 2, 2);
    frame.planes[2].copy_from_raw_u8(&bytes(&p.v), cw * 2, 2);
    ctx.send_frame(frame).map_err(|e| bad("encoding", &e))?;
    ctx.flush();
    let mut data = Vec::new();
    loop {
        match ctx.receive_packet() {
            Ok(packet) => data.extend_from_slice(&packet.data),
            Err(EncoderStatus::Encoded) => {}
            Err(EncoderStatus::LimitReached) => break,
            Err(e) => return Err(bad("encoding", &e)),
        }
    }
    // The file's picture has no temporal delimiter.
    if data.starts_with(&[0x12, 0x00]) {
        data.drain(..2);
    }
    if data.is_empty() {
        return Err(bad("encoding", &"no picture"));
    }
    Ok((ctx.container_sequence_header(), data))
}

/// The file of one 10-bit picture (and the photo's EXIF block).
fn file_10_bit(p: &Planes10, c: Colors, quality: u8, exif: Option<&[u8]>) -> Result<Vec<u8>> {
    let (config, data) = code_10_bit(p, c, quality)?;
    let mut items = vec![Item {
        id: 1,
        kind: *b"av01",
        hidden: false,
        data,
        props: vec![
            boxed(b"av1C", &config),
            ispe(p.w, p.h),
            c.colr(),
            pixi_bits(3, 10),
        ],
    }];
    let mut refs: Vec<(&[u8; 4], u16, Vec<u16>)> = Vec::new();
    if let Some(e) = exif {
        items.push(Item {
            id: 2,
            kind: *b"Exif",
            hidden: true,
            data: [&[0u8; 4][..], e].concat(),
            props: vec![],
        });
        refs.push((b"cdsc", 2, vec![1]));
    }
    Ok(assemble(b"avif\0\0\0\0avifmif1miaf", &items, &[], &refs))
}

/// Linear light in sRGB primaries to BT.2020 primaries.
const SRGB_TO_BT2020: [[f32; 3]; 3] = [
    [0.627_404, 0.329_283, 0.043_313],
    [0.069_097, 0.919_540, 0.011_362],
    [0.016_391, 0.088_013, 0.895_595],
];

/// F-28: the light (1.0 the reference white of 203 nits, in sRGB primaries)
/// as an HDR AVIF: 10 bits, BT.2020 colors, the PQ transfer.
pub fn encode_hdr(
    light: &[crate::depth::RgbLight],
    size: (usize, usize),
    quality: u8,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let (w, h) = size;
    if w == 0 || h == 0 || light.len() != w * h {
        return Err(Error::Unsupported("empty image".into()));
    }
    let planes = planes_10(w, h, 0.2627, 0.0593, |i| {
        let l = light[i].map(|v| v.to_f32().max(0.0));
        let m = SRGB_TO_BT2020;
        [0, 1, 2].map(|k| {
            let v = m[k][0] * l[0] + m[k][1] * l[1] + m[k][2] * l[2];
            pq_signal(v * 203.0)
        })
    });
    file_10_bit(&planes, Colors::PQ, quality, exif)
}

/// F-28: a 16-bit picture (non-linear sRGB, 16 bits a channel) as a 10-bit
/// AVIF.
pub fn encode_deep(
    rgb: &[crate::depth::Rgb16],
    size: (usize, usize),
    quality: u8,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let (w, h) = size;
    if w == 0 || h == 0 || rgb.len() != w * h {
        return Err(Error::Unsupported("empty image".into()));
    }
    let planes = planes_10(w, h, 0.2126, 0.0722, |i| {
        rgb[i].map(|v| f32::from(v) / 65535.0)
    });
    file_10_bit(&planes, Colors::SRGB, quality, exif)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::depth::RgbLight;

    /// The four blocks of the test pictures: red, green, blue, gray.
    fn blocks() -> Image {
        let mut img = Image::new(64, 48, [0, 0, 0]);
        let colors = [[220, 30, 30], [30, 200, 30], [30, 30, 220], [128, 128, 128]];
        for y in 0..48 {
            for x in 0..64 {
                img.px[y * 64 + x] = colors[(y / 24) * 2 + x / 32];
            }
        }
        img
    }

    fn lin(img: &Image) -> Vec<[f32; 3]> {
        img.px
            .iter()
            .map(|p| p.map(|v| crate::depth::decode(f32::from(v) / 255.0)))
            .collect()
    }

    /// The picture as light: the right half four times brighter.
    fn bright_right(img: &Image) -> Vec<RgbLight> {
        lin(img)
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let k = if i % 64 >= 32 { 4.0 } else { 1.0 };
                p.map(|v| half::f16::from_f32(v * k))
            })
            .collect()
    }

    fn mean_error(a: &Image, b: &image::RgbImage) -> f32 {
        let mut sum = 0.0;
        for (i, p) in a.px.iter().enumerate() {
            let q = b.get_pixel((i % a.w) as u32, (i / a.w) as u32);
            sum += (0..3)
                .map(|c| (f32::from(p[c]) - f32::from(q[c])).abs())
                .sum::<f32>();
        }
        sum / (a.px.len() * 3) as f32
    }

    /// F-26: a picture saved as AVIF opens again as itself, within the
    /// encoder's tolerance, and says what it is.
    #[test]
    fn a_picture_round_trips() {
        let img = blocks();
        let bytes = encode(&img, None, 90, None).unwrap();
        assert!(&bytes[4..12] == b"ftypavif" || super::super::avif::is_avif(&bytes));
        let (back, _) = super::super::avif::decode(&bytes).unwrap();
        assert_eq!((back.width(), back.height()), (64, 48));
        let err = mean_error(&img, &back.to_rgb8());
        assert!(err < 6.0, "mean error {err}");
        // A lower quality makes a smaller file.
        let small = encode(&img, None, 10, None).unwrap();
        assert!(
            small.len() < bytes.len(),
            "{} vs {}",
            small.len(),
            bytes.len()
        );
    }

    /// F-26: transparency is kept.
    #[test]
    fn coverage_is_kept() {
        let img = blocks();
        let mut a = Mask::full(64, 48);
        for y in 0..48 {
            for x in 32..64 {
                a.data[y * 64 + x] = 0;
            }
        }
        let bytes = encode(&img, Some(&a), 90, None).unwrap();
        let (back, _) = super::super::avif::decode(&bytes).unwrap();
        let rgba = back.to_rgba8();
        assert_eq!(rgba.get_pixel(10, 10).0[3], 255);
        assert_eq!(rgba.get_pixel(50, 10).0[3], 0);
    }

    /// F-26: a picture with light is an AVIF with a gain map that F-24 opens
    /// with the light back: the left half as the picture, the right four
    /// times brighter.
    #[test]
    fn light_is_kept_as_a_gain_map() {
        let img = blocks();
        let light = bright_right(&img);
        let bytes = encode_with_light(&img, None, &light, 90, None)
            .unwrap()
            .expect("something above white");
        let (map, _) = super::super::avif::gain_map(&bytes).expect("a gain map");
        assert_eq!((map.w, map.h), (16, 12));
        let (stack, notes) = crate::formats::open_layers_noted(&bytes, None).unwrap();
        assert!(stack.has_light());
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("This AVIF is an HDR photo: Pixtorium opened it")),
            "{notes:?}"
        );
        let l = stack.layers[0].light().expect("light");
        let base = lin(&img);
        for (x, y, k) in [
            (10, 10, 1.0f32),
            (50, 10, 4.0),
            (50, 40, 4.0),
            (10, 40, 1.0),
        ] {
            let got = l.px[y * 64 + x].map(|v| v.to_f32());
            let want = base[y * 64 + x].map(|v| v * k);
            for c in 0..3 {
                assert!(
                    (got[c] - want[c]).abs() < 0.2 * want[c] + 0.08,
                    "{x},{y} {got:?} {want:?}"
                );
            }
        }
        // The brightest highlight is well above white.
        let max =
            l.px.iter()
                .flatten()
                .map(|v| v.to_f32())
                .fold(0.0, f32::max);
        assert!(max > 1.5, "{max}");
    }

    /// F-26: light that is nowhere above the picture is no gain map.
    #[test]
    fn no_light_no_gain_map() {
        let img = blocks();
        let light: Vec<RgbLight> = lin(&img)
            .iter()
            .map(|p| p.map(half::f16::from_f32))
            .collect();
        assert!(
            encode_with_light(&img, None, &light, 90, None)
                .unwrap()
                .is_none()
        );
    }

    /// F-26: coverage and the EXIF block go along with a gain map, and the
    /// file is still one picture to a reader that knows no gain maps.
    #[test]
    fn coverage_and_exif_go_with_a_gain_map() {
        let img = blocks();
        let mut a = Mask::full(64, 48);
        a.data[..64].fill(0);
        let exif = b"MM\0*\0\0\0\x08\0\0\0\0\0".to_vec();
        let bytes = encode_with_light(&img, Some(&a), &bright_right(&img), 90, Some(&exif))
            .unwrap()
            .unwrap();
        assert!(bytes.windows(4).any(|w| w == b"Exif"));
        let (back, _) = super::super::avif::decode(&bytes).unwrap();
        assert_eq!(back.to_rgba8().get_pixel(5, 0).0[3], 0);
        assert_eq!(back.to_rgba8().get_pixel(5, 30).0[3], 255);
        assert!(super::super::avif::gain_map(&bytes).is_some());
    }
    /// F-28: light saved as an HDR AVIF (PQ, 10 bits) opens as light again:
    /// 1.0 and 4.9 times white, a saturated color kept (not cut to white).
    #[test]
    fn light_round_trips_as_an_hdr_avif() {
        let (w, h) = (64, 48);
        let f = half::f16::from_f32;
        let light: Vec<RgbLight> = (0..w * h)
            .map(|i| {
                if i % w < 32 {
                    [f(1.0), f(1.0), f(1.0)]
                } else if i / w < 24 {
                    [f(4.9), f(4.9), f(4.9)]
                } else {
                    [f(3.0), f(0.3), f(0.1)]
                }
            })
            .collect();
        let bytes = encode_hdr(&light, (w, h), 95, None).unwrap();
        assert!(super::super::avif::is_hdr(&bytes));
        assert_eq!(super::super::avif::deep_bits(&bytes), Some(10));
        let stack = super::super::avif::open_stack(&bytes).unwrap();
        let l = stack.layers[0].light().expect("light");
        let at = |x: usize, y: usize| l.px[y * w + x].map(|v| v.to_f32());
        for c in 0..3 {
            assert!((at(8, 8)[c] - 1.0).abs() < 0.08, "{:?}", at(8, 8));
            assert!((at(50, 8)[c] - 4.9).abs() < 0.4, "{:?}", at(50, 8));
        }
        // A bright orange: red well above white, green and blue low.
        let o = at(50, 40);
        assert!(o[0] > 2.2 && o[1] < 0.8 && o[2] < 0.5, "{o:?}");
    }

    /// F-28: more than 10,000 nits and negative light are held in range.
    #[test]
    fn light_out_of_range_is_held() {
        let f = half::f16::from_f32;
        let light = vec![[f(500.0), f(-1.0), f(0.0)]; 16];
        let bytes = encode_hdr(&light, (4, 4), 90, None).unwrap();
        let stack = super::super::avif::open_stack(&bytes).unwrap();
        let p = stack.layers[0].light().unwrap().px[5].map(|v| v.to_f32());
        // Held at the curve's top (10,000 nits is 49 times white), the red
        // clipped in BT.2020 so its hue shifts: only the range is promised.
        assert!(
            p.iter().all(|v| v.is_finite() && (0.0..=100.0).contains(v)),
            "{p:?}"
        );
        assert!(p[0] > 30.0, "{p:?}");
    }

    /// F-28: a 16-bit picture is saved as a 10-bit AVIF and opens as 16 bits
    /// a channel, within the encoder's tolerance.
    #[test]
    fn a_deep_picture_is_saved_at_10_bits() {
        let (w, h) = (64, 48);
        let rgb: Vec<crate::depth::Rgb16> = (0..w * h)
            .map(|i| {
                let t = (i % w) as f32 / (w - 1) as f32;
                [(t * 65535.0) as u16, 30_000, ((1.0 - t) * 65535.0) as u16]
            })
            .collect();
        let bytes = encode_deep(&rgb, (w, h), 95, None).unwrap();
        assert_eq!(super::super::avif::deep_bits(&bytes), Some(10));
        let (img, _) = super::super::avif::decode(&bytes).unwrap();
        assert!(matches!(img, image::DynamicImage::ImageRgb16(_)), "16 bits");
        let back = img.to_rgb16();
        let mut worst = 0u32;
        for (i, p) in rgb.iter().enumerate() {
            let q = back.get_pixel((i % w) as u32, (i / w) as u32);
            for c in 0..3 {
                worst = worst.max(u32::from(p[c]).abs_diff(u32::from(q[c])));
            }
        }
        // 10 bits are 64 steps of 16: well inside 3 percent of the range.
        assert!(worst < 2_000, "worst error {worst} of 65535");
        // The photo's EXIF block goes along.
        let exif = b"MM\0*\0\0\0\x08\0\0\0\0\0".to_vec();
        let bytes = encode_deep(&rgb, (w, h), 95, Some(&exif)).unwrap();
        assert!(bytes.windows(4).any(|w| w == b"Exif"));
        assert!(super::super::avif::decode(&bytes).is_ok());
    }
    /// F-28: Export's "AVIF, HDR" of a picture with light holds the light
    /// (and so does Save as); a copy that is scaled has none to hold.
    #[test]
    fn export_as_avif_hdr_holds_the_light() {
        use crate::formats::{Export, Format};
        let f = half::f16::from_f32;
        let px: Vec<RgbLight> = (0..64 * 48)
            .map(|i| {
                if i % 64 < 32 {
                    [f(0.5); 3]
                } else {
                    [f(4.9); 3]
                }
            })
            .collect();
        let (img, light) = crate::depth::Light::from_samples(64, 48, px);
        let mut stack = crate::engine::layers::Stack::new(img);
        stack.layers[0].light = Some(light);
        let e = Export {
            format: Format::AvifHdr,
            quality: 90,
            long_side: 0,
            strip_metadata: false,
            strip_location: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        for bytes in [
            crate::formats::export(&stack, &e).unwrap(),
            crate::formats::encode_stack(&stack, Format::AvifHdr).unwrap(),
        ] {
            assert!(super::super::avif::is_hdr(&bytes));
            let s = super::super::avif::open_stack(&bytes).unwrap();
            let v = s.layers[0].light().unwrap().px[50].map(|v| v.to_f32());
            assert!((v[0] - 4.9).abs() < 0.5, "{v:?}");
        }
        let scaled = Export { long_side: 32, ..e };
        let bytes = crate::formats::export(&stack, &scaled).unwrap();
        assert!(!super::super::avif::is_hdr(&bytes));
        let (img, _) = super::super::avif::decode(&bytes).unwrap();
        assert_eq!(img.width(), 32);
    }
}
