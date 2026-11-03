//! AVIF pictures (F-23). The container (items, grids, rotation, crop, color
//! boxes, the alpha plane) is read by the HEIF reader of `zune-heic`; each
//! coded picture is AV1, decoded by `rav1d` (BSD-2-Clause, a Rust port of
//! dav1d, built without its assembly). The colors follow the file's own
//! description.

use super::{Error, Result, checked_area, icc};
use image::DynamicImage;
use rayon::prelude::*;
use zune_heic::zune_core::bytestream::ZCursor;
use zune_heic::zune_core::options::DecoderOptions;
use zune_heic::{Av1Image, HeifDecoder, ImageStep, Nclx};

/// Is this an ISO file of the AVIF brands (a still `avif`, or a sequence
/// `avis`, as the major or a compatible brand)?
pub fn is_avif(b: &[u8]) -> bool {
    brands(b).iter().any(|x| x == b"avif" || x == b"avis")
}

/// Is it an animated AVIF (the major brand is `avis`)?
fn is_sequence(b: &[u8]) -> bool {
    b.len() >= 12 && &b[4..8] == b"ftyp" && &b[8..12] == b"avis"
}

fn brands(b: &[u8]) -> Vec<[u8; 4]> {
    if b.len() < 16 || &b[4..8] != b"ftyp" {
        return Vec::new();
    }
    let size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let end = size.clamp(16, 4096).min(b.len());
    let mut out = vec![[b[8], b[9], b[10], b[11]]];
    out.extend(b[16..end].chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]));
    out
}

const ANIMATED: &str = "Animated AVIF pictures can't be opened yet. Export a still frame as PNG or JPEG, then open that.";
const OTHER_CODING: &str = "This AVIF's picture is not coded with AV1 and can't be opened.";

fn corrupt(what: &str) -> Error {
    Error::Corrupt(format!("AVIF picture: {what}"))
}

/// The bits per color of an AVIF (from its header alone), when more than 8.
pub fn deep_bits(bytes: &[u8]) -> Option<u16> {
    std::panic::catch_unwind(|| {
        let mut dec = HeifDecoder::new(ZCursor::new(bytes));
        let img = dec.av1_image(false).ok()??;
        (img.bits > 8).then_some(u16::from(img.bits))
    })
    .ok()
    .flatten()
}

/// The embedded color profile, from the headers alone.
pub fn profile(bytes: &[u8]) -> Option<Vec<u8>> {
    std::panic::catch_unwind(|| {
        let mut dec = HeifDecoder::new(ZCursor::new(bytes));
        dec.decode_headers().ok()?;
        dec.icc_data().map(|p| p.to_vec())
    })
    .ok()
    .flatten()
}

/// Opens an AVIF picture; more than 8 bits per color come as 16. The
/// conversion to sRGB for an embedded profile is left to the caller (F-4);
/// a described primaries set (Display P3, BT.2020) is converted here.
/// Never panics.
pub fn decode(bytes: &[u8]) -> Result<(DynamicImage, Option<icc::ToSrgb>)> {
    match decode_caught(bytes)? {
        Opened::Plain(p) => Ok(*p),
        // An HDR picture as a flat one: its light cut at white.
        Opened::Hdr(h) => Ok((h.flat()?, None)),
    }
}

/// What a file holds: an ordinary picture, or an HDR one (F-27).
enum Opened {
    Plain(Box<(DynamicImage, Option<icc::ToSrgb>)>),
    Hdr(Hdr),
}

/// An HDR picture (the PQ or HLG transfer, F-27): light in linear sRGB
/// primaries with 1.0 the HDR reference white (203 nits), and the coverage
/// when it has some.
pub struct Hdr {
    pub w: usize,
    pub h: usize,
    pub light: Vec<crate::depth::RgbLight>,
    pub alpha: Option<Vec<u8>>,
}

impl Hdr {
    /// The picture as a flat 8-bit one: the light cut at white, sRGB coded.
    fn flat(self) -> Result<DynamicImage> {
        let (w, h) = (self.w as u32, self.h as u32);
        let (img, _) = crate::depth::Light::from_samples(self.w, self.h, self.light);
        let size = || corrupt("the size");
        Ok(match self.alpha {
            Some(a) => {
                let mut raw = Vec::with_capacity(img.px.len() * 4);
                for (p, a) in img.px.iter().zip(a) {
                    raw.extend_from_slice(&[p[0], p[1], p[2], a]);
                }
                DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, raw).ok_or_else(size)?)
            }
            None => {
                let raw: Vec<u8> = img.px.iter().flatten().copied().collect();
                DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, raw).ok_or_else(size)?)
            }
        })
    }
}

fn decode_caught(bytes: &[u8]) -> Result<Opened> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_inner(bytes))).unwrap_or_else(
        |_| {
            Err(corrupt(
                "the file is damaged or uses a coding the decoder cannot read",
            ))
        },
    )
}

/// F-27: the picture of an HDR AVIF (the PQ or HLG transfer) with its
/// light, as a one-layer stack. Never panics.
pub fn open_stack(bytes: &[u8]) -> Result<crate::engine::layers::Stack> {
    let Opened::Hdr(h) = decode_caught(bytes)? else {
        return Err(corrupt("the picture is not HDR"));
    };
    let (img, light) = crate::depth::Light::from_samples(h.w, h.h, h.light);
    let mut s = crate::engine::layers::Stack::new(img);
    if let Some(a) = h.alpha
        && let Some(al) = s.active_alpha_mut()
    {
        al.data = a;
    }
    s.layers[0].light = Some(light);
    Ok(s)
}

