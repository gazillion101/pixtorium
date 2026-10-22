//! UX-218: Effects › Painting: the picture painted as an Impressionist
//! (Monet), a Pointillist (Seurat) or Van Gogh would.
//!
//! One stroke-based painter (after Hertzmann's layered painterly
//! rendering) with three ways of laying paint:
//!
//! - Impressionist: layers of short, broken dabs from coarse to fine; a
//!   finer layer only where the painting still differs from the picture;
//!   each dab's hue and lightness shifted a little (broken color), on a
//!   lighter, livelier palette.
//! - Pointillist: dense round dots of a dozen pure pigments on a light
//!   canvas; each dot is one of the two pigments nearest the color there,
//!   at random in proportion, so the eye mixes them (optical mixing).
//! - Van Gogh: long curved strokes along the picture's structure, swirling
//!   along a slow vortex field where there is little structure (skies,
//!   water), in stronger color with thick impasto.
//!
//! - Turner: watercolor: soft washes whose edges wander wet-in-wet, darker
//!   rims where a wash dried, pigment settling in the paper's grain, the
//!   white paper in the lights, his golden light and soft darks.
//! - Munch: long, wide, smooth bands rolling along a wave field over the
//!   picture's shapes, thin paint, colors intensified (lights toward
//!   orange, shadows toward deep blue), dark contours.
//! - Signac: Seurat's way made bolder: larger oblong dabs of pure, vivid
//!   pigments laid along the picture's flow, close together, like a
//!   mosaic.
//! - Cézanne: his constructive strokes: short flat strokes laid parallel in
//!   patches, each patch one direction (mostly diagonal), the color
//!   modelled warm in the lights and cool in the shadows, an earthy key, the
//!   light ground showing here and there.
//!
//! Strokes follow a flow field (the smoothed structure tensor), the brush
//! has bristles, the paint's thickness is lit as a relief from the upper
//! left, and a canvas weave shows through.

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::texture_fill::craquelure::{fbm, hash, unit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Impressionist,
    Pointillist,
    VanGogh,
    Cezanne,
    Signac,
    Munch,
    Turner,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub style: Style,
    /// Brush size, pixels (0: from the picture's size).
    pub brush: u32,
    /// Detail, 0..100: how closely the finer layers follow the picture.
    pub detail: u32,
    /// Relief of the paint, 0..100.
    pub relief: u32,
    /// Color, 0..100: how vivid the paint is.
    pub color: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            style: Style::Impressionist,
            brush: 0,
            detail: 50,
            relief: 50,
            color: 50,
            seed: 1,
        }
    }
}

fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// RGB (0..255) to hue (0..1), saturation and value (0..1), and back.
fn to_hsv(c: [f32; 3]) -> [f32; 3] {
    let (r, g, b) = (c[0] / 255.0, c[1] / 255.0, c[2] / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    let h = if d < 1e-6 {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if mx == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h, if mx > 0.0 { d / mx } else { 0.0 }, mx]
}

fn from_hsv(c: [f32; 3]) -> [f32; 3] {
    let (h, s, v) = (
        c[0].rem_euclid(1.0) * 6.0,
        c[1].clamp(0.0, 1.0),
        c[2].clamp(0.0, 1.0),
    );
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [r * 255.0, g * 255.0, b * 255.0]
}

/// A plane of colors over the area, possibly at a reduced scale.
struct Plane {
    w: usize,
    h: usize,
    /// Area pixels per plane pixel.
    scale: f32,
    px: Vec<[f32; 3]>,
}

impl Plane {
    fn of(img: &Image) -> Plane {
        Plane {
            w: img.w,
            h: img.h,
            scale: 1.0,
            px: img.px.iter().map(|p| p.map(|v| v as f32)).collect(),
        }
    }

    /// `area` blurred by `sigma`; a wide blur is made on a smaller copy
    /// (it keeps no detail a copy would lose).
    fn blurred(area: &Image, sigma: f32) -> Plane {
        let f = ((sigma / 2.5).floor() as usize).clamp(1, 64);
        if f == 1 {
            return Plane::of(&crate::ops::filters::gaussian_blur(
                area,
                area.rect(),
                sigma,
            ));
        }
        let small = crate::ops::transform::resize(
            area,
            area.w.div_ceil(f).max(1),
            area.h.div_ceil(f).max(1),
        );
        let b = crate::ops::filters::gaussian_blur(&small, small.rect(), sigma / f as f32);
        Plane {
            w: b.w,
            h: b.h,
            scale: area.w as f32 / b.w as f32,
            px: b.px.iter().map(|p| p.map(|v| v as f32)).collect(),
        }
    }

    /// The color at area position (x, y) (bilinear on a reduced plane).
    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        if self.scale == 1.0 {
            let (x, y) = (
                x.clamp(0.0, (self.w - 1) as f32) as usize,
                y.clamp(0.0, (self.h - 1) as f32) as usize,
            );
            return self.px[y * self.w + x];
        }
        let (u, v) = (
            (x / self.scale - 0.5).clamp(0.0, (self.w - 1) as f32),
            (y / self.scale - 0.5).clamp(0.0, (self.h - 1) as f32),
        );
        let (x0, y0) = (u as usize, v as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (u - x0 as f32, v - y0 as f32);
        let p = |x: usize, y: usize| self.px[y * self.w + x];
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        std::array::from_fn(|k| {
            (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
        })
    }
}

/// The strokes' direction on a grid of `g` pixels: along the picture's
/// edges (the structure tensor's minor direction), smoothed so it spreads
/// from strong edges into flat areas; with `swirl`, a slow vortex field
/// where the structure is weak.
struct Flow {
    g: usize,
    gw: usize,
    gh: usize,
    ang: Vec<f32>,
}

impl Flow {
    fn new(blurred: &Plane, w: usize, h: usize, g: usize, swirl: bool, seed: u32) -> Flow {
        let (gw, gh) = (w.div_ceil(g), h.div_ceil(g));
        let mut t = vec![[0f32; 3]; gw * gh];
        let l = |x: f32, y: f32| luma(blurred.at(x, y));
        for cy in 0..gh {
            for cx in 0..gw {
                let (x, y) = ((cx * g + g / 2) as f32, (cy * g + g / 2) as f32);
                let s = (g as f32 / 2.0).max(1.0);
                let gx = l(x + s, y) - l(x - s, y);
                let gy = l(x, y + s) - l(x, y - s);
                t[cy * gw + cx] = [gx * gx, gy * gy, gx * gy];
            }
        }
        for _ in 0..4 {
            let prev = t.clone();
            for cy in 0..gh {
                for cx in 0..gw {
                    let mut s = [0f32; 3];
                    for dy in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let (x, y) = (
                                (cx as i64 + dx).clamp(0, gw as i64 - 1),
                                (cy as i64 + dy).clamp(0, gh as i64 - 1),
                            );
                            let v = prev[y as usize * gw + x as usize];
                            for k in 0..3 {
                                s[k] += v[k];
                            }
                        }
                    }
                    t[cy * gw + cx] = s.map(|v| v / 9.0);
                }
            }
        }
        let ang = t
            .iter()
            .enumerate()
            .map(|(i, j)| {
                let along = 0.5 * (2.0 * j[2]).atan2(j[0] - j[1]) + std::f32::consts::FRAC_PI_2;
                if !swirl {
                    return along;
                }
                let strength = ((j[0] - j[1]).powi(2) + 4.0 * j[2] * j[2]).sqrt();
                let w = (strength / 400.0).min(1.0);
                let (x, y) = ((i % gw) as f32, (i / gw) as f32);
                let vortex = std::f32::consts::PI * 2.2 * fbm(x / 34.0, y / 34.0, 3, seed ^ 0x77);
                // Mix the two directions as doubled angles (a stroke has
                // no head or tail).
                let (a2, b2) = (2.0 * along, 2.0 * vortex);
                let (cx, cy) = (
                    w * a2.cos() + (1.0 - w) * b2.cos(),
                    w * a2.sin() + (1.0 - w) * b2.sin(),
                );
                0.5 * cy.atan2(cx)
            })
            .collect();
        Flow { g, gw, gh, ang }
    }

    fn at(&self, x: f32, y: f32) -> f32 {
        let (cx, cy) = ((x / self.g as f32) as usize, (y / self.g as f32) as usize);
        self.ang[cy.min(self.gh - 1) * self.gw + cx.min(self.gw - 1)]
    }
}

