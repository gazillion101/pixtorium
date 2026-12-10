//! Reading Photoshop documents (PSD, and PSB for large ones), following
//! Adobe's published file format specification: the layers with their
//! names, visibility, opacity, blend modes and masks, or the merged image
//! when there are none. Groups are flattened into the layer list (a layer
//! shows when it and its groups do); adjustment layers become Pixtorium's
//! where there is one (invert, levels); what can't be kept is listed in
//! the notes.

use super::{Error, Result};
use crate::core::{Image, Mask, checked_area};
use crate::engine::blend::BlendMode;
use crate::engine::layers::{Content, Layer, LayerData, Stack};
use crate::ops::develop::color::linear_to_srgb;

pub fn is_psd(bytes: &[u8]) -> bool {
    bytes.len() >= 26 && &bytes[..4] == b"8BPS" && matches!(bytes[5], 1 | 2) && bytes[4] == 0
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    /// PSB: some lengths are 8 bytes.
    big: bool,
}

fn corrupt(what: &str) -> Error {
    Error::Corrupt(format!("PSD: {what}"))
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&e| e <= self.b.len())
            .ok_or_else(|| corrupt("the file ends early"))?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        let s = self.take(2)?;
        Ok(u16::from_be_bytes([s[0], s[1]]))
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }
    fn u32(&mut self) -> Result<u32> {
        let s = self.take(4)?;
        Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }
    fn u64(&mut self) -> Result<u64> {
        let s = self.take(8)?;
        Ok(u64::from_be_bytes(s.try_into().unwrap()))
    }
    /// A section length: 4 bytes, or 8 in PSB where `wide`.
    fn len(&mut self, wide: bool) -> Result<usize> {
        let n = if self.big && wide {
            self.u64()?
        } else {
            self.u32()? as u64
        };
        usize::try_from(n).map_err(|_| corrupt("a length is too large"))
    }
    fn sub(&mut self, n: usize) -> Result<Reader<'a>> {
        Ok(Reader {
            b: self.take(n)?,
            at: 0,
            big: self.big,
        })
    }
    fn left(&self) -> usize {
        self.b.len() - self.at
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Bitmap,
    Gray,
    Indexed,
    Rgb,
    Cmyk,
    Duotone,
}

struct Header {
    w: usize,
    h: usize,
    channels: usize,
    depth: u16,
    mode: Mode,
    palette: Vec<u8>,
}

/// One channel's samples, as 0..255.
type Plane = Vec<u8>;

/// Unpacks PackBits (RLE) into `out` (exactly its length).
/// PackBits for the other Photoshop readers.
pub(crate) fn unpack_bits(src: &[u8], out: &mut [u8]) -> Result<()> {
    packbits(src, out)
}

fn packbits(src: &[u8], out: &mut [u8]) -> Result<()> {
    let (mut i, mut o) = (0, 0);
    while o < out.len() {
        let n = *src.get(i).ok_or_else(|| corrupt("short RLE data"))? as i8;
        i += 1;
        if n >= 0 {
            let k = n as usize + 1;
            let s = src.get(i..i + k).ok_or_else(|| corrupt("short RLE data"))?;
            let k = k.min(out.len() - o);
            out[o..o + k].copy_from_slice(&s[..k]);
            i += n as usize + 1;
            o += k;
        } else if n != -128 {
            let k = ((1 - n as isize) as usize).min(out.len() - o);
            let v = *src.get(i).ok_or_else(|| corrupt("short RLE data"))?;
            out[o..o + k].fill(v);
            i += 1;
            o += k;
        }
    }
    Ok(())
}

fn inflate(src: &[u8], len: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::with_capacity(len);
    flate2::read::ZlibDecoder::new(src)
        .take(len as u64)
        .read_to_end(&mut out)
        .map_err(|e| corrupt(&format!("zip data: {e}")))?;
    if out.len() < len {
        return Err(corrupt("short zip data"));
    }
    Ok(out)
}

/// Undoes zip-with-prediction (row deltas of `bytes`-wide samples; 32-bit
/// samples are also split into byte planes); `rows` counts the rows of all
/// the channels stored one after another.
fn unpredict(data: &mut [u8], w: usize, rows: usize, bytes: usize) {
    match bytes {
        1 => {
            for row in data.chunks_mut(w).take(rows) {
                for x in 1..row.len() {
                    row[x] = row[x].wrapping_add(row[x - 1]);
                }
            }
        }
        2 => {
            for row in data.chunks_mut(w * 2).take(rows) {
                for x in 1..row.len() / 2 {
                    let p = u16::from_be_bytes([row[2 * x - 2], row[2 * x - 1]]);
                    let v = u16::from_be_bytes([row[2 * x], row[2 * x + 1]]).wrapping_add(p);
                    row[2 * x..2 * x + 2].copy_from_slice(&v.to_be_bytes());
                }
            }
        }
        _ => {
            for row in data.chunks_mut(w * 4).take(rows) {
                for x in 1..row.len() {
                    row[x] = row[x].wrapping_add(row[x - 1]);
                }
                let planes = row.to_vec();
                for x in 0..w {
                    for k in 0..4 {
                        row[4 * x + k] = planes[k * w + x];
                    }
                }
            }
        }
    }
}

/// Samples of `depth` bits to 0..255.
fn to_8bit(raw: &[u8], n: usize, depth: u16) -> Plane {
    match depth {
        1 => (0..n)
            .map(|i| {
                // Bitmap: 1 is black. Rows are padded to bytes by the caller.
                if raw[i / 8] >> (7 - i % 8) & 1 == 1 {
                    0
                } else {
                    255
                }
            })
            .collect(),
        8 => raw[..n].to_vec(),
        16 => (0..n).map(|i| raw[2 * i]).collect(),
        _ => (0..n)
            .map(|i| {
                let v = f32::from_be_bytes(raw[4 * i..4 * i + 4].try_into().unwrap());
                // 32-bit documents are linear light.
                (linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8
            })
            .collect(),
    }
}

fn row_bytes(w: usize, depth: u16) -> usize {
    if depth == 1 {
        w.div_ceil(8)
    } else {
        w * depth as usize / 8
    }
}

/// One channel of a layer: compression, then the data, `w` x `h`.
fn layer_channel(data: &[u8], w: usize, h: usize, depth: u16, big: bool) -> Result<Plane> {
    let mut r = Reader {
        b: data,
        at: 0,
        big,
    };
    let compression = r.u16()?;
    let rb = row_bytes(w, depth);
    let raw = decompress(&mut r, compression, w, h, rb, depth, 1)?;
    if depth == 1 {
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            out.extend(to_8bit(&raw[y * rb..], w, 1));
        }
        return Ok(out);
    }
    Ok(to_8bit(&raw, w * h, depth))
}

/// `planes` channels of `h` rows of `rb` bytes, after the compression word.
fn decompress(
    r: &mut Reader,
    compression: u16,
    w: usize,
    h: usize,
    rb: usize,
    depth: u16,
    planes: usize,
) -> Result<Vec<u8>> {
    let total = rb
        .checked_mul(h)
        .and_then(|v| v.checked_mul(planes))
        .ok_or_else(|| corrupt("too large"))?;
    match compression {
        0 => Ok(r.take(total)?.to_vec()),
        1 => {
            let rows = h * planes;
            let mut counts = Vec::with_capacity(rows);
            for _ in 0..rows {
                counts.push(if r.big {
                    r.u32()? as usize
                } else {
                    r.u16()? as usize
                });
            }
            let mut out = vec![0u8; total];
            for (k, n) in counts.into_iter().enumerate() {
                let src = r.take(n)?;
                packbits(src, &mut out[k * rb..(k + 1) * rb])?;
            }
            Ok(out)
        }
        2 | 3 => {
            let rest = r.take(r.left())?;
            let mut out = inflate(rest, total)?;
            if compression == 3 {
                unpredict(&mut out, w, h * planes, (depth as usize / 8).max(1));
            }
            Ok(out)
        }
        c => Err(Error::Unsupported(format!("PSD compression {c}"))),
    }
}

fn blend_of(key: &[u8]) -> Option<BlendMode> {
    Some(match key {
        b"norm" | b"pass" => BlendMode::Normal,
        b"dark" => BlendMode::Darken,
        b"mul " => BlendMode::Multiply,
        b"idiv" => BlendMode::ColorBurn,
        b"lite" => BlendMode::Lighten,
        b"scrn" => BlendMode::Screen,
        b"div " => BlendMode::ColorDodge,
        b"lddg" => BlendMode::Add,
        b"over" => BlendMode::Overlay,
        b"sLit" => BlendMode::SoftLight,
        b"hLit" => BlendMode::HardLight,
        b"lLit" => BlendMode::LinearLight,
        b"lbrn" => BlendMode::LinearBurn,
        b"dkCl" => BlendMode::DarkerColor,
        b"lgCl" => BlendMode::LighterColor,
        b"vLit" => BlendMode::VividLight,
        b"pLit" => BlendMode::PinLight,
        b"hMix" => BlendMode::HardMix,
        b"fdiv" => BlendMode::Divide,
        b"diff" => BlendMode::Difference,
        b"smud" => BlendMode::Exclusion,
        b"fsub" => BlendMode::Subtract,
        b"hue " => BlendMode::Hue,
        b"sat " => BlendMode::Saturation,
        b"colr" => BlendMode::Color,
        b"lum " => BlendMode::Luminosity,
        _ => return None,
    })
}

/// Photoshop's adjustment layers, by their key, for the notes.
fn adjustment_name(key: &[u8]) -> Option<&'static str> {
    Some(match key {
        b"levl" => "Levels",
        b"curv" => "Curves",
        b"brit" => "Brightness/Contrast",
        b"expA" => "Exposure",
        b"vibA" => "Vibrance",
        b"hue2" | b"hue " => "Hue/Saturation",
        b"blnc" => "Color Balance",
        b"blwh" => "Black & White",
        b"phfl" => "Photo Filter",
        b"mixr" => "Channel Mixer",
        b"clrL" => "Color Lookup",
        b"nvrt" => "Invert",
        b"post" => "Posterize",
        b"thrs" => "Threshold",
        b"grdm" => "Gradient Map",
        b"selc" => "Selective Color",
        _ => return None,
    })
}

