//! Drawing what Photoshop describes rather than stores: gradient and
//! pattern fills (docs/requirements/psd-complete.md, F-1, F-2), also used
//! by layer styles' overlays and strokes. Patterns come from the file's
//! pattern blocks.

use super::descriptor::{Descriptor, Value};
use crate::core::{Image, Mask, Rgb};

/// A pattern stored in the file: its id and pixels (with coverage).
#[derive(Clone, Debug)]
pub struct Pattern {
    pub id: String,
    pub img: Image,
    pub alpha: Mask,
}

/// A gradient: color stops and opacity stops, (position 0..1, midpoint
/// 0..1, value).
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub colors: Vec<(f32, f32, [f32; 3])>,
    pub opacity: Vec<(f32, f32, f32)>,
    /// A noise gradient, stood in for by the middle of its color range.
    pub approximate: bool,
}

/// A color object: RGB, HSB or gray.
pub fn color_of(d: &Descriptor) -> Option<Rgb> {
    let v = |k: &str| d.num(k);
    if let (Some(r), Some(g), Some(b)) = (v("Rd  "), v("Grn "), v("Bl  ")) {
        return Some([r, g, b].map(|c| c.round().clamp(0.0, 255.0) as u8));
    }
    if let (Some(h), Some(s), Some(b)) = (v("H   "), v("Strt"), v("Brgh")) {
        let (s, b) = (s / 100.0, b / 100.0);
        let c = b * s;
        let hp = h.rem_euclid(360.0) / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r, g, bl) = match hp as i64 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = b - c;
        return Some([r, g, bl].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8));
    }
    v("Gry ").map(|g| [(255.0 - g * 2.55).round().clamp(0.0, 255.0) as u8; 3])
}