/// Does the file say (in its color description) that it is HDR itself?
pub fn is_hdr(bytes: &[u8]) -> bool {
    std::panic::catch_unwind(|| {
        let mut dec = HeifDecoder::new(ZCursor::new(bytes));
        dec.av1_image(false)
            .ok()
            .flatten()
            .and_then(|i| i.nclx)
            .is_some_and(|n| matches!(n.transfer, 16 | 18))
    })
    .unwrap_or(false)
}

fn decode_inner(bytes: &[u8]) -> Result<Opened> {
    if is_sequence(bytes) {
        return Err(Error::NotYet(ANIMATED));
    }
    let options = DecoderOptions::default()
        .set_max_width(32_768)
        .set_max_height(32_768);
    let mut dec = HeifDecoder::new_with_options(ZCursor::new(bytes), options);
    let bad = |what: &str, e: &dyn std::fmt::Debug| corrupt(&format!("{what} ({e:?})"));
    dec.decode_headers().map_err(|e| bad("the headers", &e))?;
    let Some(coded) = dec.av1_image(false).map_err(|e| bad("the picture", &e))? else {
        return Err(Error::NotYet(OTHER_CODING));
    };
    let (w, h) = (coded.width, coded.height);
    if w == 0 || h == 0 || checked_area(w, h).is_none() {
        return Err(Error::Unsupported(format!("{w}x{h} image is too large")));
    }
    let nclx = coded.nclx;
    let deep = coded.bits > 8;
    let (mut color, described) = canvas_rgb(&coded, nclx)?;
    // The stream's own header counts when the container says nothing.
    let nclx = Some(described);
    // The alpha plane, when it is the picture's size.
    let alpha = match dec
        .av1_image(true)
        .map_err(|e| bad("the alpha plane", &e))?
    {
        Some(a) if (a.width, a.height) == (w, h) => Some(canvas_gray(&a)?),
        _ => None,
    };
    let channels = if alpha.is_some() { 4 } else { 3 };
    if let Some(a) = &alpha {
        let mut rgba = Vec::with_capacity(w * h * 4);
        for (px, &a) in color.chunks_exact(3).zip(a) {
            rgba.extend_from_slice(&[px[0], px[1], px[2], u16::from(a) * 257]);
        }
        color = rgba;
    }
    let (data, ow, oh) = apply_steps(color, w, h, channels, &coded.steps)?;
    // F-27: the PQ and HLG transfers carry light, not a picture for a screen.
    if matches!(described.transfer, 16 | 18) {
        return Ok(Opened::Hdr(to_light(&data, ow, oh, channels, described)));
    }
    // Display P3 and BT.2020 colors become sRGB (an embedded profile does
    // that through the caller).
    let mut data = data;
    let icc_profile = dec.icc_data().map(|p| p.to_vec());
    let to_srgb = icc_profile.as_deref().and_then(icc::ToSrgb::from_profile);
    if icc_profile.is_none()
        && icc::converts()
        && let Some(n) = nclx
    {
        primaries_to_srgb(&mut data, channels, n.primaries);
    }
    let img = if deep {
        match channels {
            4 => DynamicImage::ImageRgba16(
                image::ImageBuffer::from_raw(ow as u32, oh as u32, data)
                    .ok_or_else(|| corrupt("the size"))?,
            ),
            _ => DynamicImage::ImageRgb16(
                image::ImageBuffer::from_raw(ow as u32, oh as u32, data)
                    .ok_or_else(|| corrupt("the size"))?,
            ),
        }
    } else {
        let eight: Vec<u8> = data
            .iter()
            .map(|&v| ((u32::from(v) + 128) / 257) as u8)
            .collect();
        match channels {
            4 => DynamicImage::ImageRgba8(
                image::RgbaImage::from_raw(ow as u32, oh as u32, eight)
                    .ok_or_else(|| corrupt("the size"))?,
            ),
            _ => DynamicImage::ImageRgb8(
                image::RgbImage::from_raw(ow as u32, oh as u32, eight)
                    .ok_or_else(|| corrupt("the size"))?,
            ),
        }
    };
    Ok(Opened::Plain(Box::new((img, to_srgb))))
}

/// The gain map of an HDR photo and what its values mean (F-24): the second
/// input of an ISO 21496-1 `tmap` item with the item's metadata. `None`
/// when the file has none or it cannot be used (damaged, more than 8 bits,
/// several channels): the picture then opens as SDR. Never panics.
pub fn gain_map(bytes: &[u8]) -> Option<(crate::core::Image, super::gainmap::Recipe)> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gain_map_inner(bytes)))
        .ok()
        .flatten()
}

fn gain_map_inner(bytes: &[u8]) -> Option<(crate::core::Image, super::gainmap::Recipe)> {
    let options = DecoderOptions::default()
        .set_max_width(32_768)
        .set_max_height(32_768);
    let mut dec = HeifDecoder::new_with_options(ZCursor::new(bytes), options);
    dec.decode_headers().ok()?;
    let (payload, inputs) = dec.derived_item(b"tmap")?;
    let recipe = super::gainmap::iso_recipe(&payload)?;
    // The base image, then the gain map.
    let [_, gain] = inputs[..] else {
        return None;
    };
    let coded = dec.av1_item(gain).ok().flatten()?;
    let (w, h) = (coded.width, coded.height);
    if coded.bits > 8 || w == 0 || h == 0 || checked_area(w, h).is_none() {
        return None;
    }
    let luma = canvas_gray(&coded).ok()?;
    let wide: Vec<u16> = luma.iter().map(|&v| u16::from(v)).collect();
    let (data, ow, oh) = apply_steps(wide, w, h, 1, &coded.steps).ok()?;
    let px: Vec<[u8; 3]> = data.iter().map(|&v| [v as u8; 3]).collect();
    (px.len() == ow * oh).then_some((crate::core::Image { w: ow, h: oh, px }, recipe))
}