#[derive(Default)]
struct Record {
    rect: (i32, i32, i32, i32),
    channels: Vec<(i16, usize)>,
    blend: Vec<u8>,
    opacity: u8,
    clipped: bool,
    hidden: bool,
    name: String,
    mask_rect: Option<(i32, i32, i32, i32, u8)>,
    real_mask_rect: Option<(i32, i32, i32, i32, u8)>,
    mask_disabled: bool,
    /// The user mask was rendered from the vector mask (a copy of it).
    mask_from_render: bool,
    /// lsct: 1 or 2 an open or closed group, 3 the end of one.
    section: u32,
    /// lsct's own blend mode for a group, when it has one: Photoshop keeps
    /// Pass Through there, the record's mode then saying Normal.
    section_blend: Option<Vec<u8>>,
    /// An artboard's rectangle and background color.
    artboard: Option<Artboard>,
    fill: Option<u8>,
    adjustment: Option<(&'static str, Vec<u8>, [u8; 4])>,
    /// A solid color fill layer (or shape).
    solid: Option<[u8; 3]>,
    /// Gradient or pattern fill, which aren't drawn.
    other_fill: Option<&'static str>,
    /// The vector mask's path data (vmsk/vsms).
    vector: Option<Vec<u8>>,
    /// Mask density (0..255) and feather (pixels): user mask, vector mask.
    density: (u8, u8),
    feather: (f64, f64),
    effects: bool,
    /// A shape with a stroke: only its pixels show the stroke.
    stroked: bool,
    /// Brightness/Contrast's settings (CgEd), newer than its brit block.
    cged: Option<Vec<u8>>,
    /// A gradient or pattern fill's descriptor block (GdFl, PtFl).
    fill_desc: Option<([u8; 4], Vec<u8>)>,
    /// The layer style's descriptor block (lfx2 / lmfx).
    fx: Option<Vec<u8>>,
    /// "Blend interior effects as group": fill opacity applies to them.
    interior_group: bool,
    /// "Blend clipped layers as group" off (S-6).
    clip_separate: bool,
}

/// S-6: what of a clipping base goes over the layers clipped to it.
#[derive(Clone, Copy)]
enum Lift {
    /// Its own interior styles, drawn into a layer.
    Styles,
    /// One of its effects already drawn as a layer.
    Effect,
}

/// L-140: an interior effect, which a base draws over its clipped layers.
fn interior_kind(k: crate::engine::styles::StyleKind) -> bool {
    use crate::engine::styles::StyleKind as K;
    matches!(
        k,
        K::ColorOverlay | K::GradientOverlay | K::Satin | K::InnerGlow
    )
}

/// S-6: the bases' interior effects moved over the layers clipped to them
/// (`out` and `clip` bottom first; `lift` by place in `out` top first, as
/// it was pushed). A base with no layer clipped to it keeps them.
fn lift_interior(
    out: &mut Vec<Layer>,
    clip: &mut Vec<Option<bool>>,
    lift: Vec<(usize, Lift)>,
    w: usize,
    h: usize,
) {
    let len = out.len();
    let mut lift: Vec<(usize, Lift)> = lift.into_iter().map(|(i, k)| (len - 1 - i, k)).collect();
    // The top first, so that the places below stay.
    lift.sort_by_key(|l| std::cmp::Reverse(l.0));
    for (at, kind) in lift {
        let d = out[at].depth;
        // The last layer clipped to this base: past the base's other
        // effects (never clipped, never a base) and the clipped groups'
        // contents.
        let mut last = None;
        for i in at + 1..out.len() {
            let l = &out[i];
            if l.depth > d || (l.depth == d && clip[i].is_none()) {
                continue;
            }
            if l.depth == d && clip[i] == Some(true) {
                last = Some(i);
                continue;
            }
            break;
        }
        let Some(last) = last else {
            continue;
        };
        match kind {
            Lift::Effect => {
                let l = out.remove(at);
                let c = clip.remove(at);
                out.insert(last, l);
                clip.insert(last, c);
            }
            Lift::Styles => {
                let base = &mut out[at];
                let Content::Pixels { alpha, .. } = &base.content else {
                    continue;
                };
                let solid: Vec<f32> = alpha.data.iter().map(|v| *v as f32 / 255.0).collect();
                let cover: Vec<f32> = match &base.mask {
                    Some(m) => solid
                        .iter()
                        .zip(&m.data)
                        .map(|(a, m)| a * *m as f32 / 255.0)
                        .collect(),
                    None => solid.clone(),
                };
                let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
                for (i, a) in cover.iter().enumerate() {
                    if *a > 0.0 {
                        let (x, y) = (i % w, i / w);
                        x0 = x0.min(x);
                        y0 = y0.min(y);
                        x1 = x1.max(x + 1);
                        y1 = y1.max(y + 1);
                    }
                }
                let (inner, rest): (Vec<_>, Vec<_>) = base
                    .styles
                    .iter()
                    .cloned()
                    .partition(|s| s.enabled && interior_kind(s.kind));
                if x1 <= x0 {
                    continue;
                }
                let bounds = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
                let drawn =
                    crate::engine::style_draw::render(&inner, &cover, Some(&solid), w, h, bounds);
                let (name, visible, opacity, depth) =
                    (base.name.clone(), base.visible, base.opacity, base.depth);
                base.styles = rest;
                for (k, e) in drawn.into_iter().filter(|e| e.above).enumerate() {
                    let layer = Layer::from(LayerData {
                        styles: Vec::new(),
                        id: 0,
                        name: format!("{name} · {}", e.name),
                        visible,
                        opacity: (opacity as f32 * e.opacity).round() as u8,
                        blend: e.blend,
                        mask: None,
                        content: Content::Pixels {
                            img: e.img,
                            alpha: e.alpha,
                        },
                        text: None,
                        lock: Default::default(),
                        clipped: false,
                        depth,
                        expanded: true,
                        deep: None,
                        light: None,
                    });
                    out.insert(last + 1 + k, layer);
                    clip.insert(last + 1 + k, None);
                }
            }
        }
    }
}

fn rect(r: &mut Reader) -> Result<(i32, i32, i32, i32)> {
    Ok((r.i32()?, r.i32()?, r.i32()?, r.i32()?))
}

fn record(r: &mut Reader) -> Result<Record> {
    let mut rec = Record {
        rect: rect(r)?,
        ..Record::default()
    };
    let n = r.u16()? as usize;
    if n > 56 {
        return Err(corrupt("too many channels"));
    }
    for _ in 0..n {
        let id = r.i16()?;
        rec.channels.push((id, r.len(true)?));
    }
    if r.take(4)? != b"8BIM" {
        return Err(corrupt("bad blend mode signature"));
    }
    rec.blend = r.take(4)?.to_vec();
    rec.opacity = r.u8()?;
    rec.clipped = r.u8()? == 1;
    let flags = r.u8()?;
    rec.hidden = flags & 2 != 0;
    r.u8()?;
    let extra = r.len(false)?;
    let mut e = r.sub(extra)?;
    // Layer mask.
    rec.density = (255, 255);
    let m = e.len(false)?;
    if m > 0 {
        let mut mr = e.sub(m)?;
        let (t, l, b, rr) = rect(&mut mr)?;
        let default = mr.u8()?;
        let mflags = mr.u8()?;
        rec.mask_disabled = mflags & 2 != 0;
        rec.mask_from_render = mflags & 8 != 0;
        rec.mask_rect = Some((t, l, b, rr, default));
        rec.density = (255, 255);
        // The real mask's header (only with a real mask channel), then
        // the parameters, which may sit in the short form's padding.
        if m >= 36 && rec.channels.iter().any(|c| c.0 == -3) {
            let _real_flags = mr.u8()?;
            let real_default = mr.u8()?;
            let (t, l, b, rr) = rect(&mut mr)?;
            rec.real_mask_rect = Some((t, l, b, rr, real_default));
        }
        if mflags & 16 != 0 && mr.left() > 0 {
            let params = mr.u8()?;
            if params & 1 != 0 {
                rec.density.0 = mr.u8()?;
            }
            if params & 2 != 0 {
                rec.feather.0 = f64::from_bits(mr.u64()?);
            }
            if params & 4 != 0 {
                rec.density.1 = mr.u8()?;
            }
            if params & 8 != 0 {
                rec.feather.1 = f64::from_bits(mr.u64()?);
            }
        }
    }
    // Blending ranges.
    let br = e.len(false)?;
    e.take(br)?;
    // Name: a Pascal string padded to 4.
    let k = e.u8()? as usize;
    rec.name = String::from_utf8_lossy(e.take(k)?).into_owned();
    e.take((4 - (k + 1) % 4) % 4)?;
    // Additional information.
    while e.left() >= 12 {
        let sig = e.take(4)?;
        if sig != b"8BIM" && sig != b"8B64" {
            break;
        }
        let key: [u8; 4] = e.take(4)?.try_into().unwrap();
        let wide = matches!(
            &key,
            b"LMsk"
                | b"Lr16"
                | b"Lr32"
                | b"Layr"
                | b"Mt16"
                | b"Mt32"
                | b"Mtrn"
                | b"Alph"
                | b"FMsk"
                | b"lnk2"
                | b"FEid"
                | b"FXid"
                | b"PxSD"
        );
        let n = e.len(wide)?;
        let mut d = e.sub(n.min(e.left()))?;
        match &key {
            b"luni" => {
                let count = d.u32()? as usize;
                let units: Vec<u16> = (0..count).map_while(|_| d.u16().ok()).collect();
                rec.name = String::from_utf16_lossy(&units)
                    .trim_end_matches('\0')
                    .to_string();
            }
            b"lsct" | b"lsdk" => {
                rec.section = d.u32()?;
                if d.left() >= 8 && d.take(4)? == b"8BIM" {
                    rec.section_blend = Some(d.take(4)?.to_vec());
                }
            }
            b"iOpa" => rec.fill = Some(d.u8()?),
            // F-3 (psd-complete.md): an artboard: its rectangle and background (white, black,
            // transparent or a color of its own).
            b"artb" | b"artd" | b"abdd" => {
                let v = d.take(d.left())?;
                if let Some(a) = super::descriptor::read_versioned(v) {
                    let color = match a.num("artboardBackgroundType").unwrap_or(1.0) as i32 {
                        2 => Some([0, 0, 0]),
                        3 => None,
                        4 => descriptor_color(v),
                        _ => Some([255, 255, 255]),
                    };
                    if let Some(r) = a.obj("artboardRect") {
                        let n = |k: &str| r.num(k).unwrap_or(0.0).round() as i32;
                        rec.artboard = Some(((n("Left"), n("Top "), n("Rght"), n("Btom")), color));
                    }
                }
            }
            b"infx" => rec.interior_group = d.u8()? != 0,
            b"clbl" => rec.clip_separate = d.u8()? == 0,
            // Shapes keep their fill as vector content (newer files) or
            // as a solid color sheet.
            b"SoCo" | b"vscg" => {
                let v = d.take(d.left())?;
                // vscg names its content first: a color, gradient or pattern.
                let inner: Option<[u8; 4]> = (key == *b"vscg")
                    .then(|| v.get(..4).and_then(|k| k.try_into().ok()))
                    .flatten();
                match inner.as_ref().map(|k| &k[..]) {
                    Some(b"GdFl") | Some(b"PtFl") => {
                        let k = inner.unwrap();
                        rec.other_fill = Some(if &k == b"GdFl" { "gradient" } else { "pattern" });
                        rec.fill_desc = Some((k, v[4..].to_vec()));
                    }
                    _ => rec.solid = rec.solid.or(descriptor_color(v)),
                }
            }
            b"GdFl" | b"PtFl" => {
                rec.other_fill = Some(if &key == b"GdFl" {
                    "gradient"
                } else {
                    "pattern"
                });
                rec.fill_desc = rec
                    .fill_desc
                    .take()
                    .or(Some((key, d.take(d.left())?.to_vec())));
            }
            b"vmsk" | b"vsms" => rec.vector = Some(d.take(d.left())?.to_vec()),
            b"vstk" => {
                let v = d.take(d.left())?;
                let on = b"strokeEnabledbool";
                rec.stroked = v
                    .windows(on.len() + 1)
                    .any(|w| w[..on.len()] == on[..] && w[on.len()] == 1);
            }
            b"lrFX" => rec.effects = true,
            // The style's descriptor (lfxs is the newer object-based block);
            // lmfx (several effects of a kind) supersedes lfx2.
            b"lfx2" | b"lmfx" | b"lfxs" => {
                rec.effects = true;
                let v = d.take(d.left())?.to_vec();
                if &key == b"lmfx" || rec.fx.is_none() {
                    rec.fx = Some(v);
                }
            }
            b"CgEd" => rec.cged = Some(d.take(d.left())?.to_vec()),
            k => {
                if let Some(name) = adjustment_name(k) {
                    rec.adjustment = Some((name, d.take(d.left())?.to_vec(), key));
                }
            }
        }
    }
    Ok(rec)
}

/// A color in an action descriptor (as in a solid fill): its RGB
/// doubles, or gray.
fn descriptor_color(d: &[u8]) -> Option<[u8; 3]> {
    let num = |key: &[u8]| -> Option<f64> {
        let at = d.windows(key.len()).position(|w| w == key)? + key.len();
        let b: [u8; 8] = d.get(at..at + 8)?.try_into().ok()?;
        Some(f64::from_be_bytes(b))
    };
    let c = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    match (num(b"Rd  doub"), num(b"Grn doub"), num(b"Bl  doub")) {
        (Some(r), Some(g), Some(b)) => Some([c(r), c(g), c(b)]),
        _ => num(b"Gry doub").map(|g| [c(255.0 - g * 2.55); 3]),
    }
}

/// Rasterizes a vector mask (Photoshop path records, coordinates as
/// fractions of the image) at `w` x `h`, anti-aliased. None when disabled.
fn vector_mask(data: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    let mut r = Reader {
        b: data,
        at: 0,
        big: false,
    };
    r.u32().ok()?;
    let flags = r.u32().ok()?;
    if flags & 4 != 0 {
        return None;
    }
    let invert = flags & 1 != 0;
    // Components: (operation, subpaths of [preceding, anchor, leaving]).
    type Knot = [[f32; 2]; 3];
    type Subpath = (bool, Vec<Knot>);
    // (operation, even-odd fill rule, subpaths).
    let mut components: Vec<(i16, bool, Vec<Subpath>)> = Vec::new();
    let mut initial_fill = false;
    while r.left() >= 26 {
        let mut rec = r.sub(26).ok()?;
        let sel = rec.u16().ok()?;
        match sel {
            0 | 3 => {
                let _count = rec.u16().ok()?;
                let op = rec.i16().ok()?;
                // The record's next field is the shape's fill rule: 1 is
                // even-odd, 2 non-zero (a star drawn with itself crossing
                // is hollow in the first, solid in the second).
                let even_odd = rec.u16().ok()? == 1;
                let sub = (sel == 0, Vec::new());
                if op == -1 && !components.is_empty() {
                    components.last_mut()?.2.push(sub);
                } else {
                    components.push((op, even_odd, vec![sub]));
                }
            }
            1 | 2 | 4 | 5 => {
                let mut pt = || -> Option<[f32; 2]> {
                    let y = rec.i32().ok()? as f32 / 16_777_216.0 * h as f32;
                    let x = rec.i32().ok()? as f32 / 16_777_216.0 * w as f32;
                    Some([x, y])
                };
                let knot = [pt()?, pt()?, pt()?];
                if let Some((_, _, subs)) = components.last_mut()
                    && let Some(sub) = subs.last_mut()
                {
                    sub.1.push(knot);
                }
            }
            8 => initial_fill = rec.u16().ok()? == 1,
            _ => {}
        }
    }
    let n = w * h;
    let mut mask = vec![
        if initial_fill && components.is_empty() {
            1.0f32
        } else {
            0.0
        };
        n
    ];
    for (k, (op, even_odd, subs)) in components.iter().enumerate() {
        // Each subpath flattened into a polygon.
        let mut polys = Vec::new();
        for (closed, knots) in subs {
            if knots.len() < 2 {
                continue;
            }
            // An open path is filled as if closed by a straight line.
            let segments = if *closed {
                knots.len()
            } else {
                knots.len() - 1
            };
            let mut poly = Vec::new();
            for i in 0..segments {
                let (a, b) = (knots[i], knots[(i + 1) % knots.len()]);
                let (p0, p1, p2, p3) = (a[1], a[2], b[0], b[1]);
                for s in 0..16 {
                    let t = s as f32 / 16.0;
                    let u = 1.0 - t;
                    let c = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    poly.push([
                        c[0] * p0[0] + c[1] * p1[0] + c[2] * p2[0] + c[3] * p3[0],
                        c[0] * p0[1] + c[1] * p1[1] + c[2] * p2[1] + c[3] * p3[1],
                    ]);
                }
            }
            if !closed {
                poly.push(knots[knots.len() - 1][1]);
            }
            polys.push(poly);
        }
        if polys.is_empty() {
            continue;
        }
        let plane = fill_polygons(&polys, w, h, *even_odd);
        if k == 0 && matches!(op, 2 | 3) {
            mask.fill(1.0);
        }
        for (m, p) in mask.iter_mut().zip(&plane) {
            *m = match op {
                0 => *m + p - 2.0 * *m * p,
                2 => (*m - p).max(0.0),
                3 => *m * p,
                _ => *m + p - *m * p,
            };
        }
    }
    Some(
        mask.iter()
            .map(|&m| {
                let v = (m.clamp(0.0, 1.0) * 255.0).round() as u8;
                if invert { 255 - v } else { v }
            })
            .collect(),
    )
}

/// Coverage (0..1) of polygons filled with the non-zero rule, or the
/// even-odd rule: four sub-rows per pixel, exact horizontally.
fn fill_polygons(polys: &[Vec<[f32; 2]>], w: usize, h: usize, even_odd: bool) -> Vec<f32> {
    const SUB: usize = 4;
    let mut out = vec![0f32; w * h];
    let mut xs: Vec<(f32, i32)> = Vec::new();
    for y in 0..h {
        for s in 0..SUB {
            let sy = y as f32 + (s as f32 + 0.5) / SUB as f32;
            xs.clear();
            for poly in polys {
                for i in 0..poly.len() {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    if (a[1] <= sy) != (b[1] <= sy) {
                        let t = (sy - a[1]) / (b[1] - a[1]);
                        xs.push((a[0] + t * (b[0] - a[0]), if b[1] > a[1] { 1 } else { -1 }));
                    }
                }
            }
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            for k in 0..xs.len() {
                let before = wind;
                wind += xs[k].1;
                // Inside between the previous crossing and this one.
                let inside = if even_odd {
                    before & 1 != 0
                } else {
                    before != 0
                };
                if inside && k > 0 {
                    let (x0, x1) = (xs[k - 1].0.max(0.0), xs[k].0.min(w as f32));
                    let row = &mut out[y * w..(y + 1) * w];
                    let mut x = x0;
                    while x < x1 {
                        let px = x.floor() as usize;
                        if px >= w {
                            break;
                        }
                        let end = ((px + 1) as f32).min(x1);
                        row[px] += (end - x) / SUB as f32;
                        x = end;
                    }
                }
            }
        }
    }
    out
}

/// Color from a layer's channels: (id, plane) for its rectangle.
fn color(mode: Mode, get: &dyn Fn(i16) -> Option<Plane>, n: usize) -> Result<Vec<[u8; 3]>> {
    let ch = |id| get(id).unwrap_or_else(|| vec![0; n]);
    Ok(match mode {
        Mode::Rgb => {
            let (r, g, b) = (ch(0), ch(1), ch(2));
            (0..n).map(|i| [r[i], g[i], b[i]]).collect()
        }
        Mode::Cmyk => {
            // Stored inverted: 255 is no ink.
            let (c, m, y, k) = (ch(0), ch(1), ch(2), ch(3));
            (0..n)
                .map(|i| {
                    let f = |v: u8| ((v as u32 * k[i] as u32 + 127) / 255) as u8;
                    [f(c[i]), f(m[i]), f(y[i])]
                })
                .collect()
        }
        _ => {
            let g = ch(0);
            (0..n).map(|i| [g[i]; 3]).collect()
        }
    })
}

/// Two masks together (either may be absent).
fn times(a: Option<Mask>, b: Option<Mask>) -> Option<Mask> {
    match (a, b) {
        (Some(mut a), Some(b)) => {
            for (x, y) in a.data.iter_mut().zip(&b.data) {
                *x = ((*x as u32 * *y as u32 + 127) / 255) as u8;
            }
            Some(a)
        }
        (a, b) => a.or(b),
    }
}

/// Applies a mask's density (0..255: how much it hides) and feather.
fn soften(mut m: Mask, density: u8, feather: f64) -> Mask {
    // Photoshop allows up to 1000 pixels; a damaged value must not hang.
    if feather >= 0.5 {
        let r = (feather.min(1000.0) * 2.0).round() as usize;
        m = crate::engine::feather_mask(&m, r);
    }
    if density < 255 {
        for v in &mut m.data {
            *v = 255 - ((255 - *v as u32) * density as u32 / 255) as u8;
        }
    }
    m
}

/// Places a rectangle's samples into a full-size plane.
fn place(dst: &mut [u8], w: usize, h: usize, r: (i32, i32, i32, i32), src: &[u8]) {
    let (t, l, b, rr) = r;
    let rw = (rr - l).max(0) as usize;
    for y in t.max(0)..b.min(h as i32) {
        let sy = (y - t) as usize;
        for x in l.max(0)..rr.min(w as i32) {
            let sx = (x - l) as usize;
            dst[y as usize * w + x as usize] = src[sy * rw + sx];
        }
    }
}

/// The picture Photoshop saved with the file, all layers flattened (the
/// last section), in sRGB by the file's profile as the imported layers
/// are (F-34; `convert` false: in the file's own numbers, as the layers
/// of a file with adjustment layers stay): the reference the import is
/// compared with
/// (scripts/psd_corpus.py, spec-assurance phase 3).
pub fn photoshop_composite(bytes: &[u8], convert: bool) -> Result<Image> {
    let mut r = Reader {
        b: bytes,
        at: 0,
        big: false,
    };
    let hd = read_header(&mut r)?;
    // The document's ICC profile, so the picture is in sRGB as the
    // imported layers are (F-34).
    let n = r.len(false)?;
    let mut res = r.sub(n)?;
    let mut profile = None;
    while res.left() >= 12 {
        if res.take(4)? != b"8BIM" {
            break;
        }
        let id = res.u16()?;
        let k = res.u8()? as usize;
        res.take(k + (k + 1) % 2)?;
        let size = res.u32()? as usize;
        let d = res.sub(size.min(res.left()))?;
        if id == 0x040F {
            profile = Some(d.b[d.at..].to_vec());
        }
        if size % 2 == 1 && res.left() > 0 {
            res.take(1)?;
        }
    }
    let n = r.len(true)?;
    r.take(n)?;
    let img = merged(&mut r, &hd)?;
    let to_srgb = match hd.mode {
        Mode::Rgb | Mode::Gray if hd.depth != 32 && convert => profile
            .as_deref()
            .and_then(super::icc::ToSrgb::from_profile),
        _ => None,
    };
    Ok(match to_srgb {
        Some(t) => t.image(&img),
        None => img,
    })
}

/// The file's header and color-mode data: what the rest is read with.
fn read_header(r: &mut Reader) -> Result<Header> {
    r.take(4)?;
    r.big = r.u16()? == 2;
    r.take(6)?;
    let channels = r.u16()? as usize;
    let h = r.u32()? as usize;
    let w = r.u32()? as usize;
    let depth = r.u16()?;
    let mode = match r.u16()? {
        0 => Mode::Bitmap,
        1 => Mode::Gray,
        2 => Mode::Indexed,
        3 => Mode::Rgb,
        4 => Mode::Cmyk,
        8 => Mode::Duotone,
        m => {
            let name = match m {
                7 => "multichannel",
                9 => "Lab color",
                _ => "this color mode",
            };
            return Err(Error::Unsupported(format!("PSD in {name}")));
        }
    };
    if !matches!(depth, 1 | 8 | 16 | 32) {
        return Err(Error::Unsupported(format!("PSD with {depth}-bit channels")));
    }
    if w == 0 || h == 0 || checked_area(w, h).is_none() {
        return Err(Error::TooLarge(w, h));
    }
    let n = r.len(false)?;
    let palette = r.take(n)?.to_vec();
    Ok(Header {
        w,
        h,
        channels,
        depth,
        mode,
        palette,
    })
}

/// Decodes a PSD or PSB file into layers, with notes on what was left out
/// or changed.
pub fn decode(bytes: &[u8]) -> Result<(Stack, Vec<String>)> {
    let mut r = Reader {
        b: bytes,
        at: 0,
        big: false,
    };
    let hd = read_header(&mut r)?;
    let depth = hd.depth;
    // Image resources: the active ("target") layer.
    let n = r.len(false)?;
    let mut res = r.sub(n)?;
    let mut target = None;
    let mut profile: Option<Vec<u8>> = None;
    let (mut global_angle, mut global_altitude) = (120.0, 30.0);
    let mut ctx = Ctx::default();
    while res.left() >= 12 {
        if res.take(4)? != b"8BIM" {
            break;
        }
        let id = res.u16()?;
        let k = res.u8()? as usize;
        res.take(k + (k + 1) % 2)?;
        let size = res.u32()? as usize;
        let mut d = res.sub(size.min(res.left()))?;
        match id {
            0x0400 => target = d.u16().ok().map(|v| v as usize),
            // The document's ICC profile.
            0x040F => profile = Some(d.b[d.at..].to_vec()),
            // The global light for layer styles.
            0x040D => global_angle = d.u32().map(|v| v as i32 as f64).unwrap_or(120.0),
            0x0419 => global_altitude = d.u32().map(|v| v as i32 as f64).unwrap_or(30.0),
            _ => {}
        }
        if size % 2 == 1 && res.left() > 0 {
            res.take(1)?;
        }
    }
    let n = r.len(true)?;
    let mut lm = r.sub(n)?;
    let mut notes = Vec::new();
    ctx.angle = global_angle;
    ctx.linear = depth == 32;
    ctx.altitude = global_altitude;
    let mut layers = if n > 0 {
        let info = lm.len(true)?;
        let mut li = lm.sub(info)?;
        // The blocks after the layers first: patterns, and the layers of
        // deeper documents.
        let mut deep: Option<Reader> = None;
        if let Ok(gm) = lm.len(false) {
            let _ = lm.take(gm);
            while lm.left() >= 12 {
                let sig = lm.take(4)?;
                if sig != b"8BIM" && sig != b"8B64" {
                    break;
                }
                let key = lm.take(4)?;
                let n = lm.len(true)?;
                let d = lm.sub(n.min(lm.left()))?;
                if n % 4 != 0 {
                    let _ = lm.take((4 - n % 4).min(lm.left()));
                }
                match key {
                    b"Lr16" | b"Lr32" => deep = Some(d),
                    b"Patt" | b"Pat2" | b"Pat3" => {
                        ctx.patterns.extend(super::psd_paint::read_patterns(d.b))
                    }
                    _ => {}
                }
            }
        }
        let mut layers = if info > 0 {
            read_layers(&mut li, &hd, &mut notes, &ctx)?
        } else {
            Vec::new()
        };
        if layers.is_empty()
            && matches!(depth, 16 | 32)
            && let Some(mut d) = deep
        {
            layers = read_layers(&mut d, &hd, &mut notes, &ctx)?;
        }
        layers
    } else {
        Vec::new()
    };
    // F-34: what the file's own RGB or gray profile says the numbers mean
    // becomes sRGB, as for a JPEG. 32-bit files keep linear light; CMYK
    // profiles are not read.
    let to_srgb = match hd.mode {
        Mode::Rgb | Mode::Gray if depth != 32 => profile
            .as_deref()
            .and_then(super::icc::ToSrgb::from_profile),
        _ => None,
    };
    if layers.is_empty() {
        notes.clear();
        let mut img = merged(&mut r, &hd)?;
        if let Some(t) = &to_srgb {
            img = t.image(&img);
        }
        return Ok((Stack::new(img), notes));
    }
    // Adjustment layers work on the numbers of the file's own space and
    // Photoshop converts after composing them; a file with some keeps its
    // numbers (and says so) rather than have them act on converted ones.
    let adjusts = layers
        .iter()
        .any(|l| matches!(l.content, Content::Adjustment { .. }));
    if to_srgb.is_some() && adjusts {
        notes.push("Adjustment layers act on the file's own color numbers: its color profile is not applied.".to_string());
    } else if let Some(t) = &to_srgb {
        for l in &mut layers {
            if let Content::Pixels { img, .. } = &mut l.content {
                *img = t.image(img);
            }
        }
        notes.push("Converted from the file's color profile to sRGB.".to_string());
    }
    let active = target.unwrap_or(layers.len() - 1).min(layers.len() - 1);
    for l in &mut layers {
        if l.name.is_empty() {
            l.name = "Layer".into();
        }
    }
    Ok((Stack::from_layers(hd.w, hd.h, layers, active), notes))
}

/// An artboard's rectangle (left, top, right, bottom) and background color
/// (none: transparent).
type Artboard = ((i32, i32, i32, i32), Option<[u8; 3]>);

/// What the layers need from the rest of the file.
#[derive(Default)]
struct Ctx {
    patterns: Vec<super::psd_paint::Pattern>,
    /// The global light angle and altitude (degrees), for layer styles.
    angle: f64,
    altitude: f64,
    /// 32-bit documents keep colors in linear light.
    linear: bool,
}

/// A gradient (GdFl) or pattern (PtFl) fill block, drawn over the image.
fn draw_fill(
    key: &[u8; 4],
    data: &[u8],
    bounds: (f32, f32, f32, f32),
    w: usize,
    h: usize,
    ctx: &Ctx,
) -> Option<(Image, Mask)> {
    use super::psd_paint as paint;
    let d = super::descriptor::read_versioned(data)?;
    match key {
        b"GdFl" => {
            let (g, l) = paint::gradient_fill(&d, bounds, (w as f32, h as f32))?;
            if ctx.linear {
                // Blended in linear light, then encoded (precise in float).
                return Some(paint::draw_gradient_with(&g, &l, w, h, &linear_to_srgb));
            }
            Some(paint::draw_gradient(&g, &l, w, h))
        }
        _ => paint::pattern_fill(&d, &ctx.patterns, w, h),
    }
}

fn read_layers(
    r: &mut Reader,
    hd: &Header,
    notes: &mut Vec<String>,
    ctx: &Ctx,
) -> Result<Vec<Layer>> {
    let count = r.i16()?.unsigned_abs() as usize;
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        records.push(record(r)?);
    }
    let (w, h) = (hd.w, hd.h);
    let mut out = Vec::new();
    // Groups, innermost last: (visible, opacity, masks).
    let mut groups: Vec<(bool, u8, Option<Mask>, Option<Artboard>)> = Vec::new();
    let mut skipped: Vec<&'static str> = Vec::new();
    let mut odd_blend = Vec::new();
    let (mut clip, mut clipped_loose, mut effects) = (Vec::new(), 0, 0);
    // S-6: layers (by their place in `out` as it is pushed) whose interior
    // effects go over the layers clipped to them: a base's own styles, or
    // one of its effects drawn as a layer.
    let mut lift: Vec<(usize, Lift)> = Vec::new();
    let mut fills: Vec<&str> = Vec::new();
    let mut approximated: Vec<&'static str> = Vec::new();
    let mut styled_approx: Vec<&'static str> = Vec::new();
    // Records run bottom to top; a group's end marker comes first, its
    // folder record (name, visibility) last. So walk top to bottom.
    let mut data_at = Vec::with_capacity(records.len());
    for rec in &records {
        data_at.push(r.at);
        let total: usize = rec.channels.iter().map(|c| c.1).sum();
        r.take(total)?;
    }
    for k in (0..records.len()).rev() {
        let rec = &records[k];
        // L-100: the layers this record makes are inside every open group.
        let (first, depth) = (out.len(), groups.len() as u8);
        // Each channel's bytes.
        let mut at = data_at[k];
        let mut chans: Vec<(i16, &[u8])> = Vec::new();
        for &(id, len) in &rec.channels {
            chans.push((id, &r.b[at..at + len]));
            at += len;
        }
        let (t, l, b, rr) = rec.rect;
        let (lw, lh) = ((rr - l).max(0) as usize, (b - t).max(0) as usize);
        // Shapes and fill layers may store no pixels (just the compression
        // word per channel).
        let has_pixels = lw * lh > 0 && chans.iter().any(|c| c.0 >= 0 && c.1.len() > 2);
        if checked_area(lw.max(1), lh.max(1)).is_none() {
            return Err(corrupt("a layer is too large"));
        }
        let plane = |id: i16, cw: usize, chh: usize| -> Option<Plane> {
            let data = chans.iter().find(|c| c.0 == id)?.1;
            if cw == 0 || chh == 0 || data.len() < 2 {
                return None;
            }
            layer_channel(data, cw, chh, hd.depth, r.big).ok()
        };
        let real = chans.iter().any(|c| c.0 == -3);
        let user = if rec.mask_from_render && rec.vector.is_some() && !real {
            // Just the vector mask, rendered: use the vector mask itself.
            None
        } else {
            let (rect, id) = match (rec.real_mask_rect, rec.mask_rect) {
                (Some(m), _) if real => (Some(m), -3),
                (_, m) => (m, -2),
            };
            match rect {
                Some((mt, ml, mb, mr, default))
                    if !rec.mask_disabled && chans.iter().any(|c| c.0 == id) =>
                {
                    let (mw, mh) = ((mr - ml).max(0) as usize, (mb - mt).max(0) as usize);
                    let mut data = vec![default; w * h];
                    if let Some(p) = plane(id, mw, mh) {
                        place(&mut data, w, h, (mt, ml, mb, mr), &p);
                    }
                    Some(soften(Mask { w, h, data }, rec.density.0, rec.feather.0))
                }
                _ => None,
            }
        };
        // A shape or solid fill is drawn from its color and path, as
        // Photoshop does; a stroked one from its pixels, which hold the
        // stroke (and the fill).
        // Gradient and pattern shapes keep the pixels Photoshop rendered
        // when the file has them (exact); solid ones are drawn.
        let drawn = rec.solid.is_some() || (rec.fill_desc.is_some() && !has_pixels);
        let from_pixels = has_pixels && (!drawn || rec.stroked);
        let vector = rec
            .vector
            .as_deref()
            .filter(|_| !(drawn && from_pixels))
            .and_then(|v| vector_mask(v, w, h))
            .map(|data| soften(Mask { w, h, data }, rec.density.1, rec.feather.1));
        // The box a fill aligned with its layer spans: the shape's, else
        // the layer's, else where its layer mask shows it (a fill layer
        // keeps no pixels, so its box is its mask's), else the image.
        let fill_box = vector
            .as_ref()
            .and_then(crate::engine::catalog::mask_bounds)
            .map(|b| {
                (
                    b.x as f32,
                    b.y as f32,
                    (b.x + b.w) as f32,
                    (b.y + b.h) as f32,
                )
            })
            .or_else(|| (lw * lh > 0).then_some((l as f32, t as f32, rr as f32, b as f32)))
            .or_else(|| {
                user.as_ref()
                    .and_then(crate::engine::catalog::mask_bounds)
                    .map(|b| {
                        (
                            b.x as f32,
                            b.y as f32,
                            (b.x + b.w) as f32,
                            (b.y + b.h) as f32,
                        )
                    })
            })
            .unwrap_or((0.0, 0.0, w as f32, h as f32));
        let own = times(user, vector);
        match rec.section {
            // L-100: a group, kept as one (Photoshop's folder record): its
            // visibility, opacity, blend mode (Pass Through: "pass") and
            // mask are its own; 1 open, 2 closed in the Layers panel.
            1 | 2 => {
                // A group can be clipped (to the layer below it) and be a
                // base itself.
                clip.push(Some(rec.clipped));
                // S-5: the group's own styles (a drop shadow of the group as
                // a whole), when every effect is one of Pixtorium's and the
                // group has no fill opacity of its own.
                let group_styles = rec
                    .fx
                    .as_deref()
                    .and_then(super::descriptor::read_versioned)
                    .filter(|_| rec.fill.is_none_or(|f| f == 255) && !styles_as_layers())
                    .and_then(|d| {
                        let light = super::psd_style::Light {
                            angle: ctx.angle,
                            altitude: ctx.altitude,
                        };
                        super::psd_style::editable(&d, &light)
                    })
                    .unwrap_or_default();
                out.push(Layer::from(LayerData {
                    styles: group_styles,
                    id: 0,
                    name: rec.name.clone(),
                    visible: !rec.hidden,
                    // #591: a group's fill opacity fades its contents as
                    // its opacity does (a group has no styles to keep it).
                    opacity: (rec.opacity as f32 / 255.0
                        * rec.fill.map_or(1.0, |f| f as f32 / 255.0)
                        * 100.0)
                        .round() as u8,
                    blend: match rec.section_blend.as_deref().unwrap_or(&rec.blend) {
                        // With a fill opacity, Photoshop draws a Pass
                        // Through group on its own first, as Normal.
                        b"pass" if rec.fill.is_some_and(|f| f < 255) => BlendMode::Normal,
                        b"pass" => BlendMode::PassThrough,
                        b => blend_of(b).unwrap_or(BlendMode::PassThrough),
                    },
                    mask: own.clone(),
                    content: Content::Group,
                    text: None,
                    lock: Default::default(),
                    clipped: false,
                    depth,
                    expanded: rec.section == 1,
                    deep: None,
                    light: None,
                }));
                groups.push((!rec.hidden, rec.opacity, own, rec.artboard));
                continue;
            }
            3 => {
                // F-3: an artboard's background, under its contents.
                if let Some((_, _, _, Some(((x0, y0, x1, y1), Some(c))))) = groups.last() {
                    let (cx0, cy0) = (
                        (*x0).clamp(0, w as i32) as usize,
                        (*y0).clamp(0, h as i32) as usize,
                    );
                    let (cx1, cy1) = (
                        (*x1).clamp(0, w as i32) as usize,
                        (*y1).clamp(0, h as i32) as usize,
                    );
                    let mut alpha = Mask::empty(w, h);
                    for y in cy0..cy1 {
                        alpha.data[y * w + cx0..y * w + cx1].fill(255);
                    }
                    clip.push(None);
                    out.push(Layer::from(LayerData {
                        styles: Vec::new(),
                        id: 0,
                        name: "Artboard background".into(),
                        visible: true,
                        opacity: 100,
                        blend: BlendMode::Normal,
                        mask: None,
                        content: Content::Pixels {
                            img: Image::new(w, h, *c),
                            alpha,
                        },
                        text: None,
                        lock: Default::default(),
                        clipped: false,
                        depth: groups.len() as u8,
                        expanded: true,
                        deep: None,
                        light: None,
                    }));
                }
                groups.pop();
                continue;
            }
            _ => {}
        }
        // L-100: a group's mask, visibility and opacity stay the group's.
        let mask = own;
        let shown = !rec.hidden;
        let group_opacity = 1.0f32;
        let opacity =
            rec.opacity as f32 / 255.0 * rec.fill.map_or(1.0, |f| f as f32 / 255.0) * group_opacity;
        let blend = blend_of(&rec.blend).unwrap_or_else(|| {
            odd_blend.push(String::from_utf8_lossy(&rec.blend).trim().to_string());
            BlendMode::Normal
        });
        // Opacity without the fill opacity: layer styles keep it.
        let style_opacity = rec.opacity as f32 / 255.0 * group_opacity;
        // An adjustment may become several Pixtorium layers (bottom first),
        // with their own blend mode and opacity (P-1).
        let mut adjustments: Vec<(Content, Option<BlendMode>, f32)> = Vec::new();
        let mut top_extra: (Option<BlendMode>, f32) = (None, 1.0);
        let content = if let Some((name, data, key)) = &rec.adjustment {
            let inks = match hd.mode {
                Mode::Cmyk => super::psd_adjust::Inks::Cmyk,
                Mode::Rgb | Mode::Indexed => super::psd_adjust::Inks::Rgb,
                _ => super::psd_adjust::Inks::Gray,
            };
            match super::psd_adjust::convert_in(key, data, rec.cged.as_deref(), inks) {
                Some(c) if !c.layers.is_empty() => {
                    if c.approximated {
                        approximated.push(*name);
                    }
                    adjustments = c
                        .layers
                        .into_iter()
                        .map(|a| {
                            let content = Content::Adjustment {
                                op: a.op,
                                params: a.params,
                            };
                            (content, a.blend, a.opacity)
                        })
                        .collect();
                    let (content, b, o) = adjustments.remove(adjustments.len() - 1);
                    top_extra = (b, o);
                    content
                }
                _ => {
                    skipped.push(name);
                    continue;
                }
            }
        } else if let Some(drawn) = rec
            .fill_desc
            .as_ref()
            .filter(|_| !from_pixels)
            .and_then(|(k, d)| draw_fill(k, d, fill_box, w, h, ctx))
        {
            // F-1, F-2: a gradient or pattern fill, drawn.
            let (img, alpha) = drawn;
            Content::Pixels { img, alpha }
        } else if let Some(c) = rec.solid.filter(|_| !from_pixels) {
            // 32-bit documents keep colors in linear light.
            let c = if hd.depth == 32 {
                c.map(|v| (linear_to_srgb(v as f32 / 255.0) * 255.0).round() as u8)
            } else {
                c
            };
            // A solid color fill or shape: the color everywhere, shown
            // through its masks.
            Content::Pixels {
                img: Image::new(w, h, c),
                alpha: Mask::full(w, h),
            }
        } else {
            if let Some(kind) = rec
                .other_fill
                .filter(|_| !has_pixels && rec.fill_desc.is_some())
            {
                fills.push(kind);
            }
            let n = lw * lh;
            let get = |id: i16| plane(id, lw, lh);
            let px = color(hd.mode, &get, n)?;
            let a = get(-1).unwrap_or_else(|| vec![255; n]);
            let mut img = Image::new(w, h, [255, 255, 255]);
            let mut alpha = Mask::empty(w, h);
            let rgb: Vec<u8> = px.iter().flatten().copied().collect();
            for c in 0..3 {
                let comp: Vec<u8> = rgb.iter().skip(c).step_by(3).copied().collect();
                let mut full: Vec<u8> = img.px.iter().map(|p| p[c]).collect();
                place(&mut full, w, h, (t, l, b, rr), &comp);
                for (p, v) in img.px.iter_mut().zip(full) {
                    p[c] = v;
                }
            }
            place(&mut alpha.data, w, h, (t, l, b, rr), &a);
            Content::Pixels { img, alpha }
        };
        // S-1: the style's effects, as layers below and above this one;
        // S-5: or the layer's own editable styles, when every effect is one
        // of Pixtorium's and the layer has no fill opacity of its own (which
        // effects do not take).
        let (mut fx_above, mut fx_below) = (Vec::new(), Vec::new());
        let mut own_styles = Vec::new();
        if let (Some(fx), Content::Pixels { alpha, .. }) = (&rec.fx, &content) {
            let light = super::psd_style::Light {
                angle: ctx.angle,
                altitude: ctx.altitude,
            };
            let parsed = super::descriptor::read_versioned(fx);
            let editable = parsed
                .as_ref()
                .filter(|_| rec.fill.is_none_or(|f| f == 255) && !styles_as_layers())
                .and_then(|d| super::psd_style::editable(d, &light));
            match (parsed, editable) {
                (_, Some(styles)) => {
                    for s in &styles {
                        // Drawn as before, so as approximately.
                        if s.enabled
                            && matches!(
                                s.kind,
                                crate::engine::styles::StyleKind::Bevel
                                    | crate::engine::styles::StyleKind::Satin
                            )
                        {
                            styled_approx.push(
                                if s.kind == crate::engine::styles::StyleKind::Bevel {
                                    "Bevel"
                                } else {
                                    "Satin"
                                },
                            );
                        }
                    }
                    own_styles = styles;
                }
                (Some(d), None) => {
                    let cover: Vec<f32> = match &mask {
                        Some(m) => alpha
                            .data
                            .iter()
                            .zip(&m.data)
                            .map(|(a, m)| *a as f32 * *m as f32 / 65025.0)
                            .collect(),
                        None => alpha.data.iter().map(|a| *a as f32 / 255.0).collect(),
                    };
                    let solid: Vec<f32> = alpha.data.iter().map(|a| *a as f32 / 255.0).collect();
                    for e in super::psd_style::render(
                        &d,
                        &cover,
                        Some(&solid),
                        w,
                        h,
                        fill_box,
                        &light,
                        &ctx.patterns,
                    ) {
                        if e.approximated {
                            styled_approx.push(e.name);
                        }
                        // Interior effects take the fill opacity too when
                        // they blend with the layer as a group.
                        let interior = e.above && e.name != "Stroke";
                        let lifted = e.interior();
                        let fill = if interior && rec.interior_group {
                            rec.fill.map_or(1.0, |f| f as f32 / 255.0)
                        } else {
                            1.0
                        };
                        let layer = Layer::from(LayerData {
                            styles: Vec::new(),
                            id: 0,
                            name: format!("{} · {}", rec.name, e.name),
                            visible: shown,
                            opacity: (style_opacity * fill * e.opacity * 100.0).round() as u8,
                            blend: e.blend,
                            mask: None,
                            content: Content::Pixels {
                                img: e.img,
                                alpha: e.alpha,
                            },
                            text: None,
                            lock: Default::default(),
                            clipped: false,
                            depth: 0,
                            expanded: true,
                            deep: None,
                            light: None,
                        });
                        if e.above {
                            fx_above.push((layer, lifted))
                        } else {
                            fx_below.push(layer)
                        }
                    }
                }
                (None, None) => effects += 1,
            }
        } else if rec.effects {
            effects += 1;
        }
        // Effects take part in clipping as their layer does, but are never
        // a base themselves.
        let fx_clip = rec.clipped.then_some(true);
        let lifts = !(rec.clipped || rec.interior_group && rec.clip_separate);
        for (l, interior) in fx_above.into_iter().rev() {
            if lifts && interior {
                lift.push((out.len(), Lift::Effect));
            }
            clip.push(fx_clip);
            out.push(l);
        }
        if lifts
            && own_styles
                .iter()
                .any(|s| s.enabled && interior_kind(s.kind))
        {
            lift.push((out.len(), Lift::Styles));
        }
        // The top layer first (`out` runs top to bottom until reversed).
        let parts = adjustments.len() + 1;
        let top = (content, top_extra.0, top_extra.1);
        let all: Vec<(Content, Option<BlendMode>, f32)> = std::iter::once(top)
            .chain(adjustments.into_iter().rev())
            .collect();
        for (k, (content, own_blend, own_opacity)) in all.into_iter().enumerate() {
            clip.push(Some(rec.clipped));
            out.push(Layer::from(LayerData {
                styles: if k == 0 {
                    own_styles.clone()
                } else {
                    Vec::new()
                },
                id: 0,
                name: if parts > 1 {
                    format!("{} ({})", rec.name, parts - k)
                } else {
                    rec.name.clone()
                },
                visible: shown,
                opacity: (opacity * own_opacity * 100.0).round() as u8,
                blend: own_blend.unwrap_or(blend),
                mask: mask.clone(),
                content,
                text: None,
                lock: Default::default(),
                clipped: false,
                depth: 0,
                expanded: true,
                deep: None,
                light: None,
            }));
        }
        for l in fx_below.into_iter().rev() {
            clip.push(fx_clip);
            out.push(l);
        }
        for l in &mut out[first..] {
            l.depth = depth;
        }
    }
    out.reverse();
    clip.reverse();
    lift_interior(&mut out, &mut clip, lift, w, h);
    // A Pass Through group a layer is clipped to shows only where its own
    // layers have pixels (as Photoshop draws it): with adjustments and no
    // pixels it changes nothing, as a Normal group of them does.
    for i in 0..out.len().saturating_sub(1) {
        if out[i].is_group()
            && out[i].blend == BlendMode::PassThrough
            && out[i + 1].depth == out[i].depth
            && clip[i + 1] == Some(true)
        {
            let d = out[i].depth;
            let no_pixels = out[..i]
                .iter()
                .rev()
                .take_while(|l| l.depth > d)
                .all(|l| !matches!(l.content, Content::Pixels { .. }));
            if no_pixels {
                out[i].blend = BlendMode::Normal;
            }
        }
    }
    // Clipping masks: a clipped layer (or group) shows only where the layer
    // it is clipped to (the nearest unclipped one below it in its group)
    // does. Kept by folding that layer's coverage into the clipped one's
    // mask. A group's coverage is what its pixel layers cover, through its
    // own mask.
    let times = |a: &mut [u8], m: &[u8]| {
        for (v, m) in a.iter_mut().zip(m) {
            *v = ((*v as u32 * *m as u32 + 127) / 255) as u8;
        }
    };
    let cover = |l: &Layer| -> Option<Vec<u8>> {
        let Content::Pixels { alpha, .. } = &l.content else {
            return None;
        };
        let mut a = alpha.data.clone();
        if let Some(m) = &l.mask {
            times(&mut a, &m.data);
        }
        Some(a)
    };
    // The base at each depth, bottom first.
    let mut bases: Vec<Option<(Vec<u8>, bool)>> = vec![None; 257];
    for i in 0..out.len() {
        let Some(clipped) = clip[i] else {
            continue;
        };
        let d = out[i].depth as usize;
        if out[i].is_group() {
            // Its contents (just below it, deeper) are closed: their bases
            // go.
            for b in &mut bases[d + 1..] {
                *b = None;
            }
        }
        if !clipped {
            bases[d] = if out[i].is_group() {
                let mut a = vec![0u8; w * h];
                for l in out[..i].iter().rev().take_while(|l| l.depth as usize > d) {
                    if let (true, Some(c)) = (l.visible, cover(l)) {
                        for (v, c) in a.iter_mut().zip(c) {
                            *v = (*v).max(c);
                        }
                    }
                }
                if let Some(m) = &out[i].mask {
                    times(&mut a, &m.data);
                }
                Some((a, out[i].visible))
            } else {
                cover(&out[i]).map(|a| (a, out[i].visible))
            };
            continue;
        }
        match &bases[d] {
            Some((a, shown)) => {
                let l = &mut out[i];
                let m = l.mask.get_or_insert_with(|| Mask::full(w, h));
                times(&mut m.data, a);
                l.visible &= *shown;
            }
            None => clipped_loose += 1,
        }
    }
    if clipped_loose > 0 {
        notes.push(crate::i18n::en_n(
            "{n} clipped layer now shows over everything below.",
            "{n} clipped layers now show over everything below.",
            clipped_loose as u64,
            &[],
        ));
    }
    if effects > 0 {
        notes.push(crate::i18n::en_n(
            "Layer styles on {n} layer could not be read.",
            "Layer styles on {n} layers could not be read.",
            effects as u64,
            &[],
        ));
    }
    if !fills.is_empty() {
        fills.sort();
        fills.dedup();
        let what = fills.join(" and ");
        let what = format!("{}{}", what[..1].to_uppercase(), &what[1..]);
        notes.push(crate::i18n::en_args(
            "{what} fill layers aren't drawn.",
            &[("what", &what)],
        ));
    }
    if !styled_approx.is_empty() {
        styled_approx.sort();
        styled_approx.dedup();
        notes.push(crate::i18n::en_args(
            "Approximated layer style effects: {list}.",
            &[("list", &styled_approx.join(", "))],
        ));
    }
    if !approximated.is_empty() {
        approximated.sort();
        approximated.dedup();
        notes.push(crate::i18n::en_args(
            "Approximated adjustment layers: {list}.",
            &[("list", &approximated.join(", "))],
        ));
    }
    if !skipped.is_empty() {
        skipped.dedup();
        notes.push(crate::i18n::en_args(
            "Left out adjustment layers Pixtorium can't read yet: {list}.",
            &[("list", &skipped.join(", "))],
        ));
    }
    if !odd_blend.is_empty() {
        odd_blend.sort();
        odd_blend.dedup();
        notes.push(crate::i18n::en_args(
            "Blend modes shown as Normal: {list}.",
            &[("list", &odd_blend.join(", "))],
        ));
    }
    Ok(out)
}

