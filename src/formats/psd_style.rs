//! Photoshop layer styles as pixel layers (docs/requirements/psd-complete.md,
//! S-1 .. S-4): each enabled effect becomes a layer of its own, drawn from
//! the styled layer's shape (its coverage), with the effect's color,
//! blend mode and opacity. Below the layer: drop shadow, outer glow; above
//! it: the interior effects, overlays and the stroke.

use super::descriptor::{Descriptor, Value};
use super::psd_paint::{self as paint, Pattern};
use crate::core::{Image, Mask, Rgb};
use crate::engine::blend::BlendMode;
use crate::ops::develop::guided::box_mean;

/// One effect, drawn.
pub struct EffectLayer {
    pub name: &'static str,
    pub img: Image,
    pub alpha: Mask,
    pub blend: BlendMode,
    /// 0..1
    pub opacity: f32,
    /// Above the layer (else below).
    pub above: bool,
    /// Approximated (bevel, satin).
    pub approximated: bool,
}

impl EffectLayer {
    /// L-140: an interior effect (an overlay, satin, inner glow), which a
    /// base draws over the layers clipped to it.
    pub fn interior(&self) -> bool {
        matches!(
            self.name,
            "Color overlay" | "Gradient overlay" | "Pattern overlay" | "Satin" | "Inner glow"
        )
    }
}

/// What the effects need to know about the file.
pub struct Light {
    pub angle: f64,
    pub altitude: f64,
}

/// A blend mode as newer files name it in descriptors ("screen",
/// "softLight") as the four-letter code older ones use.
fn short_code(code: &str) -> &str {
    match code {
        "normal" => "Nrml",
        "multiply" => "Mltp",
        "screen" => "Scrn",
        "overlay" => "Ovrl",
        "softLight" => "SftL",
        "hardLight" => "HrdL",
        "colorDodge" => "CDdg",
        "colorBurn" => "CBrn",
        "darken" => "Drkn",
        "lighten" => "Lghn",
        "difference" => "Dfrn",
        "exclusion" => "Xclu",
        "hue" => "H   ",
        "saturation" => "Strt",
        "color" => "Clr ",
        "luminosity" => "Lmns",
        "linearLight" => "lLit",
        "linearBurn" => "lbrn",
        "darkerColor" => "dkCl",
        "lighterColor" => "lgCl",
        "vividLight" => "vLit",
        "pinLight" => "pLit",
        "hardMix" => "hMix",
        "blendDivide" => "fdiv",
        other => other,
    }
}

/// Photoshop's blend mode codes in descriptors (the four-letter ones, and
/// the names newer files use).
pub fn blend_code(code: &str) -> BlendMode {
    match short_code(code) {
        "Mltp" => BlendMode::Multiply,
        "Scrn" => BlendMode::Screen,
        "Ovrl" => BlendMode::Overlay,
        "SftL" => BlendMode::SoftLight,
        "HrdL" => BlendMode::HardLight,
        "CDdg" => BlendMode::ColorDodge,
        "CBrn" => BlendMode::ColorBurn,
        "Drkn" => BlendMode::Darken,
        "Lghn" => BlendMode::Lighten,
        "Dfrn" => BlendMode::Difference,
        "Xclu" => BlendMode::Exclusion,
        "H   " => BlendMode::Hue,
        "Strt" => BlendMode::Saturation,
        "Clr " => BlendMode::Color,
        "Lmns" => BlendMode::Luminosity,
        "linearDodge" => BlendMode::Add,
        "Sbtr" | "blendSubtraction" => BlendMode::Subtract,
        "lLit" => BlendMode::LinearLight,
        "lbrn" => BlendMode::LinearBurn,
        "dkCl" => BlendMode::DarkerColor,
        "lgCl" => BlendMode::LighterColor,
        "vLit" => BlendMode::VividLight,
        "pLit" => BlendMode::PinLight,
        "hMix" => BlendMode::HardMix,
        "fdiv" => BlendMode::Divide,
        _ => BlendMode::Normal,
    }
}

/// Blur of a plane: three box passes (close to a Gaussian of `sigma`).
fn blur(p: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma < 0.5 {
        return p.to_vec();
    }
    // Two box passes of the radius: a blur that reaches as far as the
    // effect's size and no further, as Photoshop's does (fitted on its
    // shadows, glows and inner shadows: three passes spread too far).
    let r = ((sigma * sigma + 1.0).sqrt().round() as usize).max(1);
    let a = box_mean(p, w, h, r);
    box_mean(&a, w, h, r)
}

/// A glow's Range (`Inpr`, Photoshop's default 50 %): its contour spans
/// that part of the blur, so the glow is the blurred coverage divided by it.
fn in_range(p: Vec<f32>, d: &Descriptor) -> Vec<f32> {
    let range = (d.num("Inpr").unwrap_or(50.0) / 100.0).clamp(0.01, 1.0) as f32;
    p.into_iter().map(|v| (v / range).min(1.0)).collect()
}