/// The HDR reference white, in nits (ITU-R BT.2408): 1.0 in the light.
const REFERENCE_WHITE: f32 = 203.0;

/// The PQ curve (SMPTE ST 2084): a signal from 0 to 1 to nits.
fn pq_nits(e: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 4096.0 * 128.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 4096.0 * 32.0;
    const C3: f32 = 2392.0 / 4096.0 * 32.0;
    let p = e.clamp(0.0, 1.0).powf(1.0 / M2);
    10_000.0 * ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1)
}

/// The PQ curve's inverse: nits to a signal from 0 to 1 (10,000 nits and
/// more are 1).
pub(super) fn pq_signal(nits: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 4096.0 * 128.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 4096.0 * 32.0;
    const C3: f32 = 2392.0 / 4096.0 * 32.0;
    let y = (nits.max(0.0) / 10_000.0).min(1.0).powf(M1);
    ((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2)
}

/// The HLG curve (ARIB STD-B67, BT.2100): a signal from 0 to 1 to scene
/// light from 0 to 1.
fn hlg_scene(e: f32) -> f32 {
    const A: f32 = 0.178_832_77;
    const B: f32 = 0.284_668_92;
    const C: f32 = 0.559_910_7;
    let e = e.clamp(0.0, 1.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - C) / A).exp() + B) / 12.0
    }
}

/// An HDR picture's 16-bit RGB samples (`channels` interleaved, coded with
/// PQ or HLG) as light in linear sRGB primaries, 1.0 the reference white.
/// HLG goes through its system gamma for a 1000-nit screen. Light outside
/// sRGB's gamut becomes 0, and light too bright for a half float its largest.
fn to_light(data: &[u16], w: usize, h: usize, channels: usize, n: Nclx) -> Hdr {
    let m = primaries_matrix(n.primaries);
    let mut light = vec![[half::f16::ZERO; 3]; w * h];
    light
        .par_iter_mut()
        .zip(data.par_chunks(channels))
        .for_each(|(out, px)| {
            let e = [0, 1, 2].map(|i| f32::from(px[i]) / 65535.0);
            let mut l = if n.transfer == 16 {
                e.map(|v| pq_nits(v) / REFERENCE_WHITE)
            } else {
                let s = e.map(hlg_scene);
                let y = 0.2627 * s[0] + 0.678 * s[1] + 0.0593 * s[2];
                let k = 1000.0 * y.powf(0.2) / REFERENCE_WHITE;
                s.map(|v| v * k)
            };
            if let Some(m) = m {
                l = [0, 1, 2].map(|i| m[i][0] * l[0] + m[i][1] * l[1] + m[i][2] * l[2]);
            }
            *out = l.map(|v| half::f16::from_f32(v.clamp(0.0, 65_504.0)));
        });
    let alpha = (channels == 4).then(|| {
        data.chunks_exact(4)
            .map(|p| ((u32::from(p[3]) + 128) / 257) as u8)
            .collect()
    });
    Hdr { w, h, light, alpha }
}

/// One decoded AV1 picture: its planes at 16 bits.
struct Yuv {
    w: usize,
    h: usize,
    bits: u32,
    /// 0 gray, 1 4:2:0, 2 4:2:2, 3 4:4:4.
    layout: u32,
    planes: [Vec<u16>; 3],
    /// Width and height of the chroma planes.
    cw: usize,
    ch: usize,
    /// The color description in the stream's own header (used when the
    /// file's container has none).
    color: Nclx,
}