/// The merged image (the last section), for files without layers.
fn merged(r: &mut Reader, hd: &Header) -> Result<Image> {
    let compression = r.u16()?;
    let rb = row_bytes(hd.w, hd.depth);
    let planes = hd.channels.max(1);
    let raw = decompress(r, compression, hd.w, hd.h, rb, hd.depth, planes)?;
    let n = hd.w * hd.h;
    let plane = |k: usize| -> Option<Plane> {
        if k >= planes {
            return None;
        }
        let src = &raw[k * rb * hd.h..(k + 1) * rb * hd.h];
        Some(if hd.depth == 1 {
            let mut out = Vec::with_capacity(n);
            for y in 0..hd.h {
                out.extend(to_8bit(&src[y * rb..], hd.w, 1));
            }
            out
        } else {
            to_8bit(src, n, hd.depth)
        })
    };
    let px = match hd.mode {
        Mode::Indexed => {
            let idx = plane(0).ok_or_else(|| corrupt("no image data"))?;
            if hd.palette.len() < 768 {
                return Err(corrupt("no color table"));
            }
            idx.iter()
                .map(|&i| {
                    let i = i as usize;
                    [hd.palette[i], hd.palette[256 + i], hd.palette[512 + i]]
                })
                .collect()
        }
        Mode::Bitmap | Mode::Gray | Mode::Duotone | Mode::Rgb | Mode::Cmyk => {
            let get = |id: i16| plane(id as usize);
            color(hd.mode, &get, n)?
        }
    };
    Ok(Image {
        w: hd.w,
        h: hd.h,
        px,
    })
}