/// Euclidean distance from each pixel to the nearest pixel where `inside`
/// holds (0 there), by the Felzenszwalb–Huttenlocher transform.
fn distance(inside: &[bool], w: usize, h: usize) -> Vec<f32> {
    const INF: f32 = 1e12;
    let pass = |f: &[f32], n: usize| -> Vec<f32> {
        let mut d = vec![0f32; n];
        let mut v = vec![0usize; n];
        let mut z = vec![0f32; n + 1];
        let mut k = 0;
        v[0] = 0;
        z[0] = -INF;
        z[1] = INF;
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32))
                    / (2.0 * (q as f32 - p as f32));
                if s <= z[k] && k > 0 {
                    k -= 1;
                } else {
                    k += 1;
                    v[k] = q;
                    z[k] = s;
                    z[k + 1] = INF;
                    break;
                }
            }
        }
        k = 0;
        for (q, out) in d.iter_mut().enumerate() {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let p = v[k];
            *out = (q as f32 - p as f32).powi(2) + f[p];
        }
        d
    };
    let mut g: Vec<f32> = inside.iter().map(|&i| if i { 0.0 } else { INF }).collect();
    for x in 0..w {
        let col: Vec<f32> = (0..h).map(|y| g[y * w + x]).collect();
        for (y, v) in pass(&col, h).into_iter().enumerate() {
            g[y * w + x] = v;
        }
    }
    for y in 0..h {
        let row = pass(&g[y * w..(y + 1) * w], w);
        g[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    g.into_iter().map(f32::sqrt).collect()
}

/// The shape grown by `r` pixels (anti-aliased).
fn grow(a: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    grow_from(a, w, h, r, 0.5)
}

/// The shape grown by `r` pixels from where it covers `from` or more (and
/// anything).
fn grow_from(a: &[f32], w: usize, h: usize, r: f32, from: f32) -> Vec<f32> {
    if r <= 0.0 {
        return a.to_vec();
    }
    let inside: Vec<bool> = a.iter().map(|&v| v >= from && v > 0.0).collect();
    let d = distance(&inside, w, h);
    d.iter()
        .zip(a)
        .map(|(&d, &v)| (r + 1.0 - d).clamp(0.0, 1.0).max(v))
        .collect()
}

/// The shape shrunk by `r` pixels.
fn shrink(a: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let inv: Vec<f32> = a.iter().map(|v| 1.0 - v).collect();
    grow(&inv, w, h, r).into_iter().map(|v| 1.0 - v).collect()
}

/// `a` moved by (dx, dy), what comes in empty.
fn shifted(a: &[f32], w: usize, h: usize, dx: f32, dy: f32) -> Vec<f32> {
    let (ix, iy) = (dx.round() as i64, dy.round() as i64);
    let mut out = vec![0f32; a.len()];
    for y in 0..h as i64 {
        let sy = y - iy;
        if sy < 0 || sy >= h as i64 {
            continue;
        }
        for x in 0..w as i64 {
            let sx = x - ix;
            if sx >= 0 && sx < w as i64 {
                out[(y * w as i64 + x) as usize] = a[(sy * w as i64 + sx) as usize];
            }
        }
    }
    out
}

/// Spread (or choke) `s` of `size`: that part grows solid, the rest blurs
/// (L-141). What grows is the shape's part covered more than (1 - s)^20:
/// half and more with no spread, nearly all of a soft shape's fringe with
/// a quarter (fitted on Photoshop's shadows of soft shapes).
fn spread_blur(a: &[f32], w: usize, h: usize, size: f32, s: f32) -> Vec<f32> {
    let s = s.clamp(0.0, 1.0);
    let from = if s > 0.0 { (1.0 - s).powi(20) } else { 0.5 };
    let grown = grow_from(a, w, h, size * s, from);
    blur(&grown, w, h, size * (1.0 - s) / 2.0)
}

fn to_mask(p: &[f32], w: usize, h: usize) -> Mask {
    Mask {
        w,
        h,
        data: p
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect(),
    }
}

fn opacity(d: &Descriptor, key: &str) -> f32 {
    (d.num(key).unwrap_or(100.0) / 100.0).clamp(0.0, 1.0) as f32
}

/// The enabled effects of each kind: single objects and "multi" lists.
fn effects<'a>(fx: &'a Descriptor, single: &str, multi: &str) -> Vec<&'a Descriptor> {
    let mut out = Vec::new();
    for key in [single, multi] {
        match fx.get(key) {
            Some(Value::Obj(d)) => out.push(d),
            Some(Value::List(l)) => out.extend(l.iter().filter_map(Value::as_obj)),
            _ => {}
        }
    }
    out.into_iter()
        .filter(|d| d.boolean("enab").unwrap_or(false))
        .collect()
}

/// The direction light comes from, as (dx, dy) of the shadow's offset per
/// pixel of distance.
fn away_from_light(d: &Descriptor, light: &Light) -> (f32, f32) {
    let angle = if d.boolean("uglg").unwrap_or(true) {
        light.angle
    } else {
        d.num("lagl").unwrap_or(light.angle)
    } as f32;
    let a = angle.to_radians();
    (-a.cos(), a.sin())
}