impl Gradient {
    /// From a gradient object (`Grdn`). A noise gradient (random colors
    /// from a seed) becomes the middle of its color range, approximately.
    pub fn from(d: &Descriptor) -> Option<Gradient> {
        if d.enumerated("GrdF") == Some("ClNs") {
            let range = |k: &str| -> Vec<f32> {
                d.list(k)
                    .map(|l| {
                        l.iter()
                            .filter_map(Value::as_num)
                            .map(|v| v as f32 / 100.0)
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let (lo, hi) = (range("Mnm "), range("Mxm "));
            let mid: [f32; 3] = std::array::from_fn(|c| {
                (lo.get(c).copied().unwrap_or(0.0) + hi.get(c).copied().unwrap_or(1.0)) / 2.0
            });
            return Some(Gradient {
                colors: vec![(0.0, 0.5, mid), (1.0, 0.5, mid)],
                opacity: vec![(0.0, 0.5, 1.0), (1.0, 0.5, 1.0)],
                approximate: true,
            });
        }
        let stops = |key: &str| -> Vec<&Descriptor> {
            d.list(key)
                .map(|l| l.iter().filter_map(Value::as_obj).collect())
                .unwrap_or_default()
        };
        let pos = |s: &Descriptor| (s.num("Lctn").unwrap_or(0.0) / 4096.0).clamp(0.0, 1.0) as f32;
        let mid = |s: &Descriptor| (s.num("Mdpn").unwrap_or(50.0) / 100.0).clamp(0.01, 0.99) as f32;
        let mut colors: Vec<(f32, f32, [f32; 3])> = stops("Clrs")
            .iter()
            .map(|s| {
                let c = s.obj("Clr ").and_then(color_of).unwrap_or([0, 0, 0]);
                (pos(s), mid(s), c.map(|v| v as f32 / 255.0))
            })
            .collect();
        let mut opacity: Vec<(f32, f32, f32)> = stops("Trns")
            .iter()
            .map(|s| {
                (
                    pos(s),
                    mid(s),
                    (s.num("Opct").unwrap_or(100.0) / 100.0) as f32,
                )
            })
            .collect();
        if colors.is_empty() {
            return None;
        }
        if opacity.is_empty() {
            opacity = vec![(0.0, 0.5, 1.0), (1.0, 0.5, 1.0)];
        }
        colors.sort_by(|a, b| a.0.total_cmp(&b.0));
        opacity.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(Gradient {
            colors,
            opacity,
            approximate: false,
        })
    }

    /// Black to white.
    #[cfg(test)]
    pub fn plain(a: Rgb, b: Rgb) -> Gradient {
        Gradient {
            colors: vec![
                (0.0, 0.5, a.map(|v| v as f32 / 255.0)),
                (1.0, 0.5, b.map(|v| v as f32 / 255.0)),
            ],
            opacity: vec![(0.0, 0.5, 1.0), (1.0, 0.5, 1.0)],
            approximate: false,
        }
    }

    /// Color and opacity at `t` (0..1).
    pub fn at(&self, t: f32) -> ([f32; 3], f32) {
        fn sample<const N: usize>(stops: &[(f32, f32, [f32; N])], t: f32) -> [f32; N] {
            let t = t.clamp(0.0, 1.0);
            match stops.iter().position(|s| s.0 >= t) {
                Some(0) => stops[0].2,
                None => stops[stops.len() - 1].2,
                Some(k) => {
                    let (a, b) = (stops[k - 1], stops[k]);
                    let u = if b.0 > a.0 {
                        (t - a.0) / (b.0 - a.0)
                    } else {
                        1.0
                    };
                    // The midpoint (of the earlier stop) is where the mix is
                    // half and half.
                    let m = a.1;
                    let u = if u < m {
                        0.5 * u / m
                    } else {
                        0.5 + 0.5 * (u - m) / (1.0 - m)
                    };
                    std::array::from_fn(|c| a.2[c] + (b.2[c] - a.2[c]) * u)
                }
            }
        }
        let o: Vec<(f32, f32, [f32; 1])> = self.opacity.iter().map(|s| (s.0, s.1, [s.2])).collect();
        (sample(&self.colors, t), sample(&o, t)[0])
    }
}

/// How a gradient is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub kind: Kind,
    /// Degrees, counter-clockwise, 0 = left to right.
    pub angle: f32,
    /// 1 = the box's own size.
    pub scale: f32,
    pub reverse: bool,
    /// The box: x0, y0, x1, y1.
    pub bounds: (f32, f32, f32, f32),
    /// Offset of the center, in pixels.
    pub offset: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Linear,
    Radial,
    Angle,
    Reflected,
    Diamond,
}

impl Kind {
    pub fn from(code: &str) -> Kind {
        match code {
            "Rdl " => Kind::Radial,
            "Angl" => Kind::Angle,
            "Rflc" => Kind::Reflected,
            "Dmnd" => Kind::Diamond,
            _ => Kind::Linear,
        }
    }
}

/// Draws `g` laid out by `l` over a `w` x `h` image: color and coverage.
pub fn draw_gradient(g: &Gradient, l: &Layout, w: usize, h: usize) -> (Image, Mask) {
    draw_gradient_with(g, l, w, h, &|v| v)
}

/// [`draw_gradient`], each color value passed through `encode` (for
/// gradients blended in linear light).
pub fn draw_gradient_with(
    g: &Gradient,
    l: &Layout,
    w: usize,
    h: usize,
    encode: &dyn Fn(f32) -> f32,
) -> (Image, Mask) {
    let (x0, y0, x1, y1) = l.bounds;
    let (cx, cy) = ((x0 + x1) / 2.0 + l.offset.0, (y0 + y1) / 2.0 + l.offset.1);
    let a = l.angle.to_radians();
    let (dx, dy) = (a.cos(), -a.sin());
    // The box's extent along the gradient's direction.
    let len = (((x1 - x0) * dx).abs() + ((y1 - y0) * dy).abs()).max(1.0) * l.scale.max(0.01);
    let mut img = Image::new(w, h, [0, 0, 0]);
    let mut alpha = Mask::empty(w, h);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let along = px * dx + py * dy;
            let across = -px * dy + py * dx;
            let t = match l.kind {
                Kind::Linear => along / len + 0.5,
                Kind::Radial => (along * along + across * across).sqrt() / (len / 2.0),
                Kind::Reflected => along.abs() / (len / 2.0),
                Kind::Diamond => (along.abs() + across.abs()) / (len / 2.0),
                Kind::Angle => {
                    let t = (-across).atan2(along) / std::f32::consts::TAU;
                    t.rem_euclid(1.0)
                }
            };
            let t = if l.reverse { 1.0 - t } else { t };
            let (c, o) = g.at(t);
            let i = y * w + x;
            img.px[i] = c.map(|v| (encode(v) * 255.0).round().clamp(0.0, 255.0) as u8);
            alpha.data[i] = (o * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    (img, alpha)
}

/// A gradient fill descriptor (GdFl, or the gradient of an overlay):
/// the gradient and its layout within `bounds` (the layer's box, or the
/// image's when not aligned with the layer).
pub fn gradient_fill(
    d: &Descriptor,
    bounds: (f32, f32, f32, f32),
    image: (f32, f32),
) -> Option<(Gradient, Layout)> {
    let g = Gradient::from(d.obj("Grad")?)?;
    let aligned = d.boolean("Algn").unwrap_or(true);
    let bounds = if aligned {
        bounds
    } else {
        (0.0, 0.0, image.0, image.1)
    };
    let offset = d
        .obj("Ofst")
        .map(|o| {
            let (bw, bh) = (bounds.2 - bounds.0, bounds.3 - bounds.1);
            (
                (o.num("Hrzn").unwrap_or(0.0) / 100.0) as f32 * bw,
                (o.num("Vrtc").unwrap_or(0.0) / 100.0) as f32 * bh,
            )
        })
        .unwrap_or((0.0, 0.0));
    let layout = Layout {
        kind: Kind::from(d.enumerated("Type").unwrap_or("Lnr ")),
        angle: d.num("Angl").unwrap_or(90.0) as f32,
        scale: (d.num("Scl ").unwrap_or(100.0) / 100.0) as f32,
        reverse: d.boolean("Rvrs").unwrap_or(false),
        bounds,
        offset,
    };
    Some((g, layout))
}

/// Tiles `p` over a `w` x `h` image from (`ox`, `oy`), scaled by `scale`.
pub fn draw_pattern(
    p: &Pattern,
    scale: f32,
    ox: f32,
    oy: f32,
    w: usize,
    h: usize,
) -> (Image, Mask) {
    let (pw, ph) = (p.img.w.max(1), p.img.h.max(1));
    let s = scale.max(0.01);
    let mut img = Image::new(w, h, [0, 0, 0]);
    let mut alpha = Mask::empty(w, h);
    for y in 0..h {
        for x in 0..w {
            // From the pixel's center, as Photoshop does: from its corner the
            // scaled tile slips half a source pixel (streaks across a
            // pattern at 81%).
            let sx = (((x as f32 + 0.5 - ox) / s).floor() as i64).rem_euclid(pw as i64) as usize;
            let sy = (((y as f32 + 0.5 - oy) / s).floor() as i64).rem_euclid(ph as i64) as usize;
            let i = y * w + x;
            img.px[i] = p.img.get(sx, sy);
            alpha.data[i] = p.alpha.get(sx, sy);
        }
    }
    (img, alpha)
}

/// A pattern fill descriptor (PtFl, or a pattern overlay's): the pattern
/// it names, drawn.
pub fn pattern_fill(
    d: &Descriptor,
    patterns: &[Pattern],
    w: usize,
    h: usize,
) -> Option<(Image, Mask)> {
    let id = d.obj("Ptrn")?.text("Idnt")?;
    let p = patterns.iter().find(|p| p.id == id)?;
    let scale = (d.num("Scl ").unwrap_or(100.0) / 100.0) as f32;
    let (ox, oy) = d
        .obj("phase")
        .map(|o| {
            (
                o.num("Hrzn").unwrap_or(0.0) as f32,
                o.num("Vrtc").unwrap_or(0.0) as f32,
            )
        })
        .unwrap_or((0.0, 0.0));
    Some(draw_pattern(p, scale, ox, oy, w, h))
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]))
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// One channel of a virtual memory array: (rectangle, depth, samples).
fn vma_channel(d: &[u8], at: &mut usize) -> Option<Option<(usize, usize, Vec<u8>)>> {
    let written = be32(d, *at)?;
    *at += 4;
    if written == 0 {
        return Some(None);
    }
    let len = be32(d, *at)? as usize;
    *at += 4;
    if len == 0 {
        return Some(None);
    }
    let start = *at;
    let end = start.checked_add(len)?;
    let depth = be32(d, start)?;
    let (t, l, b, r) = (
        be32(d, start + 4)? as i32,
        be32(d, start + 8)? as i32,
        be32(d, start + 12)? as i32,
        be32(d, start + 16)? as i32,
    );
    let compression = *d.get(start + 22)?;
    let (w, h) = ((r - l).max(0) as usize, (b - t).max(0) as usize);
    if depth != 8 || w == 0 || h == 0 || w.checked_mul(h)? > 1 << 26 {
        *at = end;
        return Some(None);
    }
    let data = d.get(start + 23..end)?;
    let mut out = vec![0u8; w * h];
    match compression {
        0 => out.copy_from_slice(data.get(..w * h)?),
        1 => {
            let counts: Vec<usize> = (0..h)
                .map(|y| be16(data, 2 * y).map(|v| v as usize))
                .collect::<Option<_>>()?;
            let mut p = 2 * h;
            for (y, n) in counts.into_iter().enumerate() {
                let src = data.get(p..p + n)?;
                super::psd::unpack_bits(src, &mut out[y * w..(y + 1) * w]).ok()?;
                p += n;
            }
        }
        _ => {
            *at = end;
            return Some(None);
        }
    }
    *at = end;
    Some(Some((w, h, out)))
}

/// The patterns of a Patt / Pat2 / Pat3 block.
pub fn read_patterns(d: &[u8]) -> Vec<Pattern> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= d.len() {
        let Some(len) = be32(d, at).map(|v| v as usize) else {
            break;
        };
        let Some(end) = at.checked_add(4 + len).filter(|&e| e <= d.len()) else {
            break;
        };
        if let Some(p) = pattern(&d[at + 4..end]) {
            out.push(p);
        }
        at = end + (4 - (len % 4)) % 4;
    }
    out
}