/// Small Photoshop files built in code, for tests (here and end to end).
#[doc(hidden)]
pub mod fixture {
    /// PackBits, as Photoshop writes it (literal runs only: simple and
    /// valid).
    fn pack(row: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for chunk in row.chunks(128) {
            out.push((chunk.len() - 1) as u8);
            out.extend_from_slice(chunk);
        }
        out
    }

    pub type Bounds = (i32, i32, i32, i32);

    pub struct TestLayer {
        pub name: &'static str,
        pub rect: (i32, i32, i32, i32),
        pub rgba: [u8; 4],
        pub blend: &'static [u8; 4],
        pub opacity: u8,
        pub hidden: bool,
        pub section: Option<u32>,
        /// Rectangle (top, left, bottom, right), default, value inside.
        pub mask: Option<(Bounds, u8, u8)>,
        pub clipped: bool,
        /// A solid color shape: its color and rectangle path (fractions
        /// of the image: top, left, bottom, right); it stores no pixels.
        pub shape: Option<([u8; 3], [f64; 4])>,
        /// Other tagged blocks (key, contents), written as they are.
        pub blocks: Vec<([u8; 4], Vec<u8>)>,
    }

    impl Default for TestLayer {
        fn default() -> Self {
            TestLayer {
                name: "Layer",
                rect: (0, 0, 0, 0),
                rgba: [0, 0, 0, 255],
                blend: b"norm",
                opacity: 255,
                hidden: false,
                section: None,
                mask: None,
                clipped: false,
                shape: None,
                blocks: Vec::new(),
            }
        }
    }