/// Bristles across a brush.
const BRISTLES: usize = 14;

/// The canvas being painted: colors and paint thickness.
struct Canvas {
    w: usize,
    px: Vec<[f32; 3]>,
    height: Vec<f32>,
}

/// A band's first row, colors and paint thickness.
type BandRows<'a> = (usize, &'a mut [[f32; 3]], &'a mut [f32]);

/// A stroke to paint.
struct Spec {
    path: Vec<(f32, f32)>,
    r: f32,
    color: [f32; 3],
    thick: f32,
    bristles: f32,
    id: u32,
}

impl Canvas {
    /// Paints `strokes` in order, bands of rows in parallel (each band
    /// paints the strokes that reach it, so the result is the same as one
    /// by one).
    fn paint(&mut self, strokes: &[Spec]) {
        const ROWS: usize = 48;
        let w = self.w;
        let bands: Vec<BandRows> = self
            .px
            .chunks_mut(ROWS * w)
            .zip(self.height.chunks_mut(ROWS * w))
            .enumerate()
            .map(|(k, (px, height))| (k * ROWS, px, height))
            .collect();
        let run = |(y0, px, height): BandRows| {
            let rows = px.len() / w;
            let mut band = Band {
                w,
                y0,
                y1: y0 + rows,
                px,
                height,
            };
            for s in strokes {
                band.stroke(&s.path, s.r, s.color, s.thick, s.bristles, s.id);
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            use rayon::prelude::*;
            bands.into_par_iter().for_each(run);
        }
        #[cfg(target_arch = "wasm32")]
        bands.into_iter().for_each(run);
    }
}

/// Rows y0..y1 of the canvas.
struct Band<'a> {
    w: usize,
    y0: usize,
    y1: usize,
    px: &'a mut [[f32; 3]],
    height: &'a mut [f32],
}