fn pattern(d: &[u8]) -> Option<Pattern> {
    let mode = be32(d, 4)?;
    let mut at = 12;
    let name_len = be32(d, at)? as usize;
    at += 4 + name_len.checked_mul(2)?;
    let id_len = *d.get(at)? as usize;
    let id = String::from_utf8_lossy(d.get(at + 1..at + 1 + id_len)?).into_owned();
    at += 1 + id_len;
    let palette = if mode == 2 {
        let p = d.get(at..at + 768)?.to_vec();
        at += 768;
        Some(p)
    } else {
        None
    };
    // The virtual memory array list.
    at += 8;
    let (_t, _l, _b, _r) = (
        be32(d, at)?,
        be32(d, at + 4)?,
        be32(d, at + 8)?,
        be32(d, at + 12)?,
    );
    at += 16;
    let n = be32(d, at)? as usize;
    at += 4;
    let mut chans = Vec::new();
    for _ in 0..(n + 2).min(28) {
        if at >= d.len() {
            break;
        }
        chans.push(vma_channel(d, &mut at)?);
    }
    let first = chans.iter().flatten().next()?;
    let (w, h) = (first.0, first.1);
    let plane = |k: usize| {
        chans
            .get(k)
            .and_then(|c| c.as_ref())
            .filter(|c| (c.0, c.1) == (w, h))
            .map(|c| &c.2)
    };
    let mut img = Image::new(w, h, [0, 0, 0]);
    match (mode, &palette) {
        (2, Some(pal)) => {
            let idx = plane(0)?;
            for (p, &i) in img.px.iter_mut().zip(idx) {
                let i = i as usize;
                *p = [pal[i * 3], pal[i * 3 + 1], pal[i * 3 + 2]];
            }
        }
        (1, _) => {
            let g = plane(0)?;
            for (p, &v) in img.px.iter_mut().zip(g) {
                *p = [v; 3];
            }
        }
        _ => {
            let (r, g, b) = (plane(0)?, plane(1)?, plane(2)?);
            for (i, p) in img.px.iter_mut().enumerate() {
                *p = [r[i], g[i], b[i]];
            }
        }
    }
    // A transparency plane, when there is one beyond the color planes.
    let color_planes = if mode == 3 { 3 } else { 1 };
    let alpha = match plane(color_planes) {
        Some(a) if n > color_planes => Mask {
            w,
            h,
            data: a.clone(),
        },
        _ => Mask::full(w, h),
    };
    Some(Pattern { id, img, alpha })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradients_with_stops_and_midpoints() {
        let g = Gradient::plain([0, 0, 0], [255, 255, 255]);
        assert_eq!(g.at(0.5).0.map(|v| (v * 255.0).round()), [128.0; 3]);
        let mut skew = g.clone();
        skew.colors[0].1 = 0.25;
        assert!((skew.at(0.25).0[0] - 0.5).abs() < 1e-3, "midpoint at 25 %");
        let l = Layout {
            kind: Kind::Linear,
            angle: 0.0,
            scale: 1.0,
            reverse: false,
            bounds: (0.0, 0.0, 100.0, 10.0),
            offset: (0.0, 0.0),
        };
        let (img, a) = draw_gradient(&g, &l, 100, 10);
        assert!(img.get(0, 5)[0] < 5 && img.get(99, 5)[0] > 250 && a.get(50, 5) == 255);
        let up = Layout { angle: 90.0, ..l };
        let (img, _) = draw_gradient(&g, &up, 100, 10);
        assert!(
            img.get(50, 9)[0] < 30 && img.get(50, 0)[0] > 225,
            "90°: dark at the bottom"
        );
        let radial = Layout {
            kind: Kind::Radial,
            bounds: (0.0, 0.0, 100.0, 100.0),
            ..l
        };
        let (img, _) = draw_gradient(&g, &radial, 100, 100);
        assert!(img.get(50, 50)[0] < 10 && img.get(0, 50)[0] > 245);
    }

    fn parsed(bytes: Vec<u8>) -> Descriptor {
        crate::formats::descriptor::read(&bytes).expect("descriptor")
    }

    /// A gradient object: two color stops and two opacity stops.
    fn gradient_object() -> Vec<u8> {
        use crate::formats::descriptor::tests::*;
        let stop = |loc: f64, r: f64, g: f64, b: f64| {
            obj(desc(
                "Clrt",
                &[
                    ("Clr ", rgb(r, g, b)),
                    ("Type", enumerated("Clry", "UsrS")),
                    ("Lctn", long(loc as i32)),
                    ("Mdpn", long(50)),
                ],
            ))
        };
        let trans = |loc: f64, o: f64| {
            obj(desc(
                "TrnS",
                &[
                    ("Opct", unit("#Prc", o)),
                    ("Lctn", long(loc as i32)),
                    ("Mdpn", long(50)),
                ],
            ))
        };
        obj(desc(
            "Grdn",
            &[
                ("GrdF", enumerated("GrdF", "CstS")),
                (
                    "Clrs",
                    list(vec![
                        stop(0.0, 255.0, 0.0, 0.0),
                        stop(4096.0, 0.0, 0.0, 255.0),
                    ]),
                ),
                ("Trns", list(vec![trans(0.0, 100.0), trans(4096.0, 50.0)])),
            ],
        ))
    }

    #[test]
    fn gradient_fills_read_stops_layout_offset_and_alignment() {
        use crate::formats::descriptor::tests::*;
        let d = parsed(desc(
            "GdFl",
            &[
                ("Grad", gradient_object()),
                ("Type", enumerated("GrdT", "Rdl ")),
                ("Angl", unit("#Ang", 45.0)),
                ("Scl ", unit("#Prc", 50.0)),
                ("Rvrs", boolean(true)),
                ("Algn", boolean(true)),
                (
                    "Ofst",
                    obj(desc(
                        "Pnt ",
                        &[("Hrzn", unit("#Prc", 10.0)), ("Vrtc", unit("#Prc", -20.0))],
                    )),
                ),
            ],
        ));
        let (g, l) = gradient_fill(&d, (10.0, 10.0, 110.0, 60.0), (200.0, 100.0)).unwrap();
        assert_eq!(g.colors.len(), 2);
        assert_eq!(g.opacity.len(), 2);
        assert!(!g.approximate);
        assert_eq!(l.kind, Kind::Radial);
        assert_eq!((l.angle, l.scale, l.reverse), (45.0, 0.5, true));
        assert_eq!(l.bounds, (10.0, 10.0, 110.0, 60.0));
        assert_eq!(l.offset, (10.0, -10.0), "percent of the layer's box");
        // Not aligned with the layer: the whole image is the box.
        let d = parsed(desc(
            "GdFl",
            &[("Grad", gradient_object()), ("Algn", boolean(false))],
        ));
        let (_, l) = gradient_fill(&d, (10.0, 10.0, 110.0, 60.0), (200.0, 100.0)).unwrap();
        assert_eq!(l.bounds, (0.0, 0.0, 200.0, 100.0));
        assert_eq!(l.kind, Kind::Linear, "the default");
        // No gradient, or no stops: nothing to draw.
        assert!(
            gradient_fill(&parsed(desc("GdFl", &[])), (0.0, 0.0, 1.0, 1.0), (1.0, 1.0)).is_none()
        );
        let empty = obj(desc("Grdn", &[("GrdF", enumerated("GrdF", "CstS"))]));
        let d = parsed(desc("GdFl", &[("Grad", empty)]));
        assert!(gradient_fill(&d, (0.0, 0.0, 1.0, 1.0), (1.0, 1.0)).is_none());
    }

    #[test]
    fn noise_gradients_stand_in_with_their_middle_color() {
        use crate::formats::descriptor::tests::*;
        let range = |a: f64, b: f64, c: f64| list(vec![doub(a), doub(b), doub(c)]);
        let d = parsed(desc(
            "Grdn",
            &[
                ("GrdF", enumerated("GrdF", "ClNs")),
                ("Mnm ", range(0.0, 0.0, 0.0)),
                ("Mxm ", range(100.0, 50.0, 0.0)),
            ],
        ));
        let g = Gradient::from(&d).unwrap();
        assert!(g.approximate);
        assert_eq!(
            g.colors[0].2.map(|v| (v * 100.0).round()),
            [50.0, 25.0, 0.0]
        );
    }

    #[test]
    fn colors_come_from_rgb_hsb_and_gray_objects() {
        use crate::formats::descriptor::tests::*;
        let c = |items: &[(&str, Vec<u8>)]| color_of(&parsed(desc("Clr ", items)));
        assert_eq!(
            c(&[
                ("Rd  ", doub(10.0)),
                ("Grn ", doub(20.0)),
                ("Bl  ", doub(300.0))
            ]),
            Some([10, 20, 255])
        );
        // Hue 0 / 120 / 240 at full saturation and brightness.
        for (h, want) in [
            (0.0, [255, 0, 0]),
            (120.0, [0, 255, 0]),
            (240.0, [0, 0, 255]),
        ] {
            assert_eq!(
                c(&[
                    ("H   ", doub(h)),
                    ("Strt", doub(100.0)),
                    ("Brgh", doub(100.0))
                ]),
                Some(want),
                "hue {h}"
            );
        }
        for h in [60.0, 180.0, 300.0] {
            assert!(
                c(&[
                    ("H   ", doub(h)),
                    ("Strt", doub(50.0)),
                    ("Brgh", doub(80.0))
                ])
                .is_some()
            );
        }
        assert_eq!(
            c(&[("Gry ", doub(100.0))]),
            Some([0, 0, 0]),
            "gray is ink: 100 is black"
        );
        assert_eq!(c(&[]), None);
        for (code, kind) in [
            ("Rdl ", Kind::Radial),
            ("Angl", Kind::Angle),
            ("Rflc", Kind::Reflected),
            ("Dmnd", Kind::Diamond),
            ("Lnr ", Kind::Linear),
        ] {
            assert_eq!(Kind::from(code), kind);
        }
    }

    #[test]
    fn pattern_fills_find_their_pattern_by_id() {
        use crate::formats::descriptor::tests::*;
        let mut p = Pattern {
            id: "abc".into(),
            img: Image::new(2, 1, [0, 0, 0]),
            alpha: Mask::full(2, 1),
        };
        p.img.set(1, 0, [9, 9, 9]);
        let by = |id: &str| {
            parsed(desc(
                "PtFl",
                &[
                    (
                        "Ptrn",
                        obj(desc(
                            "Ptrn",
                            &[(
                                "Idnt",
                                [
                                    &b"TEXT"[..],
                                    &(id.len() as u32 + 1).to_be_bytes(),
                                    &id.encode_utf16()
                                        .chain([0])
                                        .flat_map(u16::to_be_bytes)
                                        .collect::<Vec<u8>>(),
                                ]
                                .concat(),
                            )],
                        )),
                    ),
                    ("Scl ", unit("#Prc", 100.0)),
                    (
                        "phase",
                        obj(desc("Pnt ", &[("Hrzn", doub(1.0)), ("Vrtc", doub(0.0))])),
                    ),
                ],
            ))
        };
        let (img, _) = pattern_fill(&by("abc"), std::slice::from_ref(&p), 4, 1).unwrap();
        assert_eq!(img.get(0, 0), [9, 9, 9], "shifted one pixel by the phase");
        assert!(pattern_fill(&by("other"), &[p], 4, 1).is_none());
    }

    #[test]
    fn patterns_tile() {
        let mut p = Pattern {
            id: "x".into(),
            img: Image::new(2, 2, [0, 0, 0]),
            alpha: Mask::full(2, 2),
        };
        p.img.set(1, 0, [255, 0, 0]);
        let (img, a) = draw_pattern(&p, 1.0, 0.0, 0.0, 5, 3);
        assert_eq!(
            (img.get(1, 0), img.get(3, 2), img.get(4, 0)),
            ([255, 0, 0], [255, 0, 0], [0, 0, 0])
        );
        assert_eq!(a.get(4, 2), 255);
        assert!(read_patterns(&[0, 0, 0, 200, 1, 2]).is_empty(), "damaged");
    }

    /// N-8: a scaled pattern is sampled from each pixel's center: a 4-wide
    /// tile at 75% reads source pixels 0, 2, 3, 0 (from the corner it read
    /// 0, 1, 2, 0 and slipped half a source pixel).
    #[test]
    fn a_scaled_pattern_is_sampled_from_the_pixel_centers() {
        let mut p = Pattern {
            id: "x".into(),
            img: Image::new(4, 1, [0, 0, 0]),
            alpha: Mask::full(4, 1),
        };
        for x in 0..4 {
            p.img.set(x, 0, [x as u8 * 10, 0, 0]);
        }
        let (img, _) = draw_pattern(&p, 0.75, 0.0, 0.0, 4, 1);
        let got: Vec<u8> = (0..4).map(|x| img.get(x, 0)[0]).collect();
        assert_eq!(got, vec![0, 20, 30, 0]);
    }
}