/// Every effect of a layer style. `a`: the layer's coverage (0..1), at
/// image size; `bounds`: the layer's box, for gradients aligned with it.
#[allow(clippy::too_many_arguments)]
pub fn render(
    fx: &Descriptor,
    a: &[f32],
    opaque: Option<&[f32]>,
    w: usize,
    h: usize,
    bounds: (f32, f32, f32, f32),
    light: &Light,
    patterns: &[Pattern],
) -> Vec<EffectLayer> {
    // Where the layer's own pixels are opaque, before its mask (an outside
    // stroke is not drawn under them; the mask then hides stroke and
    // pixels alike).
    let opaque = opaque.unwrap_or(a);
    if !fx.boolean("masterFXSwitch").unwrap_or(true) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let solid = |c: Rgb| Image::new(w, h, c);
    let mode = |d: &Descriptor| blend_code(d.enumerated("Md  ").unwrap_or("Nrml"));
    let color = |d: &Descriptor, def: Rgb| d.obj("Clr ").and_then(paint::color_of).unwrap_or(def);
    let inside = |p: Vec<f32>| -> Vec<f32> { p.iter().zip(a).map(|(v, s)| v * s).collect() };
    // Below the layer (drawn first, lowest first).
    for d in effects(fx, "DrSh", "dropShadowMulti") {
        let (ux, uy) = away_from_light(d, light);
        let dist = d.num("Dstn").unwrap_or(5.0) as f32;
        let size = d.num("blur").unwrap_or(5.0) as f32;
        let moved = shifted(a, w, h, ux * dist, uy * dist);
        let p = spread_blur(
            &moved,
            w,
            h,
            size,
            (d.num("Ckmt").unwrap_or(0.0) / 100.0) as f32,
        );
        out.push(EffectLayer {
            name: "Drop shadow",
            img: solid(color(d, [0, 0, 0])),
            alpha: to_mask(&p, w, h),
            blend: mode(d),
            opacity: opacity(d, "Opct"),
            above: false,
            approximated: false,
        });
    }
    for d in effects(fx, "OrGl", "outerGlowMulti") {
        let size = d.num("blur").unwrap_or(5.0) as f32;
        let p = spread_blur(a, w, h, size, (d.num("Ckmt").unwrap_or(0.0) / 100.0) as f32);
        let p = in_range(p, d);
        out.push(EffectLayer {
            name: "Outer glow",
            img: solid(color(d, [255, 255, 190])),
            alpha: to_mask(&p, w, h),
            blend: mode(d),
            opacity: opacity(d, "Opct"),
            above: false,
            approximated: false,
        });
    }
    // Above the layer, lowest first: overlays, satin, inner glow and
    // shadow, bevel, stroke.
    for d in effects(fx, "patternFill", "patternFillMulti") {
        if let Some((img, pa)) = paint::pattern_fill(d, patterns, w, h) {
            let p: Vec<f32> = pa
                .data
                .iter()
                .zip(a)
                .map(|(v, s)| *v as f32 / 255.0 * s)
                .collect();
            out.push(EffectLayer {
                name: "Pattern overlay",
                img,
                alpha: to_mask(&p, w, h),
                blend: mode(d),
                opacity: opacity(d, "Opct"),
                above: true,
                approximated: false,
            });
        }
    }
    for d in effects(fx, "GrFl", "gradientFillMulti") {
        if let Some((g, l)) = paint::gradient_fill(d, bounds, (w as f32, h as f32)) {
            let approximated = g.approximate;
            let (img, ga) = paint::draw_gradient(&g, &l, w, h);
            let p: Vec<f32> = ga
                .data
                .iter()
                .zip(a)
                .map(|(v, s)| *v as f32 / 255.0 * s)
                .collect();
            out.push(EffectLayer {
                name: "Gradient overlay",
                img,
                alpha: to_mask(&p, w, h),
                blend: mode(d),
                opacity: opacity(d, "Opct"),
                above: true,
                approximated,
            });
        }
    }
    for d in effects(fx, "SoFi", "solidFillMulti") {
        out.push(EffectLayer {
            name: "Color overlay",
            img: solid(color(d, [255, 0, 0])),
            alpha: to_mask(a, w, h),
            blend: mode(d),
            opacity: opacity(d, "Opct"),
            above: true,
            approximated: false,
        });
    }
    for d in effects(fx, "ChFX", "satinMulti") {
        let (ux, uy) = away_from_light(
            &Descriptor {
                items: vec![
                    ("uglg".into(), Value::Bool(false)),
                    (
                        "lagl".into(),
                        d.get("lagl").cloned().unwrap_or(Value::Num(19.0)),
                    ),
                ],
                ..Default::default()
            },
            light,
        );
        let dist = d.num("Dstn").unwrap_or(11.0) as f32;
        let size = d.num("blur").unwrap_or(14.0) as f32;
        let p1 = blur(&shifted(a, w, h, ux * dist, uy * dist), w, h, size / 2.0);
        let p2 = blur(&shifted(a, w, h, -ux * dist, -uy * dist), w, h, size / 2.0);
        let mut p: Vec<f32> = p1.iter().zip(&p2).map(|(x, y)| (x - y).abs()).collect();
        if d.boolean("Invr").unwrap_or(true) {
            p = p.iter().map(|v| 1.0 - v).collect();
        }
        out.push(EffectLayer {
            name: "Satin",
            img: solid(color(d, [0, 0, 0])),
            alpha: to_mask(&inside(p), w, h),
            blend: mode(d),
            opacity: opacity(d, "Opct"),
            above: true,
            approximated: true,
        });
    }
    for d in effects(fx, "IrGl", "innerGlowMulti") {
        let size = d.num("blur").unwrap_or(5.0) as f32;
        let choke = (d.num("Ckmt").unwrap_or(0.0) / 100.0) as f32;
        let edge = d.enumerated("glwS") != Some("SrcC");
        let core = blur(
            &shrink(a, w, h, size * choke),
            w,
            h,
            size * (1.0 - choke) / 2.0,
        );
        let p: Vec<f32> = core
            .iter()
            .map(|v| if edge { 1.0 - v } else { *v })
            .collect();
        let p = in_range(p, d);
        out.push(EffectLayer {
            name: "Inner glow",
            img: solid(color(d, [255, 255, 190])),
            alpha: to_mask(&inside(p), w, h),
            blend: mode(d),
            opacity: opacity(d, "Opct"),
            above: true,
            approximated: false,
        });
    }
    for d in effects(fx, "IrSh", "innerShadowMulti") {
        let (ux, uy) = away_from_light(d, light);
        let dist = d.num("Dstn").unwrap_or(5.0) as f32;
        let size = d.num("blur").unwrap_or(5.0) as f32;
        let choke = (d.num("Ckmt").unwrap_or(0.0) / 100.0) as f32;
        // The shadow of the hole the shape leaves, cast inwards.
        let hole: Vec<f32> = a.iter().map(|v| 1.0 - v).collect();
        let moved = shifted(&hole, w, h, ux * dist, uy * dist);
        let p = spread_blur(&moved, w, h, size, choke);
        out.push(EffectLayer {
            name: "Inner shadow",
            img: solid(color(d, [0, 0, 0])),
            alpha: to_mask(&inside(p), w, h),
            blend: mode(d),
            opacity: opacity(d, "Opct"),
            above: true,
            approximated: false,
        });
    }
    for d in effects(fx, "ebbl", "bevelEmbossMulti") {
        out.extend(bevel(d, a, w, h, light));
    }
    for d in effects(fx, "FrFX", "frameFXMulti") {
        let size = d.num("Sz  ").unwrap_or(3.0) as f32;
        let outside = |r: f32| -> Vec<f32> {
            grow(a, w, h, r)
                .iter()
                .zip(a)
                .map(|(g, s)| (g - s).max(0.0))
                .collect()
        };
        let inner = |r: f32| -> Vec<f32> {
            shrink(a, w, h, r)
                .iter()
                .zip(a)
                .map(|(k, s)| (s - k).max(0.0))
                .collect()
        };
        // Outside: Photoshop strokes every pixel the layer covers at all
        // (any alpha; the soft rim of a shape's edge is its outline, not
        // more of it), grown by the size, but not its opaque pixels, under
        // the layer: a layer that fades out is ringed at its faintest pixels
        // and shows the stroke through where it is see-through, while an
        // opaque shape with a low fill opacity does not (#593, fitted on
        // its pictures).
        let position = d.enumerated("Styl");
        let under = !matches!(position, Some("InsF") | Some("CtrF"));
        let p = match position {
            None | Some("OutF") => {
                let half: Vec<bool> = a.iter().map(|&v| v >= 0.5).collect();
                let to_half = distance(&half, w, h);
                let support: Vec<bool> = a
                    .iter()
                    .zip(&to_half)
                    .map(|(&v, &d)| v >= 0.5 || (v > 0.0 && d > 1.5))
                    .collect();
                distance(&support, w, h)
                    .iter()
                    .zip(opaque)
                    .map(|(&d, &v)| {
                        if v >= 1.0 {
                            0.0
                        } else {
                            (size + 1.0 - d).clamp(0.0, 1.0)
                        }
                    })
                    .collect()
            }
            Some("InsF") => inner(size),
            Some("CtrF") => outside(size / 2.0)
                .iter()
                .zip(inner(size / 2.0))
                .map(|(o, i)| o + i)
                .collect(),
            _ => outside(size),
        };
        // A gradient or pattern that can't be drawn (a noise gradient, a
        // missing pattern) falls back to the stroke's color.
        let plain = || (solid(color(d, [0, 0, 0])), Mask::full(w, h));
        let mut approximated = false;
        let drawn = match d.enumerated("PntT") {
            Some("GrFl") => paint::gradient_fill(d, bounds, (w as f32, h as f32)).map(|(g, l)| {
                approximated = g.approximate;
                paint::draw_gradient(&g, &l, w, h)
            }),
            Some("Ptrn") => paint::pattern_fill(d, patterns, w, h),
            _ => Some((solid(color(d, [255, 0, 0])), Mask::full(w, h))),
        };
        approximated |= drawn.is_none();
        let (img, fill_alpha) = drawn.unwrap_or_else(plain);
        let p: Vec<f32> = p
            .iter()
            .zip(&fill_alpha.data)
            .map(|(v, f)| v * *f as f32 / 255.0)
            .collect();
        out.push(EffectLayer {
            name: "Stroke",
            img,
            alpha: to_mask(&p, w, h),
            blend: mode(d),
            opacity: opacity(d, "Opct"),
            above: !under,
            approximated,
        });
    }
    out
}