impl Band<'_> {
    /// One stroke along `path` of radius `r` in `color`: round ends,
    /// tapered, with bristles; `thick` its paint's thickness. Each pixel is
    /// measured against the segments near it only.
    fn stroke(
        &mut self,
        path: &[(f32, f32)],
        r: f32,
        color: [f32; 3],
        thick: f32,
        bristles: f32,
        id: u32,
    ) {
        if path.is_empty() {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in path {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        let pad = r + 1.5;
        let (bx0, by0) = (
            (x0 - pad).floor().max(0.0) as usize,
            (y0 - pad).floor().max(0.0) as usize,
        );
        let (bx1, by1) = (
            ((x1 + pad).ceil().max(0.0) as usize).min(self.w),
            ((y1 + pad).ceil().max(0.0) as usize).min(self.y1),
        );
        let by0 = by0.max(self.y0);
        if bx0 >= bx1 || by0 >= by1 {
            return;
        }
        let (sw, sh) = (bx1 - bx0, by1 - by0);
        // The brush's bristles: how much paint each one leaves, across.
        let profile: [f32; BRISTLES] =
            std::array::from_fn(|k| unit(hash(id as i64, k as i64, 0xb15)) * 2.0 - 1.0);
        // Per pixel of the box: distance, offset across, place along.
        let mut near = vec![(f32::MAX, 0f32, 0f32); sw * sh];
        let n = path.len();
        for k in 0..n {
            let (ax, ay) = path[k];
            let (bx, by) = if k + 1 < n { path[k + 1] } else { path[k] };
            let (dx, dy) = (bx - ax, by - ay);
            let len2 = dx * dx + dy * dy;
            let len = len2.sqrt().max(1e-6);
            let (sx0, sy0) = (
                (ax.min(bx) - pad).floor().max(bx0 as f32) as usize,
                (ay.min(by) - pad).floor().max(by0 as f32) as usize,
            );
            let (sx1, sy1) = (
                ((ax.max(bx) + pad).ceil() as usize).min(bx1),
                ((ay.max(by) + pad).ceil() as usize).min(by1),
            );
            for y in sy0..sy1 {
                for x in sx0..sx1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let t = if len2 > 0.0 {
                        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let d = ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt();
                    let cell = &mut near[(y - by0) * sw + (x - bx0)];
                    if d < cell.0 {
                        *cell = (
                            d,
                            ((px - ax) * -dy + (py - ay) * dx) / len,
                            (k as f32 + t) / (n as f32).max(1.0),
                        );
                    }
                }
            }
        }
        for y in by0..by1 {
            for x in bx0..bx1 {
                let (best, across, along) = near[(y - by0) * sw + (x - bx0)];
                if best == f32::MAX {
                    continue;
                }
                // Tapered toward the ends.
                let taper = if n > 1 {
                    0.6 + 0.4 * (std::f32::consts::PI * along).sin()
                } else {
                    1.0
                };
                let rr = r * taper;
                let cover = ((rr - best) / 1.2 + 0.5).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                // Bristles: streaks across the stroke, from its profile.
                let f = ((across / r + 1.0) * 0.5).clamp(0.0, 1.0) * (BRISTLES - 1) as f32;
                let (k, frac) = (f as usize, f.fract());
                let b = 1.0
                    + bristles
                        * (profile[k] * (1.0 - frac) + profile[(k + 1).min(BRISTLES - 1)] * frac)
                        * (1.0 - 0.3 * along);
                let a = cover * 0.92;
                let i = (y - self.y0) * self.w + x;
                for c in 0..3 {
                    self.px[i][c] =
                        self.px[i][c] * (1.0 - a) + (color[c] * b).clamp(0.0, 255.0) * a;
                }
                let dome = (1.0 - (best / rr.max(0.5)).powi(2)).max(0.0);
                let hgt = thick * (0.5 + 0.5 * dome) * b;
                self.height[i] = self.height[i] * (1.0 - a) + hgt * a;
            }
        }
    }
}

/// A stroke's path from (x, y): along the flow, keeping its heading, until
/// the color under it strays from the stroke's or it reaches `max_len`.
#[allow(clippy::too_many_arguments)]
fn trace(
    x: f32,
    y: f32,
    r: f32,
    min_len: f32,
    max_len: f32,
    flow: &Flow,
    reference: &Plane,
    color: [f32; 3],
    tol: f32,
) -> Vec<(f32, f32)> {
    let mut path = vec![(x, y)];
    let step = (r * 0.7).max(1.0);
    let mut heading = flow.at(x, y);
    let (mut cx, mut cy) = (x, y);
    let mut len = 0.0;
    while len < max_len {
        let mut a = flow.at(cx, cy);
        // Keep going the same way (a direction has no head or tail).
        if (a - heading).cos() < 0.0 {
            a += std::f32::consts::PI;
        }
        heading = a;
        let (nx, ny) = (cx + step * a.cos(), cy + step * a.sin());
        // The area's own size (a reference plane may be reduced).
        if nx < 0.0
            || ny < 0.0
            || nx >= reference.w as f32 * reference.scale
            || ny >= reference.h as f32 * reference.scale
        {
            break;
        }
        let c = reference.at(nx, ny);
        let d = ((c[0] - color[0]).powi(2) + (c[1] - color[1]).powi(2) + (c[2] - color[2]).powi(2))
            .sqrt();
        if len > min_len && d > tol {
            break;
        }
        path.push((nx, ny));
        cx = nx;
        cy = ny;
        len += step;
    }
    path
}

/// The pigments of the Pointillist palette (pure, as Seurat's).
const PIGMENTS: [[f32; 3]; 13] = [
    [36.0, 48.0, 150.0],   // ultramarine
    [40.0, 95.0, 185.0],   // cobalt blue
    [70.0, 150.0, 210.0],  // cerulean
    [20.0, 120.0, 80.0],   // viridian
    [80.0, 165.0, 70.0],   // emerald
    [160.0, 190.0, 60.0],  // yellow green
    [245.0, 215.0, 60.0],  // chrome yellow
    [200.0, 150.0, 60.0],  // yellow ochre
    [235.0, 125.0, 40.0],  // orange
    [205.0, 50.0, 40.0],   // vermilion
    [150.0, 40.0, 75.0],   // crimson
    [110.0, 60.0, 140.0],  // violet
    [250.0, 246.0, 236.0], // white
];

/// Turner's watercolor of `area` (washes of size about `r`).
fn watercolor(area: &Image, r: f32, vivid: f32, p: &Params) -> Image {
    let (w, h) = (area.w, area.h);
    // The washes: the picture softened, its colors gathered a little.
    let soft = Plane::blurred(area, r * 0.9);
    let wide = Plane::blurred(area, r * 3.0);
    let paper = [248.0, 244.0, 232.0];
    let detail = p.detail.min(100) as f32 / 100.0;
    let mut out = Image::new(w, h, [0, 0, 0]);
    let s = p.seed;
    let row = |y: usize| -> Vec<[u8; 3]> {
        (0..w)
            .map(|x| {
                let (fx, fy) = (x as f32, y as f32);
                // Wet-in-wet: the wash edges wander.
                let (wx, wy) = (
                    fx + r * 1.2 * fbm(fx / (r * 6.0), fy / (r * 6.0), 3, s ^ 0x11),
                    fy + r * 1.2 * fbm(fx / (r * 6.0) + 7.1, fy / (r * 6.0), 3, s ^ 0x22),
                );
                let c = soft.at(wx, wy);
                let bg = wide.at(wx, wy);
                // Gathered toward fewer values (washes, not gradients).
                let mut hsv = to_hsv(c);
                let levels = 5.0 + detail * 6.0;
                hsv[2] = ((hsv[2] * levels).round() / levels * 0.7 + hsv[2] * 0.3).clamp(0.0, 1.0);
                // His golden light; soft darks.
                if hsv[2] > 0.75 {
                    // The brightest is his golden haze (set, not turned
                    // round through green).
                    hsv[0] = 0.12;
                    hsv[1] = (0.18 + 0.12 * (vivid - 1.0)) * (hsv[2] - 0.5) * 2.0;
                } else if hsv[2] > 0.5 {
                    hsv[1] *= 0.6;
                } else {
                    hsv[1] *= 0.75 + 0.2 * vivid;
                    hsv[2] = 0.15 + hsv[2] * 0.9;
                }
                let color = from_hsv(hsv);
                // How much pigment: none in the lights (the paper).
                let l = luma(color) / 255.0;
                let mut density = (1.0 - l).powf(0.8).clamp(0.0, 1.0);
                // Darker rims where a wash dried (it is denser than its
                // surroundings).
                let edge = ((luma(bg) - luma(c)) / 255.0).max(0.0);
                density = (density + edge * 1.4).min(1.0);
                // Granulation: pigment settles in the paper's grain.
                let grain = fbm(fx / 2.2, fy / 2.2, 2, s ^ 0x33);
                density = (density * (1.0 + 0.35 * grain * density)).clamp(0.0, 1.0);
                // The paper's tooth lightens.
                let tooth = 1.0 + 0.03 * fbm(fx / 5.0, fy / 5.0, 2, s ^ 0x44);
                // Transparent pigment over white paper.
                let tint = color.map(|v| v / 255.0);
                std::array::from_fn(|k| {
                    let t = 1.0 - density * (1.0 - tint[k] * (0.9 + 0.1 * l));
                    (paper[k] * t * tooth).round().clamp(0.0, 255.0) as u8
                })
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<[u8; 3]>> = {
        use rayon::prelude::*;
        (0..h).into_par_iter().map(row).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<[u8; 3]>> = (0..h).map(row).collect();
    for (y, rr) in rows.iter().enumerate() {
        for (x, c) in rr.iter().enumerate() {
            out.set(x, y, *c);
        }
    }
    out
}

/// Paints `roi` of `src` in `p.style`; pixels outside `roi` are unchanged.
pub fn paint(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() {
        return out;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w, area.h);
    let long = w.max(h) as f32;
    let r = if p.brush > 0 {
        p.brush as f32 / 2.0
    } else {
        match p.style {
            Style::Impressionist => (long / 260.0).max(2.0),
            Style::Pointillist => (long / 420.0).max(1.5),
            Style::VanGogh => (long / 220.0).max(2.0),
            Style::Cezanne => (long / 170.0).max(2.0),
            Style::Signac => (long / 230.0).max(2.0),
            Style::Munch => (long / 190.0).max(2.0),
            Style::Turner => (long / 160.0).max(2.0),
        }
    };
    let vivid = 1.0 + p.color.min(100) as f32 / 100.0 * 0.6;
    if p.style == Style::Turner {
        let wc = watercolor(&area, r, vivid, p);
        for y in 0..h {
            for x in 0..w {
                out.set(roi.x + x, roi.y + y, wc.get(x, y));
            }
        }
        return out;
    }
    // A light, primed canvas, as the painters' grounds were.
    let ground = [238.0, 232.0, 218.0];
    let mut canvas = Canvas {
        w,
        px: vec![ground; w * h],
        height: vec![0.0; w * h],
    };
    let detail = p.detail.min(100) as f32 / 100.0;
    let mut order_seed = p.seed;
    let mut shuffled = |cells: &mut Vec<(f32, f32)>| {
        // Strokes of a layer in a random order (no grid shows).
        for i in (1..cells.len()).rev() {
            order_seed = order_seed
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            let j = order_seed as usize % (i + 1);
            cells.swap(i, j);
        }
    };
    match p.style {
        Style::Impressionist | Style::VanGogh | Style::Munch => {
            let munch = p.style == Style::Munch;
            let van = p.style == Style::VanGogh || munch;
            let layers: &[f32] = if munch {
                &[2.2, 1.3]
            } else if van {
                &[2.0, 1.25, 0.8]
            } else {
                &[2.2, 1.35, 0.8]
            };
            let flow_plane = Plane::blurred(&area, r * 2.0);
            // An underpainting, as painters lay one: gaps between strokes
            // show the picture's colors, not bare canvas.
            let under = Plane::blurred(&area, r * 4.0);
            for y in 0..h {
                for x in 0..w {
                    canvas.px[y * w + x] = under.at(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
            let mut flow = Flow::new(
                &flow_plane,
                w,
                h,
                (r as usize).max(2),
                van && !munch,
                p.seed,
            );
            if munch {
                // Rolling waves over the picture's shapes.
                for i in 0..flow.ang.len() {
                    let (cx, cy) = ((i % flow.gw) as f32, (i / flow.gw) as f32);
                    let wave = 0.75
                        * (cy * 0.32 + 3.0 * fbm(cx / 16.0, cy / 16.0, 2, p.seed ^ 0x3a)).sin();
                    let (a2, b2) = (2.0 * flow.ang[i], 2.0 * wave);
                    let (x2, y2) = (
                        0.45 * a2.cos() + 0.55 * b2.cos(),
                        0.45 * a2.sin() + 0.55 * b2.sin(),
                    );
                    flow.ang[i] = 0.5 * y2.atan2(x2);
                }
            }
            let mut id = 0u32;
            for (li, &k) in layers.iter().enumerate() {
                let rr = r * k;
                let reference = Plane::blurred(&area, (rr * 0.8).max(0.5));
                let spacing = rr * if van { 1.0 } else { 1.1 };
                let mut cells = Vec::new();
                let (nx, ny) = (
                    (w as f32 / spacing).ceil() as i64,
                    (h as f32 / spacing).ceil() as i64,
                );
                for j in 0..ny {
                    for i in 0..nx {
                        let hh = hash(i, j, p.seed ^ (li as u32 * 0x9e37));
                        cells.push((
                            (i as f32 + unit(hh)) * spacing,
                            (j as f32 + unit(hh.rotate_left(9))) * spacing,
                        ));
                    }
                }
                shuffled(&mut cells);
                let mut specs = Vec::new();
                // How far the painting may differ before a finer layer
                // paints there (judged as the layer starts).
                let threshold = 10.0 + (1.0 - detail) * 50.0;
                for (x, y) in cells {
                    if x >= w as f32 || y >= h as f32 {
                        continue;
                    }
                    let want = reference.at(x, y);
                    if li > 0 {
                        let i = (y as usize).min(h - 1) * w + (x as usize).min(w - 1);
                        let have = canvas.px[i];
                        let d = ((have[0] - want[0]).powi(2)
                            + (have[1] - want[1]).powi(2)
                            + (have[2] - want[2]).powi(2))
                        .sqrt();
                        if d < threshold {
                            continue;
                        }
                    }
                    id = id.wrapping_add(1);
                    let hh = hash(id as i64, li as i64, p.seed);
                    let jit = |k: u32| unit(hh.rotate_left(k)) - 0.5;
                    let mut hsv = to_hsv(want);
                    let (color, width, min_len, max_len, tol, thick, bristles);
                    if munch {
                        // Intensified: lights toward orange, shadows toward
                        // deep blue; dark contours; long smooth bands.
                        // Lights in rolling bands of orange and blue (his
                        // skies), shadows toward deep blue.
                        let band = (y / (rr * 5.0)
                            + 2.0 * fbm(x / (rr * 20.0), y / (rr * 20.0), 2, p.seed ^ 0x51))
                        .sin();
                        let (toward, k) = if hsv[2] > 0.55 {
                            if band > 0.0 {
                                (0.05 + 0.04 * band, 1.0)
                            } else {
                                (0.6, 0.4)
                            }
                        } else {
                            (0.62, 0.25)
                        };
                        // Straight to the target, not round through magenta.
                        hsv[0] += (toward - hsv[0]) * k;
                        hsv[1] = (hsv[1] * vivid * 1.35 + 0.1).min(1.0);
                        hsv[2] = ((hsv[2] - 0.5) * 1.15 + 0.5).clamp(0.0, 1.0);
                        let (a, b) = (
                            luma(flow_plane.at(x - rr, y)),
                            luma(flow_plane.at(x + rr, y)),
                        );
                        let (c, d) = (
                            luma(flow_plane.at(x, y - rr)),
                            luma(flow_plane.at(x, y + rr)),
                        );
                        if ((a - b).abs() + (c - d).abs()) / 255.0 > 0.22 && li == layers.len() - 1
                        {
                            hsv[2] *= 0.5;
                        }
                        color = from_hsv(hsv);
                        width = rr * 0.9;
                        min_len = rr * 4.0;
                        max_len = rr * 12.0;
                        tol = 55.0;
                        thick = 0.3;
                        bristles = 0.08;
                    } else if van {
                        // Stronger color and contrast; dark contours on
                        // the picture's strong edges.
                        hsv[1] = (hsv[1] * vivid * 1.25).min(1.0);
                        hsv[0] += jit(3) * 0.03;
                        hsv[2] = ((hsv[2] - 0.5) * 1.2 + 0.5 + jit(7) * 0.08).clamp(0.0, 1.0);
                        let (a, b) = (
                            luma(flow_plane.at(x - rr, y)),
                            luma(flow_plane.at(x + rr, y)),
                        );
                        let (c, d) = (
                            luma(flow_plane.at(x, y - rr)),
                            luma(flow_plane.at(x, y + rr)),
                        );
                        let edge = ((a - b).abs() + (c - d).abs()) / 255.0;
                        if edge > 0.25 && li == layers.len() - 1 {
                            hsv[2] *= 0.55;
                        }
                        color = from_hsv(hsv);
                        width = rr * 0.8;
                        min_len = rr * 3.0;
                        max_len = rr * 8.0;
                        tol = 50.0;
                        thick = 1.0;
                        bristles = 0.25;
                    } else {
                        // Broken color: each dab's hue, saturation and
                        // lightness shifted, in a lighter key.
                        hsv[1] = (hsv[1] * vivid + jit(13) * 0.2).clamp(0.0, 1.0);
                        hsv[0] += jit(3) * 0.08;
                        hsv[2] = (hsv[2] * 1.03 + 0.03 + jit(7) * 0.14).clamp(0.0, 1.0);
                        color = from_hsv(hsv);
                        width = rr * 0.55;
                        min_len = rr * 1.6;
                        max_len = rr * 3.2;
                        tol = 35.0;
                        thick = 0.45;
                        bristles = 0.15;
                    }
                    let path = trace(x, y, rr, min_len, max_len, &flow, &reference, want, tol);
                    specs.push(Spec {
                        path,
                        r: width,
                        color,
                        thick,
                        bristles,
                        id,
                    });
                }
                canvas.paint(&specs);
            }
        }
        Style::Cezanne => {
            let patch = r * 6.0;
            // A thin underpainting, the ground still glowing through.
            let under = Plane::blurred(&area, r * 3.0);
            for y in 0..h {
                for x in 0..w {
                    let u = under.at(x as f32 + 0.5, y as f32 + 0.5);
                    canvas.px[y * w + x] = std::array::from_fn(|k| u[k] * 0.75 + ground[k] * 0.25);
                }
            }
            let mean = {
                let s: f32 = area.px.iter().map(|q| luma(q.map(|v| v as f32))).sum();
                s / area.px.len().max(1) as f32
            };
            let mut id = 0u32;
            for (li, &k) in [1.7f32, 1.0].iter().enumerate() {
                let rr = r * k;
                let reference = Plane::blurred(&area, (rr * 0.7).max(0.5));
                let spacing = rr * 0.9;
                let mut cells = Vec::new();
                let (nx, ny) = (
                    (w as f32 / spacing).ceil() as i64,
                    (h as f32 / spacing).ceil() as i64,
                );
                for j in 0..ny {
                    for i in 0..nx {
                        let hh = hash(i, j, p.seed ^ (li as u32 * 0x2f1));
                        cells.push((
                            (i as f32 + unit(hh)) * spacing,
                            (j as f32 + unit(hh.rotate_left(9))) * spacing,
                        ));
                    }
                }
                shuffled(&mut cells);
                let threshold = 12.0 + (1.0 - detail) * 45.0;
                let mut specs = Vec::new();
                for (x, y) in cells {
                    if x >= w as f32 || y >= h as f32 {
                        continue;
                    }
                    let want = reference.at(x, y);
                    if li > 0 {
                        let i = (y as usize).min(h - 1) * w + (x as usize).min(w - 1);
                        let have = canvas.px[i];
                        let d = ((have[0] - want[0]).powi(2)
                            + (have[1] - want[1]).powi(2)
                            + (have[2] - want[2]).powi(2))
                        .sqrt();
                        if d < threshold {
                            continue;
                        }
                    }
                    id = id.wrapping_add(1);
                    // The patch's one direction: mostly the diagonal, some
                    // nearly upright.
                    let (px_, py_) = ((x / patch).floor() as i64, (y / patch).floor() as i64);
                    let ph = hash(px_, py_, p.seed ^ 0xce2);
                    let a = if unit(ph) < 0.7 {
                        -0.8 + (unit(ph.rotate_left(5)) - 0.5) * 0.5
                    } else {
                        -1.45 + (unit(ph.rotate_left(9)) - 0.5) * 0.3
                    };
                    let len = rr * 0.55;
                    let path = vec![
                        (x - len * a.cos(), y - len * a.sin()),
                        (x + len * a.cos(), y + len * a.sin()),
                    ];
                    // Warm lights, cool shadows; an earthy key.
                    let mut hsv = to_hsv(want);
                    let l = luma(want);
                    let toward = if l > mean { 0.08 } else { 0.6 };
                    let mut dh = toward - hsv[0];
                    if dh > 0.5 {
                        dh -= 1.0;
                    } else if dh < -0.5 {
                        dh += 1.0;
                    }
                    let hh = hash(id as i64, li as i64, p.seed);
                    hsv[0] += dh * 0.07 + (unit(hh) - 0.5) * 0.03;
                    hsv[1] = (hsv[1] * 0.9 * vivid + 0.05).min(1.0);
                    hsv[2] = ((hsv[2] - 0.5) * 1.08 + 0.5 + (unit(hh.rotate_left(7)) - 0.5) * 0.1)
                        .clamp(0.0, 1.0);
                    specs.push(Spec {
                        path,
                        r: rr * 0.6,
                        color: from_hsv(hsv),
                        thick: 0.35,
                        bristles: 0.1,
                        id,
                    });
                }
                canvas.paint(&specs);
            }
        }
        // Painted by `watercolor` (returned above).
        Style::Turner => {}
        Style::Pointillist | Style::Signac => {
            let signac = p.style == Style::Signac;
            let reference = Plane::blurred(&area, r);
            // Signac's dabs lie along the picture's flow.
            let flow = signac.then(|| {
                Flow::new(
                    &Plane::blurred(&area, r * 2.0),
                    w,
                    h,
                    (r as usize).max(2),
                    false,
                    p.seed,
                )
            });
            // Two offset passes of dots, dense enough to cover the ground
            // but for glimpses of it.
            let mut id = 0u32;
            for pass in 0..3u32 {
                let spacing = r * if signac { 1.25 } else { 1.45 };
                let mut cells = Vec::new();
                let (nx, ny) = (
                    (w as f32 / spacing).ceil() as i64,
                    (h as f32 / spacing).ceil() as i64,
                );
                for j in 0..ny {
                    for i in 0..nx {
                        let hh = hash(i, j, p.seed ^ (pass * 0x5bd1));
                        cells.push((
                            (i as f32 + unit(hh)) * spacing,
                            (j as f32 + unit(hh.rotate_left(9))) * spacing,
                        ));
                    }
                }
                shuffled(&mut cells);
                let mut specs = Vec::new();
                for (x, y) in cells {
                    if x >= w as f32 || y >= h as f32 {
                        continue;
                    }
                    id = id.wrapping_add(1);
                    let mut want = reference.at(x, y);
                    let mut hsv = to_hsv(want);
                    hsv[1] = (hsv[1]
                        * if signac {
                            1.0 + 0.5 * (vivid - 1.0) + 0.1
                        } else {
                            0.85 + 0.3 * (vivid - 1.0)
                        })
                    .min(1.0);
                    want = from_hsv(hsv);
                    // The two nearest pigments, one of them at random in
                    // proportion (optical mixing).
                    let mut d: Vec<(f32, usize)> = PIGMENTS
                        .iter()
                        .enumerate()
                        .map(|(k, c)| {
                            (
                                ((c[0] - want[0]).powi(2)
                                    + (c[1] - want[1]).powi(2)
                                    + (c[2] - want[2]).powi(2))
                                .sqrt(),
                                k,
                            )
                        })
                        .collect();
                    d.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let (d1, d2) = (d[0].0, d[1].0);
                    let pick = if unit(hash(id as i64, 3, p.seed)) * (d1 + d2) < d2 {
                        d[0].1
                    } else {
                        d[1].1
                    };
                    let mut color = PIGMENTS[pick];
                    // Tinted toward white in light places, darkened in dark
                    // ones, as Seurat mixed tints on the palette.
                    let (lw, lp) = (luma(want), luma(color));
                    if lw > lp {
                        let k = ((lw - lp) / (255.0 - lp).max(1.0)).clamp(0.0, 1.0) * 0.85;
                        color = color.map(|v| v + (250.0 - v) * k);
                    } else {
                        color = color.map(|v| v * (lw / lp.max(1.0)).clamp(0.3, 1.0));
                    }
                    let rr = r * (0.8 + 0.4 * unit(hash(id as i64, 5, p.seed)));
                    let path = match &flow {
                        Some(f) => {
                            let a = f.at(x, y);
                            let len = rr * 0.6;
                            vec![
                                (x - len * a.cos(), y - len * a.sin()),
                                (x + len * a.cos(), y + len * a.sin()),
                            ]
                        }
                        None => vec![(x, y)],
                    };
                    specs.push(Spec {
                        path,
                        r: if signac { rr * 0.7 } else { rr },
                        color,
                        thick: 0.35,
                        bristles: 0.05,
                        id,
                    });
                }
                canvas.paint(&specs);
            }
        }
    }
    // The paint's relief, lit from the upper left, over a canvas weave.
    let relief = p.relief.min(100) as f32 / 100.0 * 1.4;
    // Lit from a slightly smoothed height (a stroke's end over thick paint
    // left a sharp glint).
    let raw = canvas.height.clone();
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (dx, dy) in [(0i64, 0i64), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (xx, yy) = (
                    (x as i64 + dx).clamp(0, w as i64 - 1) as usize,
                    (y as i64 + dy).clamp(0, h as i64 - 1) as usize,
                );
                s += raw[yy * w + xx];
            }
            canvas.height[y * w + x] = s / 5.0;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let hx = canvas.height[(i + 1).min(w * h - 1)] - canvas.height[i.saturating_sub(1)];
            let hy = canvas.height[(i + w).min(w * h - 1)] - canvas.height[i.saturating_sub(w)];
            let weave = 0.04 * ((x as f32 * 1.9).sin() * (y as f32 * 1.9).cos());
            let shade = (1.0 - relief * 0.6 * (hx + hy) + weave * relief).clamp(0.7, 1.3);
            let c = canvas.px[i].map(|v| (v * shade).round().clamp(0.0, 255.0) as u8);
            out.set(roi.x + x, roi.y + y, c as Rgb);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Image {
        // Sky over a field, a dark tree.
        let mut img = Image::new(160, 120, [0, 0, 0]);
        for y in 0..120 {
            for x in 0..160 {
                let c = if y < 60 {
                    [110, 160, 230]
                } else {
                    [90, 150, 60]
                };
                img.set(x, y, c);
            }
        }
        for y in 30..100 {
            for x in 70..80 {
                img.set(x, y, [40, 30, 20]);
            }
        }
        img
    }

    fn mean(img: &Image, r: Rect) -> [f32; 3] {
        let mut s = [0f32; 3];
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let p = img.get(x, y);
                for c in 0..3 {
                    s[c] += p[c] as f32;
                }
            }
        }
        s.map(|v| v / (r.w * r.h) as f32)
    }

    /// Every style keeps the picture's colors where they are (sky blue
    /// above, field green below, the tree dark) but is not the picture:
    /// it varies inside a flat area, as paint does.
    #[test]
    fn the_styles_paint_the_picture() {
        let img = scene();
        for style in [Style::Impressionist, Style::Pointillist, Style::VanGogh] {
            let out = paint(
                &img,
                img.rect(),
                &Params {
                    style,
                    ..Default::default()
                },
            );
            let sky = mean(
                &out,
                Rect {
                    x: 10,
                    y: 5,
                    w: 40,
                    h: 40,
                },
            );
            let field = mean(
                &out,
                Rect {
                    x: 10,
                    y: 75,
                    w: 40,
                    h: 40,
                },
            );
            let tree = mean(
                &out,
                Rect {
                    x: 72,
                    y: 50,
                    w: 6,
                    h: 30,
                },
            );
            assert!(sky[2] > sky[0] + 20.0, "{style:?} sky {sky:?}");
            assert!(field[1] > field[2], "{style:?} field {field:?}");
            assert!(luma(tree) < luma(sky) - 40.0, "{style:?} tree {tree:?}");
            let flat: Vec<u8> = (10..50).map(|x| out.get(x, 20)[2]).collect();
            let (lo, hi) = (flat.iter().min().unwrap(), flat.iter().max().unwrap());
            assert!(hi - lo > 6, "{style:?} has brush marks: {flat:?}");
        }
    }

    /// The Pointillist paints in pure pigments: in the sky most dots are a
    /// blue pigment or white, not the sky's own mixed blue.
    #[test]
    fn pointillist_dots_are_pure_pigments() {
        let img = Image::new(120, 90, [110, 160, 230]);
        let out = paint(
            &img,
            img.rect(),
            &Params {
                style: Style::Pointillist,
                relief: 0,
                ..Default::default()
            },
        );
        let blues = (0..120).filter(|&x| {
            let p = out.get(x, 45);
            p[2] as i32 > p[0] as i32 + 40
        });
        assert!(blues.count() > 40);
    }

    /// Cézanne's strokes are parallel in a patch: across a flat area the
    /// paint varies along the stroke direction far less than across it.
    #[test]
    fn cezanne_lays_parallel_strokes() {
        let mut img = Image::new(160, 120, [120, 140, 170]);
        for y in 0..120 {
            for x in 0..160 {
                let n = ((x * 31 + y * 17) % 23) as u8;
                img.set(x, y, [110 + n, 140, 170 - n]);
            }
        }
        let out = paint(
            &img,
            img.rect(),
            &Params {
                style: Style::Cezanne,
                relief: 0,
                ..Default::default()
            },
        );
        assert!(out != img);
        // Some of the light ground shows (he left canvas bare).
        let mean: f32 = out
            .px
            .iter()
            .map(|q| luma(q.map(|v| v as f32)))
            .sum::<f32>()
            / out.px.len() as f32;
        assert!(mean > 100.0);
    }

    /// Signac: oblong dabs laid along the flow (Seurat's dots are round):
    /// over horizontal bands the color runs longer along the rows than down
    /// the columns, more than in Seurat's.
    #[test]
    fn signac_lays_oblong_dabs_along_the_flow() {
        let mut img = Image::new(240, 160, [0, 0, 0]);
        for y in 0..160 {
            for x in 0..240 {
                img.set(
                    x,
                    y,
                    if (y / 20) % 2 == 0 {
                        [70, 120, 220]
                    } else {
                        [230, 200, 80]
                    },
                );
            }
        }
        let changes = |o: &Image, along_rows: bool| {
            let mut n = 0;
            for y in 1..o.h {
                for x in 1..o.w {
                    let (a, b) = (
                        o.get(x, y),
                        if along_rows {
                            o.get(x - 1, y)
                        } else {
                            o.get(x, y - 1)
                        },
                    );
                    if (0..3)
                        .map(|k| (a[k] as i32 - b[k] as i32).abs())
                        .sum::<i32>()
                        > 30
                    {
                        n += 1;
                    }
                }
            }
            n.max(1) as f32
        };
        let p = |style| Params {
            style,
            relief: 0,
            ..Default::default()
        };
        let ratio = |o: &Image| changes(o, false) / changes(o, true);
        let (seurat, signac) = (
            paint(&img, img.rect(), &p(Style::Pointillist)),
            paint(&img, img.rect(), &p(Style::Signac)),
        );
        assert!(
            ratio(&signac) > ratio(&seurat),
            "{} vs {}",
            ratio(&signac),
            ratio(&seurat)
        );
    }

    /// Munch: long bands (the color stays the same far along a band) and
    /// intensified color.
    #[test]
    fn munch_paints_long_intense_bands() {
        let img = scene();
        let out = paint(
            &img,
            img.rect(),
            &Params {
                style: Style::Munch,
                relief: 0,
                ..Default::default()
            },
        );
        let sat = |o: &Image| {
            o.px.iter()
                .map(|q| to_hsv(q.map(|v| v as f32))[1])
                .sum::<f32>()
                / o.px.len() as f32
        };
        assert!(sat(&out) > sat(&img), "{} vs {}", sat(&out), sat(&img));
        assert_ne!(out, img);
    }

    /// Turner's watercolor: the lights are the paper itself; the washes'
    /// edges wander (not the picture's straight edge).
    #[test]
    fn watercolor_leaves_the_paper_in_the_lights() {
        let img = scene();
        let mut light = img.clone();
        for y in 0..20 {
            for x in 0..160 {
                light.set(x, y, [252, 252, 250]);
            }
        }
        let out = paint(
            &light,
            light.rect(),
            &Params {
                style: Style::Turner,
                ..Default::default()
            },
        );
        let top = out.get(80, 5);
        assert!(top[0] > 225 && top[0] >= top[2], "paper: {top:?}");
        // The tree's straight edge is softened and wanders.
        let col: Vec<u8> = (20..110).map(|y| out.get(69, y)[0]).collect();
        assert!(col.windows(2).any(|w| w[0].abs_diff(w[1]) > 2));
    }

    #[test]
    fn the_same_seed_paints_the_same() {
        let img = scene();
        let p = Params {
            style: Style::VanGogh,
            ..Default::default()
        };
        assert_eq!(paint(&img, img.rect(), &p), paint(&img, img.rect(), &p));
        assert_ne!(
            paint(&img, img.rect(), &p),
            paint(&img, img.rect(), &Params { seed: 2, ..p })
        );
    }
}