    fn be16(v: &mut Vec<u8>, x: u16) {
        v.extend_from_slice(&x.to_be_bytes());
    }
    fn be32(v: &mut Vec<u8>, x: u32) {
        v.extend_from_slice(&x.to_be_bytes());
    }

    /// A small RGB PSD with the given layers (bottom first), RLE channels
    /// and a merged image of `merged`.
    pub fn psd(w: u32, h: u32, layers: &[TestLayer], merged: [u8; 3]) -> Vec<u8> {
        let mut f = b"8BPS".to_vec();
        be16(&mut f, 1);
        f.extend_from_slice(&[0; 6]);
        be16(&mut f, 3);
        be32(&mut f, h);
        be32(&mut f, w);
        be16(&mut f, 8);
        be16(&mut f, 3);
        be32(&mut f, 0);
        be32(&mut f, 0);
        // Layers.
        let mut info = Vec::new();
        be16(&mut info, layers.len() as u16);
        let mut data = Vec::new();
        let channel = |data: &mut Vec<u8>, cw: usize, ch: usize, v: u8| -> u32 {
            let start = data.len();
            if cw == 0 || ch == 0 {
                be16(data, 0);
                return 2;
            }
            be16(data, 1);
            let row = pack(&vec![v; cw]);
            for _ in 0..ch {
                be16(data, row.len() as u16);
            }
            for _ in 0..ch {
                data.extend_from_slice(&row);
            }
            (data.len() - start) as u32
        };
        for l in layers {
            let (t, le, b, r) = l.rect;
            for v in [t, le, b, r] {
                be32(&mut info, v as u32);
            }
            let (cw, ch) = if l.shape.is_some() {
                (0, 0)
            } else {
                ((r - le) as usize, (b - t) as usize)
            };
            let mut ids: Vec<(i16, u32)> = Vec::new();
            for (id, v) in [
                (-1i16, l.rgba[3]),
                (0, l.rgba[0]),
                (1, l.rgba[1]),
                (2, l.rgba[2]),
            ] {
                ids.push((id, channel(&mut data, cw, ch, v)));
            }
            if let Some(((mt, ml, mb, mr), _, v)) = l.mask {
                ids.push((
                    -2,
                    channel(&mut data, (mr - ml) as usize, (mb - mt) as usize, v),
                ));
            }
            be16(&mut info, ids.len() as u16);
            for (id, len) in &ids {
                be16(&mut info, *id as u16);
                be32(&mut info, *len);
            }
            info.extend_from_slice(b"8BIM");
            info.extend_from_slice(l.blend);
            info.push(l.opacity);
            info.push(l.clipped as u8);
            info.push(if l.hidden { 2 } else { 0 });
            info.push(0);
            let mut extra = Vec::new();
            match l.mask {
                Some(((mt, ml, mb, mr), default, _)) => {
                    be32(&mut extra, 20);
                    for v in [mt, ml, mb, mr] {
                        be32(&mut extra, v as u32);
                    }
                    extra.extend_from_slice(&[default, 0, 0, 0]);
                }
                None => be32(&mut extra, 0),
            }
            be32(&mut extra, 0);
            let name = b"x";
            extra.push(name.len() as u8);
            extra.extend_from_slice(name);
            extra.extend_from_slice(&[0, 0]);
            // The real name, in Unicode.
            extra.extend_from_slice(b"8BIMluni");
            let units: Vec<u16> = l.name.encode_utf16().collect();
            let mut body = Vec::new();
            be32(&mut body, units.len() as u32);
            for u in units {
                be16(&mut body, u);
            }
            if body.len() % 4 != 0 {
                body.resize(body.len() + 4 - body.len() % 4, 0);
            }
            be32(&mut extra, body.len() as u32);
            extra.extend_from_slice(&body);
            if let Some(s) = l.section {
                extra.extend_from_slice(b"8BIMlsct");
                be32(&mut extra, 4);
                be32(&mut extra, s);
            }
            for (key, body) in &l.blocks {
                extra.extend_from_slice(b"8BIM");
                extra.extend_from_slice(key);
                let mut body = body.clone();
                if body.len() % 2 == 1 {
                    body.push(0);
                }
                be32(&mut extra, body.len() as u32);
                extra.extend_from_slice(&body);
            }
            if let Some((c, [top, left, bottom, right])) = l.shape {
                let mut d = Vec::new();
                be32(&mut d, 16);
                for (key, v) in [(b"Rd  ", c[0]), (b"Grn ", c[1]), (b"Bl  ", c[2])] {
                    be32(&mut d, 0);
                    d.extend_from_slice(key);
                    d.extend_from_slice(b"doub");
                    d.extend_from_slice(&(v as f64).to_be_bytes());
                }
                extra.extend_from_slice(b"8BIMSoCo");
                be32(&mut extra, d.len() as u32);
                extra.extend_from_slice(&d);
                // The path: one closed subpath, four corner knots.
                let mut v = Vec::new();
                be32(&mut v, 3);
                be32(&mut v, 0);
                let rec = |v: &mut Vec<u8>, body: &[u8]| {
                    let mut r = body.to_vec();
                    r.resize(26, 0);
                    v.extend_from_slice(&r);
                };
                rec(&mut v, &[0, 6, 0, 0]);
                rec(&mut v, &[0, 0, 0, 4, 0, 1]);
                let fx = |f: f64| ((f * 16_777_216.0) as i32).to_be_bytes();
                for (y, x) in [(top, left), (top, right), (bottom, right), (bottom, left)] {
                    let mut k = vec![0, 1];
                    for _ in 0..3 {
                        k.extend_from_slice(&fx(y));
                        k.extend_from_slice(&fx(x));
                    }
                    rec(&mut v, &k);
                }
                extra.extend_from_slice(b"8BIMvmsk");
                be32(&mut extra, v.len() as u32);
                extra.extend_from_slice(&v);
            }
            be32(&mut info, extra.len() as u32);
            info.extend_from_slice(&extra);
        }
        info.extend_from_slice(&data);
        if info.len() % 2 == 1 {
            info.push(0);
        }
        let mut lm = Vec::new();
        be32(&mut lm, info.len() as u32);
        lm.extend_from_slice(&info);
        be32(&mut lm, 0);
        be32(&mut f, lm.len() as u32);
        f.extend_from_slice(&lm);
        // Merged image, raw.
        be16(&mut f, 0);
        for c in merged {
            f.extend(std::iter::repeat_n(c, (w * h) as usize));
        }
        f
    }
}