/// Bevel and emboss, approximated (S-2): the shape's edge raised into a
/// height map, lit from the light's angle and altitude; the lit side as
/// the highlight layer, the other as the shadow layer.
fn bevel(d: &Descriptor, a: &[f32], w: usize, h: usize, light: &Light) -> Vec<EffectLayer> {
    let size = (d.num("blur").unwrap_or(5.0) as f32).max(1.0);
    let depth = (d.num("srgR").unwrap_or(100.0) / 100.0) as f32;
    let down = d.enumerated("bvlD") == Some("Out ");
    let style = d.enumerated("bvlS").unwrap_or("InrB");
    let (angle, alt) = if d.boolean("uglg").unwrap_or(true) {
        (light.angle, light.altitude)
    } else {
        (
            d.num("lagl").unwrap_or(120.0),
            d.num("Lald").unwrap_or(30.0),
        )
    };
    // Height: rises over `size` pixels inside the edge (inner bevel), or
    // outside it (outer), or both (emboss).
    let inside_d = distance(&a.iter().map(|&v| v < 0.5).collect::<Vec<_>>(), w, h);
    let outside_d = distance(&a.iter().map(|&v| v >= 0.5).collect::<Vec<_>>(), w, h);
    let height: Vec<f32> = (0..w * h)
        .map(|i| {
            let hin = (inside_d[i] / size).min(1.0);
            let hout = 1.0 - (outside_d[i] / size).min(1.0);
            match style {
                "OtrB" => {
                    if a[i] >= 0.5 {
                        1.0
                    } else {
                        hout
                    }
                }
                "Embs" | "PlEb" => {
                    if a[i] >= 0.5 {
                        0.5 + hin / 2.0
                    } else {
                        hout / 2.0
                    }
                }
                _ => {
                    if a[i] >= 0.5 {
                        hin
                    } else {
                        0.0
                    }
                }
            }
        })
        .collect();
    let height = blur(
        &height,
        w,
        h,
        (d.num("Sftn").unwrap_or(0.0) as f32 / 2.0).max(0.6),
    );
    let (la, lalt) = ((angle as f32).to_radians(), (alt as f32).to_radians());
    let lx = la.cos() * lalt.cos();
    let ly = -la.sin() * lalt.cos();
    let lz = lalt.sin();
    let sign = if down { -1.0 } else { 1.0 };
    let region: Vec<f32> = match style {
        "OtrB" => a.iter().map(|v| 1.0 - v).collect(),
        "Embs" | "PlEb" => vec![1.0; w * h],
        _ => a.to_vec(),
    };
    let (mut hi, mut lo) = (vec![0f32; w * h], vec![0f32; w * h]);
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            let gx = (height[i + 1] - height[i - 1]) * size * depth * sign;
            let gy = (height[i + w] - height[i - w]) * size * depth * sign;
            let (nx, ny, nz) = (-gx, -gy, 1.0);
            let n = (nx * nx + ny * ny + nz * nz).sqrt();
            let lit = (nx * lx + ny * ly + nz * lz) / n - lz;
            if lit > 0.0 {
                hi[i] = (lit * 2.0).min(1.0) * region[i];
            } else {
                lo[i] = (-lit * 2.0).min(1.0) * region[i];
            }
        }
    }
    let part = |name, p: Vec<f32>, mode: &str, col: &str, op: &str, def: Rgb| EffectLayer {
        name,
        img: Image::new(w, h, d.obj(col).and_then(paint::color_of).unwrap_or(def)),
        alpha: to_mask(&p, w, h),
        blend: blend_code(d.enumerated(mode).unwrap_or("Nrml")),
        opacity: opacity(d, op),
        above: true,
        approximated: true,
    };
    vec![
        part("Bevel shadow", lo, "sdwM", "sdwC", "sdwO", [0, 0, 0]),
        part(
            "Bevel highlight",
            hi,
            "hglM",
            "hglC",
            "hglO",
            [255, 255, 255],
        ),
    ]
}