/// Decodes one AV1 picture (a `Av1Tile`).
fn decode_picture(tile: &zune_heic::Av1Tile, limit: usize) -> Result<Yuv> {
    use rav1d::include::dav1d::data::Dav1dData;
    use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
    use rav1d::include::dav1d::picture::Dav1dPicture;
    use rav1d::src::lib::*;
    use std::mem::MaybeUninit;
    use std::ptr::NonNull;

    /// The decoder context, closed when it goes.
    struct Ctx(Option<Dav1dContext>);
    impl Drop for Ctx {
        fn drop(&mut self) {
            // SAFETY: the context was opened by `dav1d_open` and is closed once.
            unsafe { dav1d_close(NonNull::new(&mut self.0)) };
        }
    }
    /// The picture, released when it goes.
    struct Pic(Dav1dPicture);
    impl Drop for Pic {
        fn drop(&mut self) {
            // SAFETY: the picture came from `dav1d_get_picture` (or is all zeros).
            unsafe { dav1d_picture_unref(NonNull::new(&mut self.0)) };
        }
    }

    let mut data = Vec::with_capacity(tile.config_obus.len() + tile.data.len());
    data.extend_from_slice(&tile.config_obus);
    data.extend_from_slice(&tile.data);
    // SAFETY: the calls follow dav1d's documented use: settings from
    // `dav1d_default_settings`, one context, the data copied into a buffer
    // it owns (`dav1d_data_create`) and handed over by `dav1d_send_data`,
    // pictures read within the planes' sizes and released.
    unsafe {
        let mut s: MaybeUninit<Dav1dSettings> = MaybeUninit::zeroed();
        dav1d_default_settings(NonNull::new(s.as_mut_ptr()).ok_or_else(|| corrupt("the decoder"))?);
        let mut s = s.assume_init();
        // One thread: a panic inside a worker thread could not be caught here
        // (grid tiles are decoded in parallel instead).
        s.n_threads = 1;
        s.max_frame_delay = 1;
        s.all_layers = 0;
        s.frame_size_limit = limit.min(u32::MAX as usize) as u32;
        // No messages on the console.
        s.logger = std::mem::zeroed();
        let mut ctx = Ctx(None);
        let r = dav1d_open(NonNull::new(&mut ctx.0), NonNull::new(&mut s));
        if r.0 != 0 {
            return Err(corrupt("the decoder did not start"));
        }
        let mut d: Dav1dData = std::mem::zeroed();
        let buf = dav1d_data_create(NonNull::new(&mut d), data.len());
        if buf.is_null() {
            return Err(corrupt("no memory for the picture"));
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
        let mut pic = Pic(std::mem::zeroed());
        const EAGAIN: i32 = 11;
        let mut idle = 0;
        loop {
            if d.sz > 0 {
                let r = dav1d_send_data(ctx.0, NonNull::new(&mut d));
                if r.0 < 0 && r.0 != -EAGAIN {
                    return Err(corrupt("the picture's data is damaged"));
                }
            }
            let r = dav1d_get_picture(ctx.0, NonNull::new(&mut pic.0));
            if r.0 == 0 {
                break;
            }
            if r.0 != -EAGAIN {
                return Err(corrupt("the picture's data is damaged"));
            }
            if d.sz == 0 {
                idle += 1;
                if idle > 2 {
                    return Err(corrupt("the file holds no picture"));
                }
            }
        }
        let p = &pic.0;
        let (w, h) = (p.p.w.max(0) as usize, p.p.h.max(0) as usize);
        let bits = p.p.bpc.max(0) as u32;
        let layout: u32 = p.p.layout;
        if w == 0 || h == 0 || !(8..=12).contains(&bits) || layout > 3 {
            return Err(corrupt("the picture's format"));
        }
        let (cw, ch) = match layout {
            1 => (w.div_ceil(2), h.div_ceil(2)),
            2 => (w.div_ceil(2), h),
            3 => (w, h),
            _ => (0, 0),
        };
        let read = |i: usize, pw: usize, ph: usize| -> Vec<u16> {
            let Some(base) = p.data[i] else {
                return Vec::new();
            };
            let stride = p.stride[usize::from(i > 0)];
            let mut out = Vec::with_capacity(pw * ph);
            for y in 0..ph {
                let row = base.as_ptr().offset(stride * y as isize);
                if bits == 8 {
                    let row = std::slice::from_raw_parts(row as *const u8, pw);
                    out.extend(row.iter().map(|&v| u16::from(v)));
                } else {
                    let row = std::slice::from_raw_parts(row as *const u16, pw);
                    out.extend_from_slice(row);
                }
            }
            out
        };
        let color = match p.seq_hdr {
            Some(h) => {
                let h = h.as_ref();
                Nclx {
                    primaries: h.pri as u16,
                    transfer: h.trc as u16,
                    matrix: h.mtrx as u16,
                    full_range: h.color_range != 0,
                }
            }
            None => Nclx {
                primaries: 2,
                transfer: 2,
                matrix: 2,
                full_range: false,
            },
        };
        let planes = [
            read(0, w, h),
            if layout > 0 {
                read(1, cw, ch)
            } else {
                Vec::new()
            },
            if layout > 0 {
                read(2, cw, ch)
            } else {
                Vec::new()
            },
        ];
        if planes[0].len() != w * h
            || (layout > 0 && (planes[1].len() != cw * ch || planes[2].len() != cw * ch))
        {
            return Err(corrupt("the picture's planes"));
        }
        Ok(Yuv {
            w,
            h,
            bits,
            layout,
            planes,
            cw,
            ch,
            color,
        })
    }
}

/// The coefficients of the matrix (`Kr`, `Kb`), or `None` for identity (RGB
/// stored as is).
fn kr_kb(matrix: u16) -> Option<(f32, f32)> {
    match matrix {
        0 => None,
        1 => Some((0.2126, 0.0722)),
        9 | 10 => Some((0.2627, 0.0593)),
        _ => Some((0.299, 0.114)),
    }
}

/// A chroma sample at the luma position (x, y), bilinear (the sample sits
/// between the luma pixels it covers).
fn chroma_at(plane: &[u16], cw: usize, ch: usize, sx: f32, sy: f32, x: usize, y: usize) -> f32 {
    let fx = ((x as f32 + 0.5) / sx - 0.5).max(0.0);
    let fy = ((y as f32 + 0.5) / sy - 0.5).max(0.0);
    let (x0, y0) = ((fx as usize).min(cw - 1), (fy as usize).min(ch - 1));
    let (x1, y1) = ((x0 + 1).min(cw - 1), (y0 + 1).min(ch - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let at = |x: usize, y: usize| f32::from(plane[y * cw + x]);
    let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
    let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// A picture as 16-bit RGB, rows in parallel.
fn to_rgb16(yuv: &Yuv, nclx: Option<Nclx>) -> Vec<u16> {
    let matrix = nclx.map_or(6, |n| n.matrix);
    let full = nclx.is_some_and(|n| n.full_range);
    let max = ((1u32 << yuv.bits) - 1) as f32;
    let s = (1u32 << (yuv.bits - 8)) as f32;
    let (y_off, y_scale, c_off, c_scale) = if full {
        (0.0, 1.0 / max, (max + 1.0) / 2.0, 1.0 / max)
    } else {
        (16.0 * s, 1.0 / (219.0 * s), 128.0 * s, 1.0 / (224.0 * s))
    };
    let (sx, sy) = match yuv.layout {
        1 => (2.0, 2.0),
        2 => (2.0, 1.0),
        _ => (1.0, 1.0),
    };
    let coeffs = kr_kb(matrix);
    let mut out = vec![0u16; yuv.w * yuv.h * 3];
    out.par_chunks_mut(yuv.w * 3)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..yuv.w {
                let luma = f32::from(yuv.planes[0][y * yuv.w + x]);
                let rgb = if yuv.layout == 0 {
                    let v = ((luma - y_off) * y_scale).clamp(0.0, 1.0);
                    [v, v, v]
                } else {
                    let cb = chroma_at(&yuv.planes[1], yuv.cw, yuv.ch, sx, sy, x, y);
                    let cr = chroma_at(&yuv.planes[2], yuv.cw, yuv.ch, sx, sy, x, y);
                    match coeffs {
                        // Identity: green, blue and red are the three planes.
                        None => {
                            let g = luma * if full { 1.0 / max } else { y_scale }
                                - if full { 0.0 } else { y_off * y_scale };
                            let b = (cb - if full { 0.0 } else { y_off })
                                * if full { 1.0 / max } else { y_scale };
                            let r = (cr - if full { 0.0 } else { y_off })
                                * if full { 1.0 / max } else { y_scale };
                            [r, g, b]
                        }
                        Some((kr, kb)) => {
                            let yy = (luma - y_off) * y_scale;
                            let (pb, pr) = ((cb - c_off) * c_scale, (cr - c_off) * c_scale);
                            let r = yy + 2.0 * (1.0 - kr) * pr;
                            let b = yy + 2.0 * (1.0 - kb) * pb;
                            let g = (yy - kr * r - kb * b) / (1.0 - kr - kb);
                            [r, g, b]
                        }
                    }
                };
                for c in 0..3 {
                    row[x * 3 + c] = (rgb[c].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
                }
            }
        });
    out
}

/// Decodes and lays out the tiles of `coded` as one canvas of 16-bit RGB.
fn canvas_rgb(coded: &Av1Image, nclx: Option<Nclx>) -> Result<(Vec<u16>, Nclx)> {
    let (w, h) = (coded.width, coded.height);
    let limit = w.max(h).max(1) * w.max(h).max(1);
    let tiles: Vec<Result<Yuv>> = coded
        .tiles
        .par_iter()
        .map(|t| decode_picture(t, limit.min(1 << 31)))
        .collect();
    let mut canvas = vec![0u16; w * h * 3];
    let mut used = None;
    let single = coded.tiles.len() == 1;
    for (i, t) in tiles.into_iter().enumerate() {
        let yuv = t?;
        if single && (yuv.w < w || yuv.h < h) {
            return Err(corrupt("the picture is smaller than its header says"));
        }
        let described = nclx.unwrap_or(yuv.color);
        used.get_or_insert(described);
        let rgb = to_rgb16(&yuv, Some(described));
        let (x0, y0) = ((i % coded.cols) * yuv.w, (i / coded.cols) * yuv.h);
        for y in 0..yuv.h {
            if y0 + y >= h {
                break;
            }
            let n = yuv.w.min(w.saturating_sub(x0));
            if n == 0 {
                break;
            }
            let src = &rgb[y * yuv.w * 3..y * yuv.w * 3 + n * 3];
            let at = ((y0 + y) * w + x0) * 3;
            canvas[at..at + n * 3].copy_from_slice(src);
        }
    }
    let described = used.unwrap_or(Nclx {
        primaries: 2,
        transfer: 2,
        matrix: 2,
        full_range: false,
    });
    Ok((canvas, described))
}

/// The alpha plane as 8-bit coverage, laid out like the colors. An alpha
/// plane is luma in the full range (what AVIF writers store).
fn canvas_gray(coded: &Av1Image) -> Result<Vec<u8>> {
    let full = Nclx {
        primaries: 1,
        transfer: 13,
        matrix: 6,
        full_range: true,
    };
    let (rgb, _) = canvas_rgb(coded, Some(full))?;
    Ok(rgb
        .chunks_exact(3)
        .map(|p| ((u32::from(p[0]) + 128) / 257) as u8)
        .collect())
}

/// Applies the file's rotation, mirroring and crop to an interleaved 16-bit
/// canvas. Returns the result and its size.
fn apply_steps(
    mut buf: Vec<u16>,
    mut w: usize,
    mut h: usize,
    ch: usize,
    steps: &[ImageStep],
) -> Result<(Vec<u16>, usize, usize)> {
    for step in steps {
        match *step {
            ImageStep::FlipLeftRight => {
                for row in buf.chunks_exact_mut(w * ch) {
                    for x in 0..w / 2 {
                        for c in 0..ch {
                            row.swap(x * ch + c, (w - 1 - x) * ch + c);
                        }
                    }
                }
            }
            ImageStep::FlipTopBottom => {
                for y in 0..h / 2 {
                    let (a, b) = buf.split_at_mut((h - 1 - y) * w * ch);
                    a[y * w * ch..(y + 1) * w * ch].swap_with_slice(&mut b[..w * ch]);
                }
            }
            ImageStep::Rotate(deg) => {
                let (nw, nh) = if deg % 180 == 90 { (h, w) } else { (w, h) };
                let mut out = vec![0u16; buf.len()];
                for y in 0..h {
                    for x in 0..w {
                        // Counter-clockwise: where the source pixel lands.
                        let (nx, ny) = match deg {
                            90 => (y, w - 1 - x),
                            180 => (w - 1 - x, h - 1 - y),
                            270 => (h - 1 - y, x),
                            _ => (x, y),
                        };
                        let (s, d) = ((y * w + x) * ch, (ny * nw + nx) * ch);
                        out[d..d + ch].copy_from_slice(&buf[s..s + ch]);
                    }
                }
                (buf, w, h) = (out, nw, nh);
            }
            ImageStep::Crop {
                left,
                top,
                width,
                height,
            } => {
                if width == 0 || height == 0 || left + width > w || top + height > h {
                    return Err(corrupt("the crop is outside the picture"));
                }
                let mut out = Vec::with_capacity(width * height * ch);
                for y in top..top + height {
                    out.extend_from_slice(&buf[(y * w + left) * ch..(y * w + left + width) * ch]);
                }
                (buf, w, h) = (out, width, height);
            }
        }
    }
    Ok((buf, w, h))
}

/// Linear RGB of the source primaries (D65) to linear sRGB: Display P3 (12)
/// and BT.2020 (9); `None` for sRGB's own and what is not described.
fn primaries_matrix(primaries: u16) -> Option<[[f32; 3]; 3]> {
    match primaries {
        12 => Some([
            [1.224_94, -0.224_94, 0.0],
            [-0.042_057, 1.042_057, 0.0],
            [-0.019_638, -0.078_636, 1.098_274],
        ]),
        9 => Some([
            [1.660_491, -0.587_641, -0.072_850],
            [-0.124_550, 1.132_9, -0.008_349],
            [-0.018_151, -0.100_579, 1.118_73],
        ]),
        _ => None,
    }
}

/// Display P3 and BT.2020 colors (sRGB curve) become sRGB, in linear light.
fn primaries_to_srgb(data: &mut [u16], channels: usize, primaries: u16) {
    let Some(m) = primaries_matrix(primaries) else {
        return;
    };
    let to_linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let from_linear = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    };
    data.par_chunks_mut(channels).for_each(|px| {
        let l = [0, 1, 2].map(|i| to_linear(f32::from(px[i]) / 65535.0));
        for (i, row) in m.iter().enumerate() {
            let v = row[0] * l[0] + row[1] * l[1] + row[2] * l[2];
            px[i] = (from_linear(v) * 65535.0 + 0.5) as u16;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCKS: &[u8] = include_bytes!("../../tests/data/blocks.avif");
    const BLOCKS_444: &[u8] = include_bytes!("../../tests/data/blocks-444.avif");
    const BLOCKS_10: &[u8] = include_bytes!("../../tests/data/blocks-10bit.avif");
    const GRAY: &[u8] = include_bytes!("../../tests/data/blocks-gray.avif");
    const ALPHA: &[u8] = include_bytes!("../../tests/data/alpha.avif");
    const LEFT: &[u8] = include_bytes!("../../tests/data/left.avif");
    const RIGHT: &[u8] = include_bytes!("../../tests/data/right.avif");
    const HDR_TMAP: &[u8] = include_bytes!("../../tests/data/hdr-tmap.avif");

    fn near(a: [u8; 3], b: [u8; 3], tol: u8) -> bool {
        a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= tol)
    }

    fn rgb(bytes: &[u8]) -> image::RgbImage {
        decode(bytes).unwrap().0.to_rgb8()
    }

    fn px(img: &image::RgbImage, x: u32, y: u32) -> [u8; 3] {
        let p = img.get_pixel(x, y);
        [p[0], p[1], p[2]]
    }

    fn blocks_look_right(img: &image::RgbImage, tol: u8) {
        assert_eq!((img.width(), img.height()), (64, 48));
        assert!(
            near(px(img, 16, 12), [220, 30, 30], tol),
            "{:?}",
            px(img, 16, 12)
        );
        assert!(
            near(px(img, 48, 12), [30, 200, 30], tol),
            "{:?}",
            px(img, 48, 12)
        );
        assert!(
            near(px(img, 16, 36), [30, 30, 220], tol),
            "{:?}",
            px(img, 16, 36)
        );
        assert!(
            near(px(img, 48, 36), [128, 128, 128], tol),
            "{:?}",
            px(img, 48, 36)
        );
    }

    /// F-23: the brands are told apart.
    #[test]
    fn avif_is_recognized_by_its_brands() {
        assert!(is_avif(BLOCKS) && is_avif(ALPHA) && is_avif(GRAY));
        assert!(!is_avif(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic"));
        assert!(!is_avif(&[]));
        assert!(!is_avif(
            b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0"
        ));
        let seq = b"\0\0\0\x18ftypavis\0\0\0\0avismsf1".to_vec();
        assert!(is_avif(&seq) && is_sequence(&seq));
        assert!(!is_sequence(BLOCKS));
    }

    /// F-23: 8-bit pictures open at their size with their colors, in 4:2:0
    /// (chroma is shared between pixels, so edges are looser) and 4:4:4.
    #[test]
    fn an_avif_picture_opens_with_its_colors() {
        blocks_look_right(&rgb(BLOCKS), 14);
        blocks_look_right(&rgb(BLOCKS_444), 8);
        let (img, to_srgb) = decode(BLOCKS).unwrap();
        assert!(
            matches!(img, DynamicImage::ImageRgb8(_)),
            "8 bits stay 8 bits"
        );
        assert!(to_srgb.is_none());
    }

    /// F-23: more than 8 bits per color open as 16 bits, with the same
    /// colors, and the header says so.
    #[test]
    fn a_10_bit_avif_opens_as_16_bits() {
        let (img, _) = decode(BLOCKS_10).unwrap();
        assert!(matches!(img, DynamicImage::ImageRgb16(_)));
        blocks_look_right(&img.to_rgb8(), 14);
        assert_eq!(deep_bits(BLOCKS_10), Some(10));
        assert_eq!(deep_bits(BLOCKS), None);
    }

    /// F-23: a monochrome picture comes out gray.
    #[test]
    fn a_monochrome_avif_is_gray() {
        let img = rgb(GRAY);
        assert_eq!((img.width(), img.height()), (64, 48));
        for (x, y) in [(16, 12), (48, 12), (16, 36), (48, 36)] {
            let p = px(&img, x, y);
            assert!(
                p[0].abs_diff(p[1]) <= 3 && p[1].abs_diff(p[2]) <= 3,
                "{p:?}"
            );
        }
        // Red and blue differ in lightness.
        assert!(px(&img, 16, 12)[0] > px(&img, 16, 36)[0]);
    }

    /// F-23: an alpha plane becomes the picture's transparency.
    #[test]
    fn an_avif_with_alpha_keeps_its_transparency() {
        let (img, _) = decode(ALPHA).unwrap();
        let rgba = img.to_rgba8();
        assert_eq!(rgba.get_pixel(16, 12)[3], 255);
        assert_eq!(rgba.get_pixel(48, 12)[3], 0);
        assert_eq!(rgba.get_pixel(48, 36)[3], 0);
        assert!(near(
            [
                rgba.get_pixel(16, 12)[0],
                rgba.get_pixel(16, 12)[1],
                rgba.get_pixel(16, 12)[2]
            ],
            [220, 30, 30],
            14
        ));
    }

    /// F-23: tiles of a grid are laid out in raster order.
    #[test]
    fn tiles_of_a_grid_are_laid_out_side_by_side() {
        let tile = |b: &[u8]| {
            let mut dec = HeifDecoder::new(ZCursor::new(b));
            dec.av1_image(false).unwrap().unwrap()
        };
        let (l, r) = (tile(LEFT), tile(RIGHT));
        let grid = Av1Image {
            width: 64,
            height: 48,
            cols: 2,
            tiles: vec![l.tiles[0].clone(), r.tiles[0].clone()],
            steps: Vec::new(),
            nclx: l.nclx,
            bits: 8,
        };
        let (canvas, _) = canvas_rgb(&grid, grid.nclx).unwrap();
        let at = |x: usize, y: usize| {
            let o = (y * 64 + x) * 3;
            [0, 1, 2].map(|i| (canvas[o + i] >> 8) as u8)
        };
        assert!(near(at(16, 12), [220, 30, 30], 10), "{:?}", at(16, 12));
        assert!(near(at(48, 12), [30, 200, 30], 10), "{:?}", at(48, 12));
        assert!(near(at(48, 36), [128, 128, 128], 10), "{:?}", at(48, 36));
    }

    /// F-23: rotation, mirroring and crop, on a 3 x 2 picture of 1-channel
    /// pixels numbered 0 to 5 (row 0: 0 1 2; row 1: 3 4 5).
    #[test]
    fn rotation_mirroring_and_crop_are_applied_in_order() {
        let src: Vec<u16> = (0..6).collect();
        let go = |steps: &[ImageStep]| apply_steps(src.clone(), 3, 2, 1, steps).unwrap();
        // Counter-clockwise by 90: the top right becomes the top left.
        assert_eq!(go(&[ImageStep::Rotate(90)]), (vec![2, 5, 1, 4, 0, 3], 2, 3));
        assert_eq!(
            go(&[ImageStep::Rotate(180)]),
            (vec![5, 4, 3, 2, 1, 0], 3, 2)
        );
        assert_eq!(
            go(&[ImageStep::Rotate(270)]),
            (vec![3, 0, 4, 1, 5, 2], 2, 3)
        );
        assert_eq!(
            go(&[ImageStep::FlipLeftRight]),
            (vec![2, 1, 0, 5, 4, 3], 3, 2)
        );
        assert_eq!(
            go(&[ImageStep::FlipTopBottom]),
            (vec![3, 4, 5, 0, 1, 2], 3, 2)
        );
        let crop = ImageStep::Crop {
            left: 1,
            top: 0,
            width: 2,
            height: 2,
        };
        assert_eq!(go(&[crop]), (vec![1, 2, 4, 5], 2, 2));
        // In order: a crop, then a rotation of what is left.
        assert_eq!(go(&[crop, ImageStep::Rotate(90)]), (vec![2, 5, 1, 4], 2, 2));
        let outside = ImageStep::Crop {
            left: 2,
            top: 0,
            width: 2,
            height: 2,
        };
        assert!(apply_steps(src.clone(), 3, 2, 1, &[outside]).is_err());
    }

    /// F-23: Display P3 colors become sRGB (a saturated P3 green is outside
    /// sRGB and clips), grays stay gray, and sRGB primaries change nothing.
    #[test]
    fn display_p3_primaries_are_converted_to_srgb() {
        let mut gray = vec![30000u16, 30000, 30000];
        primaries_to_srgb(&mut gray, 3, 12);
        assert!(gray.iter().all(|&v| v.abs_diff(30000) < 40), "{gray:?}");
        let mut p3 = vec![20000u16, 50000, 20000];
        primaries_to_srgb(&mut p3, 3, 12);
        assert!(p3[1] >= 50000, "more saturated in sRGB numbers: {p3:?}");
        assert!(p3[0] < 20000, "{p3:?}");
        let mut same = vec![1000u16, 20000, 60000];
        primaries_to_srgb(&mut same, 3, 1);
        assert_eq!(same, vec![1000, 20000, 60000]);
    }

    /// F-23: an animated AVIF, a damaged file and a cut-short one say so;
    /// none panics.
    #[test]
    fn animated_cut_short_and_damaged_files_are_errors() {
        let seq = b"\0\0\0\x18ftypavis\0\0\0\0avismsf1".to_vec();
        assert!(matches!(decode(&seq), Err(Error::NotYet(_))));
        for n in [20, 100, 200, BLOCKS.len() - 10] {
            assert!(decode(&BLOCKS[..n]).is_err(), "cut at {n}");
        }
        // Flipped bytes, every one of them in four files: an error or a
        // picture, never a panic or an abort (the decoder panics on some
        // damaged streams; its functions unwind, see vendor/rav1d).
        for file in [BLOCKS, BLOCKS_10, ALPHA, GRAY] {
            for at in 0..file.len() {
                for flip in [0xFF, 0x55, 0x01] {
                    let mut b = file.to_vec();
                    b[at] ^= flip;
                    let _ = decode(&b);
                }
            }
        }
    }
    /// F-24: an ISO 21496-1 `tmap` item gives the gain map (its second
    /// input) and the metadata.
    #[test]
    fn iso_gain_map_is_read_from_the_tone_map_item() {
        use crate::formats::gainmap::Recipe;
        let (map, recipe) = gain_map(HDR_TMAP).expect("a gain map");
        assert_eq!((map.w, map.h), (32, 24));
        assert!(
            map.px[0][0] < 8 && map.px[31][0] > 247,
            "{:?}",
            (map.px[0], map.px[31])
        );
        let Recipe::Adobe {
            min,
            max,
            gamma,
            offset_sdr,
            offset_hdr,
        } = recipe
        else {
            panic!("{recipe:?}");
        };
        assert_eq!((min[0], max[0], gamma[0]), (0.0, 2.0, 1.0));
        assert_eq!((offset_sdr[0], offset_hdr[0]), (1.0 / 64.0, 1.0 / 64.0));
        // The base still opens as the blocks picture.
        assert_eq!(decode(HDR_TMAP).unwrap().0.to_rgb8().dimensions(), (64, 48));
    }

    /// F-24: an AVIF without a gain map has none.
    #[test]
    fn an_avif_without_a_gain_map_has_none() {
        for f in [BLOCKS, BLOCKS_444, BLOCKS_10, GRAY, ALPHA] {
            assert!(gain_map(f).is_none());
        }
        assert!(gain_map(b"").is_none());
    }

    /// F-24: files cut anywhere and gain maps with bytes changed never panic;
    /// the gain map is either read or absent.
    #[test]
    fn damaged_gain_maps_never_panic() {
        for cut in (0..HDR_TMAP.len()).step_by(5) {
            let _ = gain_map(&HDR_TMAP[..cut]);
        }
        let mdat = HDR_TMAP.windows(4).position(|w| w == b"mdat").unwrap() + 4;
        for at in mdat..HDR_TMAP.len() {
            for v in [0x00, 0xFF, 0x55] {
                let mut b = HDR_TMAP.to_vec();
                b[at] = v;
                if let Some((m, _)) = gain_map(&b) {
                    assert_eq!(m.px.len(), m.w * m.h);
                }
            }
        }
    }
    const HDR_PQ: &[u8] = include_bytes!("../../tests/data/hdr-pq.avif");
    const HDR_HLG: &[u8] = include_bytes!("../../tests/data/hdr-hlg.avif");

    /// F-27: the transfer curves at their known points.
    #[test]
    fn pq_and_hlg_curves() {
        // PQ: 0 is black, 1 is 10000 nits, 0.508 is 100 nits.
        assert_eq!(pq_nits(0.0), 0.0);
        assert!((pq_nits(1.0) - 10_000.0).abs() < 5.0, "{}", pq_nits(1.0));
        assert!((pq_nits(0.508_078) - 100.0).abs() < 0.5);
        // HLG: 0.5 is a twelfth of the scene's white, 1 is all of it.
        assert!((hlg_scene(0.5) - 1.0 / 12.0).abs() < 1e-4);
        assert!((hlg_scene(1.0) - 1.0).abs() < 1e-4);
    }

    /// F-27: an HDR AVIF (PQ or HLG) is told by its color description and
    /// opens as light: its left half is 203 nits (1.0), its right half 1000
    /// nits (4.93 times that).
    #[test]
    fn an_hdr_avif_opens_as_light() {
        assert!(!is_hdr(BLOCKS) && !is_hdr(b"") && !is_hdr(HDR_TMAP));
        for (name, file) in [("PQ", HDR_PQ), ("HLG", HDR_HLG)] {
            assert!(is_hdr(file), "{name}");
            let stack = open_stack(file).unwrap();
            let l = stack.layers[0].light().expect("light");
            let at = |x: usize, y: usize| l.px[y * 64 + x].map(|v| v.to_f32());
            for c in 0..3 {
                assert!(
                    (at(10, 10)[c] - 1.0).abs() < 0.04,
                    "{name} left {:?}",
                    at(10, 10)
                );
                assert!(
                    (at(50, 40)[c] - 4.926).abs() < 0.25,
                    "{name} right {:?}",
                    at(50, 40)
                );
            }
            // As a flat picture: cut at white.
            let flat = decode(file).unwrap().0.to_rgb8();
            assert!(flat.get_pixel(50, 40).0.iter().all(|&v| v == 255));
        }
    }

    /// F-27: damaged and cut-short HDR files never panic.
    #[test]
    fn damaged_hdr_files_never_panic() {
        for file in [HDR_PQ, HDR_HLG] {
            for cut in (0..file.len()).step_by(7) {
                let _ = open_stack(&file[..cut]);
                let _ = decode(&file[..cut]);
            }
            for at in 0..file.len() {
                for v in [0x00, 0xFF, 0x55] {
                    let mut b = file.to_vec();
                    b[at] = v;
                    if let Ok(s) = open_stack(&b) {
                        assert_eq!(s.layers.len(), 1);
                    }
                }
            }
        }
    }
}