// S-5: tests draw a style as layers too, to compare the two.
#[cfg(test)]
thread_local! {
    static AS_LAYERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn styles_as_layers() -> bool {
    #[cfg(test)]
    return AS_LAYERS.with(|f| f.get());
    #[cfg(not(test))]
    false
}

#[cfg(test)]
mod tests {
    /// N-7: a pentagram drawn in one stroke is hollow at the center under
    /// the even-odd rule (1) and solid under non-zero (2).
    #[test]
    fn a_path_that_crosses_itself_is_filled_by_the_rule_the_file_names() {
        let rec = |sel: u16, body: &[u8]| {
            let mut r = sel.to_be_bytes().to_vec();
            r.extend_from_slice(body);
            r.resize(26, 0);
            r
        };
        let fixed = |v: f32| ((v * 16_777_216.0) as i32).to_be_bytes();
        let star = |rule: u16| {
            let mut d = vec![0, 0, 0, 3, 0, 0, 0, 0];
            d.extend(rec(6, &[]));
            d.extend(rec(8, &[]));
            let mut head = 5u16.to_be_bytes().to_vec();
            head.extend(1i16.to_be_bytes());
            head.extend(rule.to_be_bytes());
            d.extend(rec(0, &head));
            // The points of a pentagram, visiting every second vertex.
            for k in 0..5 {
                let a = std::f32::consts::TAU * (k * 2) as f32 / 5.0 - std::f32::consts::FRAC_PI_2;
                let (x, y) = (0.5 + 0.45 * a.cos(), 0.5 + 0.45 * a.sin());
                let mut body = Vec::new();
                for _ in 0..3 {
                    body.extend(fixed(y));
                    body.extend(fixed(x));
                }
                d.extend(rec(2, &body));
            }
            d
        };
        let at = |m: &[u8]| (m[50 * 100 + 50], m[10 * 100 + 50]);
        let even = vector_mask(&star(1), 100, 100).unwrap();
        let non_zero = vector_mask(&star(2), 100, 100).unwrap();
        // The middle: hollow, then solid. A point of the star: filled by both.
        assert_eq!(at(&even).0, 0, "hollow at the center");
        assert_eq!(at(&non_zero).0, 255, "solid at the center");
        assert!(
            at(&even).1 > 200 && at(&non_zero).1 > 200,
            "the points are filled"
        );
    }

    use super::fixture::{TestLayer, psd};
    use super::*;

    #[test]
    fn reads_layers_with_names_blend_opacity_and_masks() {
        let bytes = psd(
            8,
            6,
            &[
                TestLayer {
                    name: "Background",
                    rect: (0, 0, 6, 8),
                    rgba: [200, 100, 50, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Ünïcode spot",
                    rect: (1, 2, 3, 5),
                    rgba: [10, 20, 30, 255],
                    blend: b"over",
                    opacity: 128,
                    mask: Some(((0, 0, 6, 4), 0, 255)),
                    ..Default::default()
                },
                TestLayer {
                    name: "Hidden",
                    rect: (0, 0, 6, 8),
                    rgba: [0, 0, 255, 255],
                    hidden: true,
                    ..Default::default()
                },
            ],
            [9, 9, 9],
        );
        assert!(is_psd(&bytes));
        let (s, notes) = decode(&bytes).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!((s.w, s.h, s.layers.len()), (8, 6, 3));
        let names: Vec<_> = s.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Background", "Ünïcode spot", "Hidden"]);
        let spot = &s.layers[1];
        assert_eq!((spot.blend, spot.opacity), (BlendMode::Overlay, 50));
        let Content::Pixels { img, alpha } = &spot.content else {
            panic!()
        };
        assert_eq!((img.get(2, 1), alpha.get(2, 1)), ([10, 20, 30], 255));
        assert_eq!(alpha.get(0, 0), 0, "outside the layer's rectangle");
        let m = spot.mask.as_ref().unwrap();
        assert_eq!(
            (m.get(3, 1), m.get(4, 1)),
            (255, 0),
            "mask rectangle, default 0"
        );
        assert!(!s.layers[2].visible);
        assert_eq!(s.active, 2, "no target layer: the top one");
    }

    #[test]
    fn every_blend_key_and_adjustment_key_is_known() {
        for (key, mode) in [
            (b"norm", BlendMode::Normal),
            (b"pass", BlendMode::Normal),
            (b"dark", BlendMode::Darken),
            (b"mul ", BlendMode::Multiply),
            (b"idiv", BlendMode::ColorBurn),
            (b"lite", BlendMode::Lighten),
            (b"scrn", BlendMode::Screen),
            (b"div ", BlendMode::ColorDodge),
            (b"lddg", BlendMode::Add),
            (b"over", BlendMode::Overlay),
            (b"sLit", BlendMode::SoftLight),
            (b"hLit", BlendMode::HardLight),
            (b"lLit", BlendMode::LinearLight),
            (b"diff", BlendMode::Difference),
            (b"smud", BlendMode::Exclusion),
            (b"fsub", BlendMode::Subtract),
            (b"hue ", BlendMode::Hue),
            (b"sat ", BlendMode::Saturation),
            (b"colr", BlendMode::Color),
            (b"lum ", BlendMode::Luminosity),
            (b"lbrn", BlendMode::LinearBurn),
            (b"dkCl", BlendMode::DarkerColor),
            (b"lgCl", BlendMode::LighterColor),
            (b"vLit", BlendMode::VividLight),
            (b"pLit", BlendMode::PinLight),
            (b"hMix", BlendMode::HardMix),
            (b"fdiv", BlendMode::Divide),
        ] {
            assert_eq!(blend_of(key), Some(mode), "{key:?}");
        }
        assert_eq!(blend_of(b"zzzz"), None);
        assert_eq!(
            blend_of(b"diss"),
            None,
            "Dissolve is noted, shown as Normal"
        );
        for key in [
            b"levl", b"curv", b"brit", b"expA", b"vibA", b"hue2", b"hue ", b"blnc", b"blwh",
            b"phfl", b"mixr", b"clrL", b"nvrt", b"post", b"thrs", b"grdm", b"selc",
        ] {
            assert!(adjustment_name(key).is_some(), "{key:?}");
        }
        assert_eq!(adjustment_name(b"zzzz"), None);
    }

    #[test]
    fn zip_data_inflates_and_row_prediction_is_undone() {
        use std::io::Write;
        let zip = |data: &[u8]| {
            let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        };
        let raw: Vec<u8> = (0..60u8).collect();
        assert_eq!(inflate(&zip(&raw), 60).unwrap(), raw);
        assert!(inflate(&zip(&raw), 100).is_err(), "short data");
        assert!(inflate(b"not zlib", 4).is_err(), "garbage");

        // 8-bit: deltas along each row.
        let mut d = vec![10, 1, 1, 1, 20, 2, 2, 2];
        unpredict(&mut d, 4, 2, 1);
        assert_eq!(d, [10, 11, 12, 13, 20, 22, 24, 26]);
        // 16-bit: big-endian samples.
        let mut d = vec![0, 250, 0, 10, 1, 0, 0, 5];
        unpredict(&mut d, 2, 2, 2);
        assert_eq!(d, [0, 250, 1, 4, 1, 0, 1, 5]);
        // 32-bit: deltas, then the four byte planes interleaved.
        let mut d = vec![0x3f, 0, 0, 0, 0x80, 0, 0, 0];
        unpredict(&mut d, 2, 1, 4);
        assert_eq!(d.len(), 8);
    }

    #[test]
    fn samples_of_every_depth_become_eight_bit() {
        // 1-bit: set bits are black, rows are bytes.
        assert_eq!(to_8bit(&[0b1010_0000], 4, 1), [0, 255, 0, 255]);
        assert_eq!(to_8bit(&[7, 8], 2, 8), [7, 8]);
        assert_eq!(to_8bit(&[200, 1, 100, 2], 2, 16), [200, 100]);
        let one = 1.0f32.to_be_bytes();
        let zero = 0.0f32.to_be_bytes();
        let mut raw = Vec::new();
        raw.extend_from_slice(&zero);
        raw.extend_from_slice(&one);
        assert_eq!(to_8bit(&raw, 2, 32), [0, 255]);
    }

    /// A file with only the merged image: `planes` channels of `w` x `h`
    /// samples of `depth` bits, stored as `compression`.
    fn flat_psd(
        mode: u16,
        depth: u16,
        (w, h): (u32, u32),
        palette: &[u8],
        compression: u16,
        planes: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut f = b"8BPS".to_vec();
        f.extend(1u16.to_be_bytes());
        f.extend([0; 6]);
        f.extend((planes.len() as u16).to_be_bytes());
        f.extend(h.to_be_bytes());
        f.extend(w.to_be_bytes());
        f.extend(depth.to_be_bytes());
        f.extend(mode.to_be_bytes());
        f.extend((palette.len() as u32).to_be_bytes());
        f.extend(palette);
        f.extend(0u32.to_be_bytes()); // image resources
        f.extend(0u32.to_be_bytes()); // layers and masks
        f.extend(compression.to_be_bytes());
        f.extend(planes.concat());
        f
    }

    #[test]
    fn flat_files_of_every_color_mode_read() {
        let one = |v: u8| vec![v; 4];
        // Gray, 8 bits; and 16 bits (the high byte counts).
        let g = flat_psd(1, 8, (2, 2), &[], 0, &[vec![10, 20, 30, 40]]);
        let (s, _) = decode(&g).unwrap();
        assert_eq!((s.w, s.h), (2, 2));
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(img.get(1, 1), [40; 3]);
        let g16 = flat_psd(1, 16, (2, 2), &[], 0, &[vec![10, 0, 20, 0, 30, 0, 40, 0]]);
        let (s, _) = decode(&g16).unwrap();
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(img.get(0, 1), [30; 3]);
        // RGB with 32-bit float samples (linear light: 1.0 is white).
        let float = |v: f32| v.to_be_bytes().repeat(4);
        let f32img = flat_psd(3, 32, (2, 2), &[], 0, &[float(1.0), float(0.0), float(0.0)]);
        let (s, _) = decode(&f32img).unwrap();
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(img.get(0, 0), [255, 0, 0]);
        // CMYK, stored inverted: no ink is 255.
        let cmyk = flat_psd(
            4,
            8,
            (2, 2),
            &[],
            0,
            &[one(255), one(255), one(255), one(255)],
        );
        let (s, _) = decode(&cmyk).unwrap();
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(img.get(0, 0), [255, 255, 255], "paper");
        let ink = flat_psd(
            4,
            8,
            (2, 2),
            &[],
            0,
            &[one(0), one(255), one(255), one(255)],
        );
        let (s, _) = decode(&ink).unwrap();
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(img.get(0, 0), [0, 255, 255], "full cyan");
        // Indexed, with its color table.
        let mut table = vec![0u8; 768];
        table[1] = 200; // index 1: red
        table[256 + 1] = 100; // green
        table[512 + 1] = 50; // blue
        let ix = flat_psd(2, 8, (2, 2), &table, 0, &[vec![0, 1, 1, 0]]);
        let (s, _) = decode(&ix).unwrap();
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(img.get(1, 0), [200, 100, 50]);
        let no_table = flat_psd(2, 8, (2, 2), &[], 0, &[vec![0, 1, 1, 0]]);
        assert!(
            decode(&no_table).is_err(),
            "an indexed file without its table"
        );
        // Bitmap: one bit a pixel, rows padded to bytes; a set bit is black.
        let bm = flat_psd(0, 1, (4, 2), &[], 0, &[vec![0b1010_0000, 0b0101_0000]]);
        let (s, _) = decode(&bm).unwrap();
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(
            (img.get(0, 0), img.get(1, 0), img.get(1, 1)),
            ([0; 3], [255; 3], [0; 3])
        );
        // Modes and depths nobody can read are named, not mangled.
        let lab = flat_psd(9, 8, (2, 2), &[], 0, &[one(1), one(1), one(1)]);
        assert!(decode(&lab).unwrap_err().to_string().contains("Lab color"));
        let odd = flat_psd(3, 12, (2, 2), &[], 0, &[one(1), one(1), one(1)]);
        assert!(decode(&odd).unwrap_err().to_string().contains("12-bit"));
        let zero = flat_psd(3, 8, (0, 2), &[], 0, &[]);
        assert!(decode(&zero).is_err());
    }

    #[test]
    fn zip_compressed_merged_data_reads_with_and_without_prediction() {
        use std::io::Write;
        let zip = |data: &[u8]| {
            let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        };
        // Three 4 x 2 planes: red, green, blue (one compressed stream holds
        // all three; the empty planes only make the header say three channels).
        let (r, g, b) = (
            vec![10u8, 20, 30, 40, 50, 60, 70, 80],
            vec![1u8, 2, 3, 4, 5, 6, 7, 8],
            vec![200u8, 190, 180, 170, 160, 150, 140, 130],
        );
        let raw = zip(&[r.clone(), g.clone(), b.clone()].concat());
        let f = flat_psd(3, 8, (4, 2), &[], 2, &[raw, vec![], vec![]]);
        let (s, _) = decode(&f).unwrap();
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(img.get(3, 1), [80, 8, 130]);
        // With prediction: each row stored as differences from the pixel before.
        let delta = |p: &[u8]| -> Vec<u8> {
            p.chunks(4)
                .flat_map(|row| {
                    (0..row.len()).map(move |x| {
                        if x == 0 {
                            row[0]
                        } else {
                            row[x].wrapping_sub(row[x - 1])
                        }
                    })
                })
                .collect()
        };
        let predicted = zip(&[delta(&r), delta(&g), delta(&b)].concat());
        let f = flat_psd(3, 8, (4, 2), &[], 3, &[predicted, vec![], vec![]]);
        let (s, _) = decode(&f).unwrap();
        let Content::Pixels { img, .. } = &s.layers[0].content else {
            panic!()
        };
        assert_eq!(
            img.get(3, 1),
            [80, 8, 130],
            "every channel, not only the first"
        );
        assert_eq!(img.get(0, 1), [50, 5, 160]);
        // Compression nobody defined.
        let f = flat_psd(3, 8, (4, 2), &[], 9, &[vec![0; 24]]);
        assert!(
            decode(&f)
                .unwrap_err()
                .to_string()
                .contains("compression 9")
        );
    }

    /// S-6: a base's color overlay opens over the layer clipped to it,
    /// unless the file blends interior effects with the base and the
    /// clipped layers on their own.
    #[test]
    fn a_bases_overlay_opens_over_its_clipped_layers() {
        use super::super::descriptor::tests::*;
        let mut fx = 0u32.to_be_bytes().to_vec();
        fx.extend(16u32.to_be_bytes());
        let overlay = obj(desc(
            "SoFi",
            &[
                ("enab", boolean(true)),
                ("Md  ", enumerated("BlnM", "Nrml")),
                ("Clr ", rgb(192.0, 48.0, 48.0)),
                ("Opct", unit("#Prc", 100.0)),
            ],
        ));
        fx.extend(desc(
            "null",
            &[("masterFXSwitch", boolean(true)), ("SoFi", overlay)],
        ));
        let file = |flags: Vec<([u8; 4], Vec<u8>)>| {
            let mut blocks = vec![(*b"lfx2", fx.clone())];
            blocks.extend(flags);
            psd(
                16,
                16,
                &[
                    TestLayer {
                        name: "Shape",
                        rect: (4, 4, 12, 12),
                        rgba: [255, 255, 255, 255],
                        blocks,
                        ..Default::default()
                    },
                    TestLayer {
                        name: "Paint",
                        rect: (0, 0, 16, 16),
                        rgba: [240, 208, 96, 255],
                        clipped: true,
                        ..Default::default()
                    },
                ],
                [255, 255, 255],
            )
        };
        let (s, notes) = decode(&file(Vec::new())).unwrap();
        let names: Vec<_> = s.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            ["Shape", "Paint", "Shape · Color overlay"],
            "{notes:?}"
        );
        assert!(s.layers[0].styles.is_empty(), "the overlay left the base");
        let out = s.flattened();
        assert_eq!(out.get(8, 8), [192, 48, 48], "the overlay over the paint");
        assert_eq!(out.get(1, 1), [255, 255, 255], "off the shape");
        // Blend interior effects as group on, clipped layers on their own:
        // the overlay stays with the base, under the paint.
        let flag = |on: bool| vec![on as u8, 0, 0, 0];
        let (s, _) = decode(&file(vec![(*b"infx", flag(true)), (*b"clbl", flag(false))])).unwrap();
        let names: Vec<_> = s.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Shape", "Paint"]);
        assert_eq!(s.layers[0].styles.len(), 1);
        assert_eq!(s.flattened().get(8, 8), [240, 208, 96]);
        // Either one alone: over (Photoshop's pictures of these files).
        for flags in [vec![(*b"infx", flag(true))], vec![(*b"clbl", flag(false))]] {
            let (s, _) = decode(&file(flags)).unwrap();
            assert_eq!(s.flattened().get(8, 8), [192, 48, 48]);
        }
    }

    #[test]
    fn layer_styles_become_layers_around_their_layer() {
        use super::super::descriptor::tests::*;
        // A style block: version, then the descriptor of its effects.
        let style = |items: &[(&str, Vec<u8>)]| {
            let mut v = 0u32.to_be_bytes().to_vec();
            v.extend(16u32.to_be_bytes());
            v.extend(desc("null", items));
            v
        };
        let drop_shadow = obj(desc(
            "DrSh",
            &[
                ("enab", boolean(true)),
                ("Md  ", enumerated("BlnM", "Mltp")),
                ("Clr ", rgb(0.0, 0.0, 0.0)),
                ("Opct", unit("#Prc", 75.0)),
                ("uglg", boolean(true)),
                ("Dstn", unit("#Pxl", 4.0)),
                ("blur", unit("#Pxl", 0.0)),
            ],
        ));
        let stroke = obj(desc(
            "FrFX",
            &[
                ("enab", boolean(true)),
                ("Styl", enumerated("FStl", "OutF")),
                ("PntT", enumerated("FrFl", "SClr")),
                ("Sz  ", unit("#Pxl", 2.0)),
                ("Clr ", rgb(255.0, 0.0, 0.0)),
            ],
        ));
        let fx = style(&[
            ("masterFXSwitch", boolean(true)),
            ("DrSh", drop_shadow),
            ("FrFX", stroke),
        ]);
        let bytes = psd(
            24,
            24,
            &[
                TestLayer {
                    name: "Background",
                    rect: (0, 0, 24, 24),
                    rgba: [255, 255, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Badge",
                    rect: (6, 6, 16, 16),
                    rgba: [30, 90, 200, 255],
                    blocks: vec![(*b"lfx2", fx)],
                    ..Default::default()
                },
            ],
            [255, 255, 255],
        );
        // S-5: the badge keeps its effects as its own editable styles...
        let (s, notes) = decode(&bytes).unwrap();
        let names: Vec<_> = s.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Background", "Badge"], "{notes:?}");
        let kinds: Vec<_> = s.layers[1].styles.iter().map(|st| st.kind).collect();
        use crate::engine::styles::StyleKind;
        assert_eq!(kinds, [StyleKind::DropShadow, StyleKind::Stroke]);
        assert_eq!(s.layers[1].styles[1].params["color"], "#ff0000");
        // ...and looks as the effects drawn as layers do (S-1).
        AS_LAYERS.with(|f| f.set(true));
        let (layered, _) = decode(&bytes).unwrap();
        AS_LAYERS.with(|f| f.set(false));
        let names: Vec<_> = layered.layers.iter().map(|l| l.name.as_str()).collect();
        assert!(
            names.contains(&"Badge · Drop shadow") && names.contains(&"Badge · Stroke"),
            "{names:?}"
        );
        let at = |n: &str| names.iter().position(|x| *x == n).unwrap();
        assert!(at("Badge · Drop shadow") < at("Badge"));
        assert!(
            at("Badge · Drop shadow") < at("Badge · Stroke") && at("Badge · Stroke") < at("Badge"),
            "an outside stroke under its layer"
        );
        let (a, b) = (s.flattened(), layered.flattened());
        let worst =
            a.px.iter()
                .zip(&b.px)
                .flat_map(|(p, q)| (0..3).map(move |c| (p[c] as i32 - q[c] as i32).abs()))
                .max()
                .unwrap();
        assert!(
            worst <= 2,
            "the styles look as the layers did: off by {worst}"
        );
        // A style block nobody can read is counted, not fatal.
        let broken = psd(
            8,
            8,
            &[TestLayer {
                name: "Odd",
                rect: (0, 0, 8, 8),
                rgba: [1, 2, 3, 255],
                blocks: vec![(*b"lfx2", vec![0, 0, 0, 0, 1, 2, 3])],
                ..Default::default()
            }],
            [0, 0, 0],
        );
        let (s, notes) = decode(&broken).unwrap();
        assert_eq!(s.layers.len(), 1);
        assert!(!notes.is_empty(), "the style is mentioned: {notes:?}");
    }

    #[test]
    fn adjustment_layers_are_converted_or_named_when_they_cannot_be() {
        let bytes = psd(
            8,
            8,
            &[
                TestLayer {
                    name: "Background",
                    rect: (0, 0, 8, 8),
                    rgba: [200, 100, 50, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Flip tones",
                    blocks: vec![(*b"nvrt", Vec::new())],
                    ..Default::default()
                },
                TestLayer {
                    name: "Mixer",
                    blocks: vec![(*b"mixr", vec![1, 2, 3])],
                    ..Default::default()
                },
            ],
            [0, 0, 0],
        );
        let (s, notes) = decode(&bytes).unwrap();
        let names: Vec<_> = s.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Background", "Flip tones"], "the mixer is left out");
        assert!(
            matches!(s.layers[1].content, Content::Adjustment { .. }),
            "an invert layer is an adjustment"
        );
        assert!(
            notes.iter().any(|n| n.contains("Channel Mixer")),
            "the one that cannot be converted is named: {notes:?}"
        );
    }

    /// #595: Photoshop keeps a group's Pass Through in its divider block
    /// (lsct), the record saying Normal; an adjustment inside such a group
    /// changes everything below it, not just the group's own layers.
    #[test]
    fn pass_through_is_read_from_the_group_s_divider() {
        let full = (0, 0, 4, 4);
        let mut lsct = vec![0, 0, 0, 1];
        lsct.extend_from_slice(b"8BIMpass");
        let bytes = psd(
            4,
            4,
            &[
                TestLayer {
                    name: "Base",
                    rect: full,
                    rgba: [255, 255, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "</Layer group>",
                    section: Some(3),
                    ..Default::default()
                },
                TestLayer {
                    name: "Invert",
                    blocks: vec![(*b"nvrt", Vec::new())],
                    ..Default::default()
                },
                TestLayer {
                    name: "Group",
                    blend: b"norm",
                    blocks: vec![(*b"lsct", lsct)],
                    ..Default::default()
                },
            ],
            [0, 0, 0],
        );
        let (s, _) = decode(&bytes).unwrap();
        let g = s.layers.iter().find(|l| l.name == "Group").unwrap();
        assert!(g.is_group());
        assert_eq!(g.blend, BlendMode::PassThrough);
        assert_eq!(
            s.flattened().get(1, 1),
            [0, 0, 0],
            "the white below is inverted"
        );
    }

    /// S-5: a group's own style (a drop shadow of the group as a whole),
    /// kept under the newer lfxs block key, is the group's editable style
    /// and is drawn around everything in it.
    #[test]
    fn a_group_keeps_its_own_drop_shadow() {
        use super::super::descriptor::tests::*;
        let mut fx = 0u32.to_be_bytes().to_vec();
        fx.extend(16u32.to_be_bytes());
        fx.extend(desc(
            "null",
            &[
                ("masterFXSwitch", boolean(true)),
                (
                    "DrSh",
                    obj(desc(
                        "DrSh",
                        &[
                            ("enab", boolean(true)),
                            ("Md  ", enumerated("BlnM", "Nrml")),
                            ("Clr ", rgb(255.0, 0.0, 0.0)),
                            ("Opct", unit("#Prc", 100.0)),
                            ("uglg", boolean(false)),
                            ("lagl", unit("#Ang", 0.0)),
                            ("Dstn", unit("#Pxl", 6.0)),
                            ("blur", unit("#Pxl", 0.0)),
                        ],
                    )),
                ),
            ],
        ));
        let mut lsct = vec![0, 0, 0, 1];
        lsct.extend_from_slice(b"8BIMpass");
        let bytes = psd(
            24,
            24,
            &[
                TestLayer {
                    name: "Base",
                    rect: (0, 0, 24, 24),
                    rgba: [255, 255, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "</Layer group>",
                    section: Some(3),
                    ..Default::default()
                },
                TestLayer {
                    name: "Badge",
                    rect: (6, 6, 12, 12),
                    rgba: [0, 0, 0, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Group",
                    blend: b"norm",
                    blocks: vec![(*b"lsct", lsct), (*b"lfxs", fx)],
                    ..Default::default()
                },
            ],
            [255, 255, 255],
        );
        let (s, notes) = decode(&bytes).unwrap();
        let g = s.layers.iter().find(|l| l.name == "Group").unwrap();
        assert!(g.is_group(), "{notes:?}");
        assert_eq!(g.styles.len(), 1, "the group's own style");
        assert_eq!(
            g.styles[0].kind,
            crate::engine::styles::StyleKind::DropShadow
        );
        // The shadow shows beside the badge (the light is at 0 degrees, so
        // the shadow falls to the left): red where the picture was white.
        let flat = s.flattened();
        let shadowed = (0..24)
            .flat_map(|y| (0..24).map(move |x| (x, y)))
            .filter(|&(x, y)| !(6..12).contains(&x) || !(6..12).contains(&y))
            .filter(|&(x, y)| flat.get(x, y) != [255, 255, 255])
            .count();
        assert!(shadowed > 10, "{shadowed} pixels of shadow");
    }

    /// A Pass Through group a layer is clipped to shows only where its
    /// layers have pixels: an adjustment alone in it changes nothing, as
    /// in Photoshop; without the clipped layer it changes what is below.
    #[test]
    fn a_clipping_base_group_of_adjustments_changes_nothing() {
        let full = (0, 0, 4, 4);
        let file = |clipped: bool| {
            let mut layers = vec![
                TestLayer {
                    name: "Base",
                    rect: full,
                    rgba: [255, 255, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "</Layer group>",
                    section: Some(3),
                    ..Default::default()
                },
                TestLayer {
                    name: "Invert",
                    blocks: vec![(*b"nvrt", Vec::new())],
                    ..Default::default()
                },
                TestLayer {
                    name: "Group",
                    section: Some(1),
                    blend: b"pass",
                    ..Default::default()
                },
            ];
            if clipped {
                layers.push(TestLayer {
                    name: "Clipped",
                    rect: (1, 1, 2, 2),
                    rgba: [0, 0, 255, 255],
                    clipped: true,
                    ..Default::default()
                });
            }
            psd(4, 4, &layers, [0, 0, 0])
        };
        let (s, _) = decode(&file(false)).unwrap();
        assert_eq!(
            s.flattened().get(3, 3),
            [0, 0, 0],
            "Pass Through: inverts below"
        );
        let (s, _) = decode(&file(true)).unwrap();
        assert_eq!(
            s.flattened().get(3, 3),
            [255, 255, 255],
            "a clipping base: no pixels, no change"
        );
    }

    /// A clipped group shows only over the layer below it; a layer clipped
    /// to a group shows only where the group's pixel layers are.
    #[test]
    fn groups_clip_and_are_clipped_to() {
        let row = |y: i32| (y, 0, y + 1, 6);
        let bytes = psd(
            6,
            6,
            &[
                // The base: rows 1 to 3.
                TestLayer {
                    name: "Base",
                    rect: (1, 0, 4, 6),
                    rgba: [0, 0, 0, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "</Layer group>",
                    section: Some(3),
                    ..Default::default()
                },
                // In the clipped group: red over all rows.
                TestLayer {
                    name: "Red",
                    rect: (0, 0, 6, 6),
                    rgba: [255, 0, 0, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Clipped group",
                    section: Some(1),
                    clipped: true,
                    ..Default::default()
                },
                // Clipped too: to the same base, so not in row 5.
                TestLayer {
                    name: "Blue",
                    rect: row(5),
                    rgba: [0, 0, 255, 255],
                    clipped: true,
                    ..Default::default()
                },
            ],
            [0, 0, 0],
        );
        let (s, notes) = decode(&bytes).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let out = s.flattened();
        assert_eq!(out.get(2, 2), [255, 0, 0], "red over the base");
        assert_eq!(out.get(2, 0), [255, 255, 255], "not past it");
        assert_eq!(
            out.get(2, 5),
            [255, 255, 255],
            "blue clipped to the same base"
        );
        // An unclipped group as the base: its red is in rows 0 to 2 only.
        let bytes = psd(
            6,
            6,
            &[
                TestLayer {
                    name: "</Layer group>",
                    section: Some(3),
                    ..Default::default()
                },
                TestLayer {
                    name: "Red",
                    rect: (0, 0, 3, 6),
                    rgba: [255, 0, 0, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Group",
                    section: Some(1),
                    ..Default::default()
                },
                TestLayer {
                    name: "Blue",
                    rect: (0, 0, 6, 6),
                    rgba: [0, 0, 255, 255],
                    clipped: true,
                    ..Default::default()
                },
            ],
            [0, 0, 0],
        );
        let (s, notes) = decode(&bytes).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let out = s.flattened();
        assert_eq!(out.get(2, 1), [0, 0, 255], "blue over the group's pixels");
        assert_eq!(out.get(2, 4), [255, 255, 255], "not where it has none");
    }

    /// #591: a group's fill opacity fades it as its opacity does: a blue
    /// layer in a group of fill 50% over red shows purple.
    #[test]
    fn a_group_s_fill_opacity_fades_it() {
        let full = (0, 0, 4, 4);
        let bytes = psd(
            4,
            4,
            &[
                TestLayer {
                    name: "Red",
                    rect: full,
                    rgba: [255, 0, 0, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "</Layer group>",
                    section: Some(3),
                    ..Default::default()
                },
                TestLayer {
                    name: "Blue",
                    rect: full,
                    rgba: [0, 0, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Group",
                    section: Some(1),
                    blocks: vec![(*b"iOpa", vec![128, 0, 0, 0])],
                    ..Default::default()
                },
            ],
            [0, 0, 0],
        );
        let (s, _) = decode(&bytes).unwrap();
        let p = s.flattened().get(1, 1);
        assert!(
            (125..=130).contains(&p[0]) && (125..=130).contains(&p[2]),
            "{p:?}"
        );
    }

    /// Puts `profile` into a PSD made by the fixture as its ICC image
    /// resource (the file has none: the section's length is at byte 30).
    fn with_profile(mut f: Vec<u8>, profile: &[u8]) -> Vec<u8> {
        assert_eq!(&f[26..34], &[0u8; 8], "no color mode data, no resources");
        let mut res = b"8BIM".to_vec();
        res.extend(0x040Fu16.to_be_bytes());
        res.extend([0, 0]);
        res.extend((profile.len() as u32).to_be_bytes());
        res.extend_from_slice(profile);
        if profile.len() % 2 == 1 {
            res.push(0);
        }
        let mut out = f[..30].to_vec();
        out.extend((res.len() as u32).to_be_bytes());
        out.extend(res);
        out.extend_from_slice(&f.split_off(34));
        out
    }

    /// F-34: the profile saved in the file says what the numbers mean: a
    /// wide-gamut green becomes the sRGB that looks the same, in the
    /// layers and in a file with no layers; sRGB's own profile changes
    /// nothing.
    #[test]
    fn the_profile_in_the_file_is_applied() {
        use crate::formats::icc::tests::{ADOBE_RGB, SRGB, profile};
        let layer = || fixture::TestLayer {
            rect: (0, 0, 2, 2),
            rgba: [0, 200, 0, 255],
            ..Default::default()
        };
        let plain = fixture::psd(2, 2, &[layer()], [0, 200, 0]);
        let px = |f: &[u8]| decode(f).unwrap().0.flattened().px[0];
        assert_eq!(px(&plain), [0, 200, 0]);
        let adobe = with_profile(plain.clone(), &profile(ADOBE_RGB, 2.2));
        let g = px(&adobe);
        assert!(
            g[1] > 200 && g[0] <= 2,
            "Adobe RGB green is more vivid in sRGB: {g:?}"
        );
        let srgb = with_profile(plain, &profile(SRGB, 0.0));
        assert_eq!(px(&srgb), [0, 200, 0], "sRGB's own profile changes nothing");
        let notes = decode(&adobe).unwrap().1;
        assert!(
            notes.iter().any(|n| n.contains("color profile")),
            "{notes:?}"
        );
        // Without layers, the merged picture.
        let flat = with_profile(
            fixture::psd(2, 2, &[], [0, 200, 0]),
            &profile(ADOBE_RGB, 2.2),
        );
        assert!(decode(&flat).unwrap().0.flattened().px[0][1] > 200);
    }

    /// F-34: with an adjustment layer in the file the numbers stay as saved
    /// (the adjustment acts on them), and the notes say so.
    #[test]
    fn a_file_with_adjustment_layers_keeps_its_numbers() {
        use crate::formats::icc::tests::{ADOBE_RGB, profile};
        let base = fixture::TestLayer {
            rect: (0, 0, 2, 2),
            rgba: [0, 200, 0, 255],
            ..Default::default()
        };
        let invert = fixture::TestLayer {
            blocks: vec![(*b"nvrt", Vec::new())],
            ..Default::default()
        };
        let f = fixture::psd(2, 2, &[base, invert], [0, 55, 255]);
        let f = with_profile(f, &profile(ADOBE_RGB, 2.2));
        let (stack, notes) = decode(&f).unwrap();
        let has_adjustment = stack
            .layers
            .iter()
            .any(|l| matches!(l.content, Content::Adjustment { .. }));
        assert!(has_adjustment, "{notes:?}");
        assert!(
            notes.iter().any(|n| n.contains("profile is not applied")),
            "{notes:?}"
        );
        match &stack.layers[0].content {
            Content::Pixels { img, .. } => assert_eq!(img.px[0], [0, 200, 0]),
            _ => panic!("the first layer holds pixels"),
        }
    }

    /// #592: a gradient fill layer keeps no pixels and no shape; aligned
    /// with its layer, the gradient spans where its layer mask shows it (as
    /// Photoshop draws it), not the whole image.
    #[test]
    fn a_gradient_fill_spans_its_mask() {
        use crate::formats::descriptor::tests::*;
        let stop = |loc: i32, r: f64, b: f64| {
            obj(desc(
                "Clrt",
                &[
                    ("Clr ", rgb(r, 0.0, b)),
                    ("Type", enumerated("Clry", "UsrS")),
                    ("Lctn", long(loc)),
                    ("Mdpn", long(50)),
                ],
            ))
        };
        let opaque = |loc: i32| {
            obj(desc(
                "TrnS",
                &[
                    ("Opct", unit("#Prc", 100.0)),
                    ("Lctn", long(loc)),
                    ("Mdpn", long(50)),
                ],
            ))
        };
        let grad = obj(desc(
            "Grdn",
            &[
                ("GrdF", enumerated("GrdF", "CstS")),
                (
                    "Clrs",
                    list(vec![stop(0, 255.0, 0.0), stop(4096, 0.0, 255.0)]),
                ),
                ("Trns", list(vec![opaque(0), opaque(4096)])),
            ],
        ));
        let mut gdfl = 16u32.to_be_bytes().to_vec();
        gdfl.extend(desc(
            "null",
            &[
                ("Grad", grad),
                ("Type", enumerated("GrdT", "Lnr ")),
                ("Angl", unit("#Ang", 90.0)),
            ],
        ));
        let bytes = psd(
            4,
            20,
            &[
                TestLayer {
                    name: "White",
                    rect: (0, 0, 20, 4),
                    rgba: [255, 255, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Gradient",
                    // Shown in rows 10 to 20 only.
                    mask: Some(((10, 0, 20, 4), 0, 255)),
                    blocks: vec![(*b"GdFl", gdfl)],
                    ..Default::default()
                },
            ],
            [0, 0, 0],
        );
        let (s, _) = decode(&bytes).unwrap();
        let out = s.flattened();
        // Angle 90: the first stop (red) at the bottom, the last (blue) at
        // the top of the mask's rows, not of the image's.
        let (top, bottom) = (out.get(1, 10), out.get(1, 19));
        assert!(
            top[2] > 220 && top[0] < 35,
            "blue at the mask's top: {top:?}"
        );
        assert!(
            bottom[0] > 220 && bottom[2] < 35,
            "red at its bottom: {bottom:?}"
        );
        assert_eq!(out.get(1, 5), [255, 255, 255], "hidden above");
    }

    /// F-3: an artboard's own background color is a layer at the bottom of
    /// its group, filling its rectangle; a transparent one adds none.
    #[test]
    fn an_artboard_keeps_its_background() {
        use crate::formats::descriptor::tests::*;
        let artb = |kind: i32| {
            let mut v = 16u32.to_be_bytes().to_vec();
            v.extend(desc(
                "artboard",
                &[
                    (
                        "artboardRect",
                        obj(desc(
                            "classFloatRect",
                            &[
                                ("Top ", doub(0.0)),
                                ("Left", doub(2.0)),
                                ("Btom", doub(4.0)),
                                ("Rght", doub(6.0)),
                            ],
                        )),
                    ),
                    ("Clr ", rgb(18.0, 108.0, 200.0)),
                    ("artboardBackgroundType", long(kind)),
                ],
            ));
            v
        };
        let file = |kind: i32| {
            psd(
                8,
                6,
                &[
                    TestLayer {
                        name: "</Layer group>",
                        section: Some(3),
                        ..Default::default()
                    },
                    TestLayer {
                        name: "Dot",
                        rect: (1, 3, 2, 4),
                        rgba: [255, 0, 0, 255],
                        ..Default::default()
                    },
                    TestLayer {
                        name: "Artboard 1",
                        section: Some(1),
                        blend: b"pass",
                        blocks: vec![(*b"artb", artb(kind))],
                        ..Default::default()
                    },
                ],
                [0, 0, 0],
            )
        };
        let (s, _) = decode(&file(4)).unwrap();
        let names: Vec<_> = s
            .layers
            .iter()
            .map(|l| (l.name.as_str(), l.depth))
            .collect();
        assert_eq!(
            names,
            [("Artboard background", 1), ("Dot", 1), ("Artboard 1", 0)]
        );
        let out = s.flattened();
        assert_eq!(
            out.get(2, 0),
            [18, 108, 200],
            "its color inside its rectangle"
        );
        assert_eq!(out.get(3, 1), [255, 0, 0], "under its contents");
        assert_eq!(out.get(7, 5), [255, 255, 255], "nothing outside it");
        let (s, _) = decode(&file(3)).unwrap();
        assert_eq!(s.layers.len(), 2, "a transparent background adds none");
    }

    #[test]
    fn groups_are_kept_and_hide_their_layers() {
        let full = (0, 0, 4, 4);
        let bytes = psd(
            4,
            4,
            &[
                TestLayer {
                    name: "Base",
                    rect: full,
                    ..Default::default()
                },
                TestLayer {
                    name: "</Layer group>",
                    section: Some(3),
                    ..Default::default()
                },
                TestLayer {
                    name: "Inside",
                    rect: full,
                    rgba: [255, 0, 0, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Group",
                    section: Some(1),
                    hidden: true,
                    opacity: 255,
                    blend: b"pass",
                    ..Default::default()
                },
            ],
            [0, 0, 0],
        );
        let (s, _) = decode(&bytes).unwrap();
        let names: Vec<_> = s
            .layers
            .iter()
            .map(|l| (l.name.as_str(), l.visible))
            .collect();
        // L-100: the group is kept, hidden, Pass Through, with its layer
        // inside it (which hides with it).
        assert_eq!(names, [("Base", true), ("Inside", true), ("Group", false)]);
        assert_eq!(
            s.layers.iter().map(|l| l.depth).collect::<Vec<_>>(),
            [0, 1, 0]
        );
        assert!(s.layers[2].is_group() && s.layers[2].blend == BlendMode::PassThrough);
        let hidden = s.flattened();
        let mut shown = s.clone();
        shown.layers[2].visible = true;
        assert_ne!(
            hidden,
            shown.flattened(),
            "the hidden group hides its layer"
        );
    }

    #[test]
    fn no_layers_reads_the_merged_image() {
        let bytes = psd(5, 3, &[], [12, 34, 56]);
        let (s, notes) = decode(&bytes).unwrap();
        assert!(notes.is_empty());
        assert_eq!(s.layers.len(), 1);
        assert_eq!(s.flattened().get(4, 2), [12, 34, 56]);
    }

    /// Spec-assurance phase 3: the picture Photoshop saved is read from a
    /// file with layers too, as it is, whatever the layers draw.
    #[test]
    fn photoshops_own_picture_is_read_beside_the_layers() {
        let bytes = psd(
            8,
            4,
            &[TestLayer {
                name: "Red",
                rect: (0, 0, 4, 8),
                rgba: [255, 0, 0, 255],
                ..Default::default()
            }],
            [12, 34, 56],
        );
        let (s, _) = decode(&bytes).unwrap();
        assert_eq!(s.flattened().get(3, 1), [255, 0, 0]);
        let saved = photoshop_composite(&bytes, true).unwrap();
        assert_eq!((saved.w, saved.h), (8, 4));
        assert_eq!(saved.get(3, 1), [12, 34, 56]);
        assert!(photoshop_composite(b"8BPS", true).is_err());
    }

    #[test]
    fn shapes_are_drawn_from_their_color_and_path() {
        let bytes = psd(
            20,
            10,
            &[
                TestLayer {
                    name: "Paper",
                    rect: (0, 0, 10, 20),
                    rgba: [255, 255, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Shape",
                    rect: (2, 5, 8, 15),
                    shape: Some(([200, 30, 40], [0.2, 0.25, 0.8, 0.75])),
                    ..Default::default()
                },
            ],
            [0; 3],
        );
        let (s, _) = decode(&bytes).unwrap();
        let flat = s.flattened();
        assert_eq!(flat.get(10, 5), [200, 30, 40], "inside the path");
        assert_eq!(flat.get(2, 5), [255, 255, 255], "outside it");
        // Anti-aliased edges: the path's edge at x = 5 is a pixel border.
        assert_eq!(flat.get(5, 5), [200, 30, 40]);
        assert_eq!(flat.get(4, 5), [255, 255, 255]);
    }

    #[test]
    fn clipped_layers_show_only_over_their_base_and_groups_mask_their_layers() {
        let bytes = psd(
            10,
            10,
            &[
                TestLayer {
                    name: "Paper",
                    rect: (0, 0, 10, 10),
                    rgba: [255, 255, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Base",
                    rect: (0, 0, 5, 10),
                    rgba: [0, 0, 255, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Clipped",
                    rect: (0, 0, 10, 10),
                    rgba: [255, 0, 0, 255],
                    clipped: true,
                    ..Default::default()
                },
                TestLayer {
                    name: "</Layer group>",
                    section: Some(3),
                    ..Default::default()
                },
                TestLayer {
                    name: "Inside",
                    rect: (0, 0, 10, 10),
                    rgba: [0, 200, 0, 255],
                    ..Default::default()
                },
                TestLayer {
                    name: "Group",
                    section: Some(1),
                    blend: b"pass",
                    // Shows only the right two columns.
                    mask: Some(((0, 8, 10, 10), 0, 255)),
                    ..Default::default()
                },
            ],
            [0; 3],
        );
        let (s, notes) = decode(&bytes).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let flat = s.flattened();
        assert_eq!(flat.get(2, 2), [255, 0, 0], "clipped over the base");
        assert_eq!(
            flat.get(2, 7),
            [255, 255, 255],
            "not where the base is empty"
        );
        assert_eq!(flat.get(9, 7), [0, 200, 0], "the group's mask shows it");
        assert_eq!(flat.get(5, 7), [255, 255, 255], "and hides it");
    }

    #[test]
    fn descriptor_colors() {
        let mut d = b"xx\0\0\0\0Rd  doub".to_vec();
        d.extend_from_slice(&12.0f64.to_be_bytes());
        d.extend_from_slice(b"\0\0\0\0Grn doub");
        d.extend_from_slice(&200.4f64.to_be_bytes());
        d.extend_from_slice(b"\0\0\0\0Bl  doub");
        d.extend_from_slice(&255.0f64.to_be_bytes());
        assert_eq!(descriptor_color(&d), Some([12, 200, 255]));
        assert_eq!(descriptor_color(b"nothing"), None);
    }

    #[test]
    fn packbits_runs_and_literals() {
        let mut out = [0u8; 7];
        // 3 literal bytes, then a run of 4.
        packbits(&[2, 1, 2, 3, (-3i8) as u8, 9], &mut out).unwrap();
        assert_eq!(out, [1, 2, 3, 9, 9, 9, 9]);
        assert!(packbits(&[5, 1], &mut out).is_err());
    }

    #[test]
    fn broken_files_fail_cleanly() {
        let bytes = psd(
            8,
            6,
            &[TestLayer {
                rect: (0, 0, 6, 8),
                ..Default::default()
            }],
            [0; 3],
        );
        for cut in [10, 30, 60, 120, 200] {
            assert!(decode(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let mut lab = bytes.clone();
        lab[25] = 9;
        assert!(matches!(decode(&lab), Err(Error::Unsupported(_))));
    }
}