/// Our name of a blend mode code that a layer style can have, or `None`.
fn style_blend(code: &str) -> Option<&'static str> {
    Some(match short_code(code) {
        "Nrml" => "normal",
        "Mltp" => "multiply",
        "Scrn" => "screen",
        "Ovrl" => "overlay",
        "SftL" => "soft_light",
        "HrdL" => "hard_light",
        "CDdg" => "color_dodge",
        "CBrn" => "color_burn",
        "Drkn" => "darken",
        "Lghn" => "lighten",
        "Dfrn" => "difference",
        "Xclu" => "exclusion",
        "H   " => "hue",
        "Strt" => "saturation",
        "Clr " => "color",
        "Lmns" => "luminosity",
        "lLit" => "linear_light",
        "linearDodge" => "add",
        "lbrn" => "linear_burn",
        "dkCl" => "darker_color",
        "lgCl" => "lighter_color",
        "vLit" => "vivid_light",
        "pLit" => "pin_light",
        "hMix" => "hard_mix",
        "fdiv" => "divide",
        _ => return None,
    })
}

/// Every effect of a kind in the style, shown or not.
fn all_of<'a>(fx: &'a Descriptor, single: &str, multi: &str) -> Vec<&'a Descriptor> {
    let mut out = Vec::new();
    for key in [single, multi] {
        match fx.get(key) {
            Some(Value::Obj(d)) => out.push(d),
            Some(Value::List(l)) => out.extend(l.iter().filter_map(Value::as_obj)),
            _ => {}
        }
    }
    out
}

/// S-5: the layer style as Pixtorium's own editable styles, when every
/// effect in it is one (at most one of each kind, and drawn the same way);
/// `None` when any is not (a pattern or gradient overlay, a gradient or
/// pattern stroke, a glow of a gradient, two shadows...), and the style is
/// then drawn as layers (S-1). `light` is the file's global light, which
/// effects that use it get as their own angle.
pub fn editable(fx: &Descriptor, light: &Light) -> Option<Vec<crate::engine::styles::LayerStyle>> {
    use crate::engine::styles::{LayerStyle, StyleKind};
    use serde_json::json;
    if !fx.boolean("masterFXSwitch").unwrap_or(true) {
        return Some(Vec::new());
    }
    // Effects Pixtorium has no style for, when they are shown (files keep
    // every kind, most switched off).
    for (single, multi) in [
        ("patternFill", "patternFillMulti"),
        ("GrFl", "gradientFillMulti"),
    ] {
        if !effects(fx, single, multi).is_empty() {
            return None;
        }
    }
    let hex = |c: Rgb| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let color = |d: &Descriptor, def: Rgb| -> Option<String> {
        match d.obj("Clr ") {
            Some(c) => paint::color_of(c).map(hex),
            None => Some(hex(def)),
        }
    };
    let pct = |d: &Descriptor, key: &str| (opacity(d, key) * 100.0).round() as i64;
    let int = |d: &Descriptor, key: &str, def: f64| d.num(key).unwrap_or(def).round() as i64;
    let blend = |d: &Descriptor| style_blend(d.enumerated("Md  ").unwrap_or("Nrml"));
    // The angle an effect is lit from: its own, or the file's.
    let angle = |d: &Descriptor| -> i64 {
        if d.boolean("uglg").unwrap_or(true) {
            light.angle.round() as i64
        } else {
            int(d, "lagl", light.angle)
        }
    };
    let mut out = Vec::new();
    let mut one = |kind: StyleKind,
                   list: Vec<&Descriptor>,
                   make: &dyn Fn(&Descriptor) -> Option<serde_json::Value>|
     -> Option<()> {
        // Two shown of one kind cannot be one style. One switched off is left
        // out: files keep every kind, with its default settings, whether it
        // was ever used or not.
        let shown: Vec<&&Descriptor> = list
            .iter()
            .filter(|d| d.boolean("enab").unwrap_or(false))
            .collect();
        if shown.len() > 1 {
            return None;
        }
        if let Some(d) = shown.first().copied() {
            let mut s = LayerStyle::new(kind);
            s.enabled = d.boolean("enab").unwrap_or(false);
            if let serde_json::Value::Object(m) = make(d)? {
                s.params.extend(m);
            }
            out.push(s);
        }
        Some(())
    };
    let shadow = |d: &Descriptor| -> Option<serde_json::Value> {
        Some(json!({
            "color": color(d, [0, 0, 0])?, "blend": blend(d)?, "opacity": pct(d, "Opct"),
            "angle": angle(d), "distance": int(d, "Dstn", 5.0),
            "spread": int(d, "Ckmt", 0.0), "size": int(d, "blur", 5.0),
        }))
    };
    one(
        StyleKind::DropShadow,
        all_of(fx, "DrSh", "dropShadowMulti"),
        &shadow,
    )?;
    one(
        StyleKind::InnerShadow,
        all_of(fx, "IrSh", "innerShadowMulti"),
        &shadow,
    )?;
    let glow = |d: &Descriptor| -> Option<serde_json::Value> {
        // A glow of a gradient has no color of its own here.
        if d.get("Grad").is_some() && d.get("Clr ").is_none() {
            return None;
        }
        let centre = d.enumerated("glwS") == Some("SrcC");
        // Pixtorium's glows have Photoshop's default Range; another stays
        // drawn as layers.
        if d.num("Inpr").is_some_and(|r| (r - 50.0).abs() > 0.5) {
            return None;
        }
        Some(json!({
            "color": color(d, [255, 255, 190])?, "blend": blend(d)?, "opacity": pct(d, "Opct"),
            "spread": int(d, "Ckmt", 0.0), "size": int(d, "blur", 5.0),
            "source": if centre { "center" } else { "edge" },
        }))
    };
    one(
        StyleKind::OuterGlow,
        all_of(fx, "OrGl", "outerGlowMulti"),
        &glow,
    )?;
    one(
        StyleKind::InnerGlow,
        all_of(fx, "IrGl", "innerGlowMulti"),
        &glow,
    )?;
    one(
        StyleKind::ColorOverlay,
        all_of(fx, "SoFi", "solidFillMulti"),
        &|d| {
            Some(
                json!({"color": color(d, [255, 0, 0])?, "blend": blend(d)?, "opacity": pct(d, "Opct")}),
            )
        },
    )?;
    one(StyleKind::Satin, all_of(fx, "ChFX", "satinMulti"), &|d| {
        Some(json!({
            "color": color(d, [0, 0, 0])?, "blend": blend(d)?, "opacity": pct(d, "Opct"),
            "angle": int(d, "lagl", 19.0), "distance": int(d, "Dstn", 11.0),
            "size": int(d, "blur", 14.0), "invert": d.boolean("Invr").unwrap_or(true) as i64,
        }))
    })?;
    one(
        StyleKind::Bevel,
        all_of(fx, "ebbl", "bevelEmbossMulti"),
        &|d| {
            // The highlight screens and the shadow multiplies here.
            if short_code(d.enumerated("hglM").unwrap_or("Scrn")) != "Scrn"
                || short_code(d.enumerated("sdwM").unwrap_or("Mltp")) != "Mltp"
            {
                return None;
            }
            let style = match d.enumerated("bvlS").unwrap_or("InrB") {
                "InrB" => "inner_bevel",
                "OtrB" => "outer_bevel",
                "Embs" => "emboss",
                "PlEb" => "pillow_emboss",
                _ => return None,
            };
            let altitude = if d.boolean("uglg").unwrap_or(true) {
                light.altitude.round() as i64
            } else {
                int(d, "Lald", 30.0)
            };
            Some(json!({
                "style": style, "depth": int(d, "srgR", 100.0),
                "direction": if d.enumerated("bvlD") == Some("Out ") { "down" } else { "up" },
                "size": int(d, "blur", 5.0), "soften": int(d, "Sftn", 0.0),
                "angle": angle(d), "altitude": altitude,
                "highlight_color": d.obj("hglC").and_then(paint::color_of).map(hex).unwrap_or_else(|| "#ffffff".into()),
                "highlight_opacity": pct(d, "hglO"),
                "shadow_color": d.obj("sdwC").and_then(paint::color_of).map(hex).unwrap_or_else(|| "#000000".into()),
                "shadow_opacity": pct(d, "sdwO"),
            }))
        },
    )?;
    one(
        StyleKind::Stroke,
        all_of(fx, "FrFX", "frameFXMulti"),
        &|d| {
            // A stroke of a gradient or a pattern has no color of its own here.
            if !matches!(d.enumerated("PntT"), None | Some("SClr")) {
                return None;
            }
            let position = match d.enumerated("Styl") {
                Some("InsF") => "inside",
                Some("CtrF") => "center",
                _ => "outside",
            };
            Some(json!({
                "color": color(d, [255, 0, 0])?, "blend": blend(d)?, "opacity": pct(d, "Opct"),
                "size": int(d, "Sz  ", 3.0), "position": position,
            }))
        },
    )?;
    Some(crate::engine::styles::one_of_each(&out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::descriptor::read;
    use crate::formats::descriptor::tests::{boolean, desc, doub, enumerated, obj, rgb, unit};

    /// L-141: a soft shape's shadow spreads from its fringe: with a quarter
    /// spread a point the shape covers 1% of is solid, with 2% it is not.
    #[test]
    fn spread_grows_a_soft_shape_from_its_fringe() {
        let (w, h) = (80, 80);
        let a: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 - 40.0, (i / w) as f32 - 40.0);
                (-(x * x + y * y) / 200.0).exp()
            })
            .collect();
        // Covered about 1% 30 pixels from the middle.
        let at = 40 * w + 70;
        assert!((0.005..0.02).contains(&a[at]), "{}", a[at]);
        let quarter = spread_blur(&a, w, h, 12.0, 0.25);
        assert!(quarter[at] > 0.9, "a quarter: {}", quarter[at]);
        let little = spread_blur(&a, w, h, 12.0, 0.02);
        assert!(little[at] < 0.2, "2%: {}", little[at]);
        // A hard shape grows as before: by the spread's part of the size.
        let (sq, sw, sh) = square();
        let g = spread_blur(&sq, sw, sh, 8.0, 0.5);
        assert_eq!(g, blur(&grow(&sq, sw, sh, 4.0), sw, sh, 2.0));
        assert!(g[20 * sw + 52] < 0.05);
    }

    fn square() -> (Vec<f32>, usize, usize) {
        let (w, h) = (60, 40);
        let mut a = vec![0f32; w * h];
        for y in 10..30 {
            for x in 20..40 {
                a[y * w + x] = 1.0;
            }
        }
        (a, w, h)
    }

    fn style(items: &[(&str, Vec<u8>)]) -> Descriptor {
        read(&desc("null", items)).unwrap()
    }

    /// #593: an outside stroke rings every pixel the layer covers at all: a
    /// layer fading to almost nothing is stroked past its faintest pixels,
    /// and under it, where its see-through fill shows the stroke.
    #[test]
    fn an_outside_stroke_rings_a_fading_layer() {
        let (w, h) = (50, 20);
        let mut a = vec![0f32; w * h];
        for y in 5..15 {
            for x in 10..30 {
                a[y * w + x] = 1.0 - (x - 10) as f32 / 20.0; // 1 down to 0.05
            }
        }
        let fx = style(&[(
            "FrFX",
            obj(desc(
                "FrFX",
                &[
                    ("enab", boolean(true)),
                    ("Styl", enumerated("FStl", "OutF")),
                    ("Sz  ", unit("#Pxl", 3.0)),
                    ("Clr ", rgb(0.0, 255.0, 0.0)),
                ],
            )),
        )]);
        let light = Light {
            angle: 120.0,
            altitude: 30.0,
        };
        let layers = render(&fx, &a, None, w, h, (10.0, 5.0, 30.0, 15.0), &light, &[]);
        let st = layers.iter().find(|l| l.name == "Stroke").unwrap();
        assert!(!st.above);
        assert_eq!(st.alpha.get(31, 10), 255, "past the faintest pixel");
        assert_eq!(st.alpha.get(25, 10), 255, "under the see-through fill");
        assert_eq!(st.alpha.get(36, 10), 0, "no further than its size");
    }

    /// A blur of an effect of size `s` reaches `s` pixels past the shape and
    /// no further, as Photoshop's does (#594: ours reached half again as far).
    #[test]
    fn a_blur_reaches_as_far_as_the_size() {
        let (a, w, h) = square();
        let b = blur(&a, w, h, 10.0 / 2.0);
        let at = |x: usize| b[20 * w + x];
        assert!(at(40 + 8) > 0.005, "inside the size: {}", at(48));
        assert_eq!(at(40 + 11), 0.0, "past it");
        assert!((at(39) - 0.5).abs() < 0.15, "half at the edge: {}", at(39));
    }

    /// A glow's Range spans that part of its blur: at Photoshop's default
    /// 50 % the glow is twice as strong as the blurred coverage, at most 1.
    #[test]
    fn a_glow_s_range_scales_it() {
        let d = Descriptor::default();
        assert_eq!(in_range(vec![0.1, 0.3, 0.8], &d), vec![0.2, 0.6, 1.0]);
        let full = Descriptor {
            items: vec![("Inpr".into(), Value::Unit("#Prc".into(), 100.0))],
            ..Default::default()
        };
        assert_eq!(in_range(vec![0.1, 0.8], &full), vec![0.1, 0.8]);
    }

    #[test]
    fn distances_grow_and_shrink() {
        let (a, w, h) = square();
        let g = grow(&a, w, h, 3.0);
        assert_eq!(
            (g[20 * w + 17], g[20 * w + 16]),
            (1.0, 0.0),
            "three pixels out"
        );
        let s = shrink(&a, w, h, 3.0);
        assert_eq!((s[20 * w + 22], s[20 * w + 24]), (0.0, 1.0));
    }

    #[test]
    fn drop_shadow_falls_away_from_the_light_and_stroke_rings_the_shape() {
        let (a, w, h) = square();
        let light = Light {
            angle: 90.0,
            altitude: 30.0,
        };
        let fx = style(&[
            ("masterFXSwitch", boolean(true)),
            (
                "DrSh",
                obj(desc(
                    "DrSh",
                    &[
                        ("enab", boolean(true)),
                        ("Md  ", enumerated("BlnM", "Mltp")),
                        ("Clr ", rgb(0.0, 0.0, 0.0)),
                        ("Opct", unit("#Prc", 75.0)),
                        ("uglg", boolean(true)),
                        ("Dstn", unit("#Pxl", 6.0)),
                        ("blur", unit("#Pxl", 0.0)),
                    ],
                )),
            ),
            (
                "FrFX",
                obj(desc(
                    "FrFX",
                    &[
                        ("enab", boolean(true)),
                        ("Styl", enumerated("FStl", "OutF")),
                        ("PntT", enumerated("FrFl", "SClr")),
                        ("Sz  ", unit("#Pxl", 2.0)),
                        ("Clr ", rgb(255.0, 0.0, 0.0)),
                    ],
                )),
            ),
            ("SoFi", obj(desc("SoFi", &[("enab", boolean(false))]))),
        ]);
        let layers = render(&fx, &a, None, w, h, (20.0, 10.0, 40.0, 30.0), &light, &[]);
        let names: Vec<_> = layers.iter().map(|l| l.name).collect();
        assert_eq!(
            names,
            ["Drop shadow", "Stroke"],
            "disabled effects add nothing"
        );
        let sh = &layers[0];
        assert_eq!(
            (sh.blend, sh.above, sh.opacity),
            (BlendMode::Multiply, false, 0.75)
        );
        // Light from above: the shadow falls 6 pixels down.
        assert_eq!(sh.alpha.get(30, 33), 255);
        assert_eq!(sh.alpha.get(30, 7), 0);
        let st = &layers[1];
        assert_eq!(
            (
                st.alpha.get(18, 20),
                st.alpha.get(25, 20),
                st.alpha.get(15, 20)
            ),
            (255, 0, 0),
            "around the shape, not under its opaque pixels"
        );
        assert!(!st.above, "an outside stroke lies under the layer");
        assert_eq!(st.img.get(18, 20), [255, 0, 0]);
        // Switched off as a whole: nothing.
        let off = style(&[
            ("masterFXSwitch", boolean(false)),
            ("SoFi", obj(desc("SoFi", &[("enab", boolean(true))]))),
        ]);
        assert!(render(&off, &a, None, w, h, (0.0, 0.0, 60.0, 40.0), &light, &[]).is_empty());
        let _ = doub(0.0);
    }

    #[test]
    fn overlays_glows_and_bevel_stay_where_they_belong() {
        let (a, w, h) = square();
        let light = Light {
            angle: 120.0,
            altitude: 30.0,
        };
        let fx = style(&[
            (
                "SoFi",
                obj(desc(
                    "SoFi",
                    &[("enab", boolean(true)), ("Clr ", rgb(0.0, 255.0, 0.0))],
                )),
            ),
            (
                "OrGl",
                obj(desc(
                    "OrGl",
                    &[("enab", boolean(true)), ("blur", unit("#Pxl", 6.0))],
                )),
            ),
            (
                "IrGl",
                obj(desc(
                    "IrGl",
                    &[("enab", boolean(true)), ("blur", unit("#Pxl", 4.0))],
                )),
            ),
            (
                "ebbl",
                obj(desc(
                    "ebbl",
                    &[("enab", boolean(true)), ("blur", unit("#Pxl", 5.0))],
                )),
            ),
        ]);
        let layers = render(&fx, &a, None, w, h, (20.0, 10.0, 40.0, 30.0), &light, &[]);
        let by = |n: &str| layers.iter().find(|l| l.name == n).unwrap();
        let ov = by("Color overlay");
        assert_eq!((ov.alpha.get(30, 20), ov.alpha.get(10, 20)), (255, 0));
        let og = by("Outer glow");
        assert!(!og.above && og.alpha.get(17, 20) > 0 && og.alpha.get(2, 2) == 0);
        let ig = by("Inner glow");
        assert!(
            ig.alpha.get(20, 20) > ig.alpha.get(30, 20),
            "brightest at the edge"
        );
        assert_eq!(ig.alpha.get(10, 20), 0, "only inside");
        // Light from the upper left: the bevel's highlight on that side.
        let (hi, lo) = (by("Bevel highlight"), by("Bevel shadow"));
        assert!(hi.alpha.get(21, 11) > lo.alpha.get(21, 11));
        assert!(lo.alpha.get(38, 28) > hi.alpha.get(38, 28));
        assert!(hi.approximated);
    }
    /// A descriptor from (key, value) pairs.
    fn dsc(items: Vec<(&str, Value)>) -> Descriptor {
        Descriptor {
            class: String::new(),
            items: items.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        }
    }

    fn color_value(r: f64, g: f64, b: f64) -> Value {
        Value::Obj(dsc(vec![
            ("Rd  ", Value::Num(r)),
            ("Grn ", Value::Num(g)),
            ("Bl  ", Value::Num(b)),
        ]))
    }

    fn shadow(enabled: bool, mode: &str) -> Value {
        Value::Obj(dsc(vec![
            ("enab", Value::Bool(enabled)),
            ("Md  ", Value::Enum("BlnM".into(), mode.into())),
            ("Clr ", color_value(10.0, 20.0, 30.0)),
            ("Opct", Value::Unit("#Prc".into(), 60.0)),
            ("uglg", Value::Bool(true)),
            ("Dstn", Value::Unit("#Pxl".into(), 7.0)),
            ("blur", Value::Unit("#Pxl".into(), 3.0)),
        ]))
    }

    const LIGHT: Light = Light {
        angle: 135.0,
        altitude: 40.0,
    };

    /// S-5: a style of effects Pixtorium has becomes its styles: the file's
    /// global light gives the angle, a switched-off effect is left out, and
    /// a blend mode named the newer way ("multiply") is read.
    #[test]
    fn a_style_becomes_editable_styles() {
        use crate::engine::styles::StyleKind;
        let fx = dsc(vec![
            ("masterFXSwitch", Value::Bool(true)),
            ("DrSh", shadow(true, "multiply")),
            ("IrSh", shadow(false, "Mltp")),
            ("GrFl", Value::Obj(dsc(vec![("enab", Value::Bool(false))]))),
        ]);
        let styles = editable(&fx, &LIGHT).expect("editable");
        assert_eq!(styles.len(), 1, "the inner shadow is off and left out");
        let s = &styles[0];
        assert_eq!(s.kind, StyleKind::DropShadow);
        assert_eq!(s.params["color"], "#0a141e");
        assert_eq!(s.params["blend"], "multiply");
        assert_eq!(s.params["opacity"], 60);
        assert_eq!(s.params["angle"], 135, "the global light");
        assert_eq!(s.params["distance"], 7);
        assert_eq!(s.params["size"], 3);
        // Effects all off: no styles; the master switch off: none either.
        let off = dsc(vec![("DrSh", shadow(false, "Mltp"))]);
        assert_eq!(editable(&off, &LIGHT).map(|v| v.len()), Some(0));
        let master = dsc(vec![
            ("masterFXSwitch", Value::Bool(false)),
            ("DrSh", shadow(true, "Mltp")),
        ]);
        assert_eq!(editable(&master, &LIGHT).map(|v| v.len()), Some(0));
    }

    /// What cannot be one of Pixtorium's styles keeps the style drawn as
    /// layers: a shown gradient or pattern overlay, two shown shadows, a
    /// blend mode the styles do not have, a stroke of a gradient.
    #[test]
    fn what_has_no_style_is_drawn_as_layers() {
        let shown = |k: &'static str| (k, Value::Obj(dsc(vec![("enab", Value::Bool(true))])));
        assert!(editable(&dsc(vec![shown("GrFl")]), &LIGHT).is_none());
        assert!(editable(&dsc(vec![shown("patternFill")]), &LIGHT).is_none());
        let two = dsc(vec![(
            "dropShadowMulti",
            Value::List(vec![shadow(true, "Mltp"), shadow(true, "Mltp")]),
        )]);
        assert!(editable(&two, &LIGHT).is_none());
        assert!(editable(&dsc(vec![("DrSh", shadow(true, "dissolve"))]), &LIGHT).is_none());
        let stroke = dsc(vec![(
            "FrFX",
            Value::Obj(dsc(vec![
                ("enab", Value::Bool(true)),
                ("PntT", Value::Enum("FrFl".into(), "GrFl".into())),
            ])),
        )]);
        assert!(editable(&stroke, &LIGHT).is_none());
    }

    /// Blend modes named the newer way are read as the codes are.
    #[test]
    fn blend_modes_are_read_by_either_name() {
        for (long, code) in [
            ("screen", "Scrn"),
            ("softLight", "SftL"),
            ("multiply", "Mltp"),
            ("linearLight", "lLit"),
        ] {
            assert_eq!(blend_code(long), blend_code(code), "{long}");
        }
        assert_eq!(blend_code("screen"), BlendMode::Screen);
        assert_eq!(blend_code("linearLight"), BlendMode::LinearLight);
    }
}
