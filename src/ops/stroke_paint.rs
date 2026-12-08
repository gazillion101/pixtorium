//! Effects › Paint & ink › Stroke painting (UX-349): the picture painted
//! with curved brush strokes, first very broad ones, then smaller and
//! smaller ones only where the canvas still differs from the picture.
//!
//! - Brush sizes run from the largest down, halving, to the smallest. At
//!   each size the picture is blurred to that brush's scale and compared
//!   with the canvas, which starts as a soft underpainting of the picture.
//! - The canvas is cut into cells the brush's size. A cell whose canvas
//!   differs from the blurred picture by more than the detail threshold
//!   gets a stroke, started at its worst pixel (the first, broadest layer
//!   paints everywhere). Strokes go in random order.
//! - A stroke has the blurred picture's color where it starts. It runs
//!   both ways along the picture's local direction of least variation (the
//!   structure tensor's tangent, along the edges), bending as the
//!   direction does, wavering a little, and stops where the canvas already
//!   matches the picture better than its color would, so it does not run
//!   across an edge.
//! - Every stroke is its own: its width, length, taper, the waver of its
//!   path and of its edges, its color, and each of its bristles (where it
//!   starts and ends, its tint, how much paint it carries, whether it runs
//!   dry) are drawn at random, by the seed; Variation says how much.
//! - The paint's thickness, from the bristles and the edges of every stroke
//!   alike, is lit from the upper left (Relief).

use crate::core::{Image, Rect};
use crate::ops::oil_paint::{blurred, directions, lit_with, prepared, tensor, wide_blurred};

/// Stroke painting's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// Radius of the broadest brush in pixels; 0 takes it from the
    /// picture's size.
    pub largest: u32,
    /// Radius of the smallest brush in pixels.
    pub smallest: u32,
    /// How closely the paint follows the picture, 0..=100: higher paints
    /// more, smaller strokes.
    pub detail: u32,
    /// The longest stroke, in brush radii.
    pub length: u32,
    /// How much strokes bend to follow the edges, 0..=100.
    pub curvature: u32,
    /// How much each stroke's color varies, 0..=100.
    pub jitter: u32,
    /// How much strokes differ from each other in width, length, bend, taper
    /// and bristles, 0..=100.
    pub variation: u32,
    /// How raised the paint looks (bristles and edges), 0..=100.
    pub relief: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            largest: 0,
            smallest: 2,
            detail: 50,
            length: 10,
            curvature: 50,
            jitter: 15,
            variation: 60,
            relief: 60,
            seed: 1,
        }
    }
}

/// The brush radii, broadest first, each half the one before, the last
/// the smallest.
pub fn radii(w: usize, h: usize, largest: u32, smallest: u32) -> Vec<f32> {
    let small = smallest.max(1) as f32;
    let big = if largest == 0 {
        (w.max(h) as f32 / 25.0).clamp(4.0, 40.0)
    } else {
        largest as f32
    }
    .max(small);
    let mut v = Vec::new();
    let mut r = big;
    while r > small * 1.2 {
        v.push(r);
        r /= 2.0;
    }
    v.push(small);
    v
}

/// A small seeded generator.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// 0..1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// A repeatable value 0..1 for `i` under `seed`.
fn hash(seed: u32, i: i32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth noise 0..1 along `x`.
fn vnoise(seed: u32, x: f32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let t = f * f * (3.0 - 2.0 * f);
    let a = hash(seed, i as i32);
    a + (hash(seed, i as i32 + 1) - a) * t
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// `c` blurred by `sigma`.
fn blur_color(c: &[[f32; 3]], w: usize, h: usize, sigma: f32) -> Vec<[f32; 3]> {
    let planes = crate::ops::oil_paint::three(|k| {
        let p: Vec<f32> = c.iter().map(|q| q[k]).collect();
        wide_blurred(&p, w, h, sigma)
    });
    let mut out = vec![[0.0f32; 3]; w * h];
    crate::ops::develop::color::par_each(&mut out, |i, o| {
        *o = [planes[0][i], planes[1][i], planes[2][i]]
    });
    out
}

/// What one stroke needs to follow the picture.
struct Field<'a> {
    w: usize,
    h: usize,
    reference: &'a [[f32; 3]],
    dirs: &'a [[f32; 2]],
    strength: &'a [f32],
}

/// The points of a stroke from `(x, y)` along the field, one way: `sign`
/// is its first direction's sign, `steps` the most steps, `bend` how much
/// it follows the field, `waver` (radians) how far its path wanders, by
/// the noise of `seed`.
#[allow(clippy::too_many_arguments)]
fn trace(
    f: &Field,
    canvas: &[[f32; 3]],
    color: [f32; 3],
    from: (f32, f32),
    sign: f32,
    steps: usize,
    step: f32,
    bend: f32,
    waver: f32,
    seed: u32,
) -> Vec<(f32, f32)> {
    let (mut x, mut y) = from;
    let mut last = [0.0f32, 0.0];
    let mut pts = Vec::new();
    for i in 0..steps {
        let idx = y as usize * f.w + x as usize;
        // Stop where the canvas is already closer to the picture than the
        // stroke's color would be.
        if i >= 2 && dist(f.reference[idx], canvas[idx]) < dist(f.reference[idx], color) {
            break;
        }
        let mut d = f.dirs[idx];
        if i == 0 {
            d = [d[0] * sign, d[1] * sign];
        } else {
            // The direction field has no sign: keep going on.
            if d[0] * last[0] + d[1] * last[1] < 0.0 {
                d = [-d[0], -d[1]];
            }
            let wgt = bend * f.strength[idx].sqrt().clamp(0.0, 1.0);
            d = [
                (1.0 - wgt) * last[0] + wgt * d[0],
                (1.0 - wgt) * last[1] + wgt * d[1],
            ];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
            d = [d[0] / len, d[1] / len];
        }
        if waver > 0.0 {
            // The hand is not steady.
            let a = waver * (vnoise(seed, i as f32 * 0.35) * 2.0 - 1.0);
            let (s, c) = a.sin_cos();
            d = [d[0] * c - d[1] * s, d[0] * s + d[1] * c];
        }
        last = d;
        x += d[0] * step;
        y += d[1] * step;
        if x < 0.0 || y < 0.0 || x >= f.w as f32 || y >= f.h as f32 {
            break;
        }
        pts.push((x, y));
    }
    pts
}

/// How thick the paint is, in the units of the picture's lightness, per
/// root of a pixel of brush radius (broad strokes are thicker, but not in
/// proportion: their walls would be steeper).
const THICKNESS: f32 = 0.085;

/// The thickness of paint across a stroke of radius `r`, `u` of the way
/// from its middle to its edge (0..=1), `s` along it of a stroke `len` long:
/// a ridge along both edges, the most paint where the stroke starts (the
/// loaded brush touching down), some more where it ends, and a little
/// thinner as the brush runs dry.
fn thickness(u: f32, s: f32, len: f32, r: f32) -> f32 {
    let across = 0.5 + 0.5 * (-((0.85 - u) / 0.2).powi(2)).exp();
    let scale = 1.3 * r;
    let start = (-(s / scale).powi(2)).exp();
    let end = (-((len - s) / scale).powi(2)).exp();
    let dry = 1.0 - 0.3 * (s / len.max(1.0)).min(1.0);
    across * (dry + 1.3 * start + 0.6 * end) * r.sqrt() * THICKNESS
}

/// One bristle of a stroke.
struct Bristle {
    /// Where along the stroke it starts, and how far from the end it stops.
    begin: f32,
    end: f32,
    /// How much lighter or darker it is.
    tint: f32,
    /// How much paint it carries, around 1.
    paint: f32,
    /// The share of the stroke after which it has run dry (above 1: never).
    dry: f32,
}

/// The shape of one stroke, all of it drawn at random.
struct Shape {
    seed: u32,
    /// Half its width, pixels.
    half: f32,
    /// How far from the start it grows to full width, and how much of the
    /// end tapers, to what share of the width.
    start: f32,
    tail: f32,
    tail_end: f32,
    /// How far its edges wander (share of the width), and how slowly.
    wander: f32,
    wavelength: f32,
    /// Its overall thickness, around 1.
    paint: f32,
    /// Its color's lightness and tilt per channel.
    tone: f32,
    tilt: [f32; 3],
    bristles: Vec<Bristle>,
}

/// A stroke of the brush radius `r`; `v` (0..=1) is the variation, `jitter`
/// (0..=1) the color's.
fn shape(r: f32, v: f32, jitter: f32, rng: &mut Rng) -> Shape {
    let half = (r * (1.0 - 0.45 * v * rng.unit())).max(0.8);
    let nb = ((2.0 * half / (1.2 + 1.3 * rng.unit())).round() as usize).clamp(3, 28);
    let bristles = (0..nb)
        .map(|_| Bristle {
            begin: rng.unit() * 0.5 * r * v,
            end: rng.unit() * (0.2 + 1.4 * v) * r,
            tint: (rng.unit() - 0.5) * (0.05 + 0.2 * v),
            paint: 1.0 + (rng.unit() - 0.5) * 0.5 * (0.3 + 0.7 * v),
            dry: if rng.unit() < 0.18 * v {
                0.45 + 0.5 * rng.unit()
            } else {
                2.0
            },
        })
        .collect();
    Shape {
        seed: rng.next(),
        half,
        start: r * (0.3 + rng.unit()),
        tail: 0.3 + 0.5 * rng.unit(),
        tail_end: 1.0 - v * (0.3 + 0.5 * rng.unit()),
        wander: (0.04 + 0.14 * rng.unit()) * v,
        wavelength: (2.0 + 4.0 * rng.unit()) * r,
        paint: 1.0 + (rng.unit() - 0.5) * 0.8 * v,
        tone: 1.0 + jitter * (rng.unit() - 0.5) * 0.3,
        tilt: [0, 1, 2].map(|_| jitter * (rng.unit() - 0.5) * 0.12),
        bristles,
    }
}

/// How far from its path a stroke of the brush radius `r` can paint.
fn reach_of(r: f32) -> f32 {
    r * 1.3 + 2.0
}

/// A segment of a stroke's path: where it starts, its run, its length
/// squared and plain, how far along the path it starts, and the pixels it
/// can reach (x0, y0, x1, y1, the last two past the end).
type Segment = (
    (f32, f32),
    f32,
    f32,
    f32,
    f32,
    f32,
    usize,
    usize,
    usize,
    usize,
);

/// Where a stroke can paint on a canvas.
struct Outline {
    /// x0, y0, x1, y1 (the last two past the end).
    area: [usize; 4],
    segments: Vec<Segment>,
    /// The path's length (1 at least).
    total: f32,
    /// For each row of the area, the columns the stroke can reach (the
    /// second past the end).
    spans: Vec<(usize, usize)>,
}

impl Outline {
    /// How many pixels the spans hold.
    fn len(&self) -> usize {
        self.spans.iter().map(|s| s.1 - s.0).sum()
    }
}

/// Where a stroke along `pts` (a brush of radius `r`) can paint on a `w` ×
/// `h` canvas; `None` when nowhere.
fn outline(pts: &[(f32, f32)], r: f32, w: usize, h: usize) -> Option<Outline> {
    let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (0.0f32, 0.0f32));
    for p in pts {
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
    }
    let reach = reach_of(r);
    let x0 = (lo.0 - reach).floor().max(0.0) as usize;
    let y0 = (lo.1 - reach).floor().max(0.0) as usize;
    let x1 = ((hi.0 + reach).ceil() as usize).min(w);
    let y1 = ((hi.1 + reach).ceil() as usize).min(h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    // The path's segments, each with how far along the path it starts.
    let pairs: Vec<[(f32, f32); 2]> = if pts.len() == 1 {
        vec![[pts[0], pts[0]]]
    } else {
        pts.windows(2).map(|s| [s[0], s[1]]).collect()
    };
    let mut segments = Vec::with_capacity(pairs.len());
    let mut spans = vec![(x1, x0); y1 - y0];
    let mut along = 0.0f32;
    for [a, b] in pairs {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let len = len2.sqrt();
        let sx0 = (a.0.min(b.0) - reach).floor().max(x0 as f32) as usize;
        let sy0 = (a.1.min(b.1) - reach).floor().max(y0 as f32) as usize;
        let sx1 = ((a.0.max(b.0) + reach).ceil() as usize).min(x1);
        let sy1 = ((a.1.max(b.1) + reach).ceil() as usize).min(y1);
        segments.push((a, dx, dy, len2, len, along, sx0, sy0, sx1, sy1));
        if sx0 < sx1 {
            for span in &mut spans[sy0.min(y1) - y0..sy1.max(sy0.min(y1)) - y0] {
                *span = (span.0.min(sx0), span.1.max(sx1));
            }
        }
        along += len;
    }
    for span in &mut spans {
        if span.0 >= span.1 {
            *span = (x0, x0);
        }
    }
    Some(Outline {
        area: [x0, y0, x1, y1],
        segments,
        total: along.max(1.0),
        spans,
    })
}

/// Paints the stroke of the outline `o` (a brush of radius `r`) in `color`
/// with the shape `sh` (edges antialiased), and lays its thickness into
/// `height`, over what was there. `canvas` and `height` hold the outline's
/// spans, one after another.
fn lay(
    canvas: &mut [[f32; 3]],
    height: &mut [f32],
    o: &Outline,
    r: f32,
    color: [f32; 3],
    sh: &Shape,
) {
    let y0 = o.area[1];
    let reach = reach_of(r);
    let (segments, total) = (&o.segments, o.total);
    let nb = sh.bristles.len();
    // Each row on its own: for each pixel, its distance to the stroke's
    // path, how far along the path the nearest point is, and on which side
    // it lies; then the paint.
    let row = |py: usize, crow: &mut [[f32; 3]], hrow: &mut [f32]| {
        let (x0, x1) = o.spans[py - y0];
        let mut best = vec![(f32::MAX, 0.0f32, 1.0f32); x1 - x0];
        for &(a, dx, dy, len2, len, start, sx0, sy0, sx1, sy1) in segments {
            if py < sy0 || py >= sy1 {
                continue;
            }
            for px in sx0..sx1 {
                let (qx, qy) = (px as f32 + 0.5 - a.0, py as f32 + 0.5 - a.1);
                let t = if len2 > 1e-9 {
                    ((qx * dx + qy * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let d = ((qx - t * dx).powi(2) + (qy - t * dy).powi(2)).sqrt();
                let cell = &mut best[px - x0];
                if d < cell.0 {
                    let side = if qx * dy - qy * dx >= 0.0 { 1.0 } else { -1.0 };
                    *cell = (d, start + t * len, side);
                }
            }
        }
        for px in x0..x1 {
            let (d, s, side) = best[px - x0];
            if d > reach {
                continue;
            }
            let l = side * d;
            // The width here: grown from the start, tapering at the end,
            // the two edges wandering each their own way.
            let grown = 0.55 + 0.45 * sstep(0.0, sh.start, s);
            let tail = sstep(
                0.0,
                1.0,
                (s - (1.0 - sh.tail) * total) / (sh.tail * total).max(1.0),
            );
            let narrowing = 1.0 - (1.0 - sh.tail_end) * tail;
            let seed = if l >= 0.0 {
                sh.seed
            } else {
                sh.seed ^ 0xA5A5_A5A5
            };
            let wobble = 1.0 + 2.0 * sh.wander * (vnoise(seed, s / sh.wavelength) * 2.0 - 1.0);
            let hw = sh.half * grown * narrowing * wobble;
            if hw < 0.4 {
                continue;
            }
            let lateral = (hw - l.abs() + 0.5).clamp(0.0, 1.0);
            if lateral <= 0.0 {
                continue;
            }
            let u = (l / hw).clamp(-1.0, 1.0);
            let b = &sh.bristles[(((u * 0.5 + 0.5) * nb as f32) as usize).min(nb - 1)];
            // Each bristle starts and stops where it will, or runs dry.
            let lengthwise =
                (s - b.begin + 0.5).clamp(0.0, 1.0) * (total - b.end - s + 0.5).clamp(0.0, 1.0);
            if lengthwise <= 0.0 || (b.dry <= 1.0 && s > b.dry * total) {
                continue;
            }
            let cover = lateral * lengthwise;
            let px_canvas = &mut crow[px - x0];
            for k in 0..3 {
                let c = (color[k] * sh.tone * (1.0 + b.tint) + sh.tilt[k]).clamp(0.0, 1.0);
                px_canvas[k] += (c - px_canvas[k]) * cover;
            }
            let t = thickness(u.abs(), s, total, r) * sh.paint * b.paint;
            // The paint's edge is a slope as wide as a fifth of the stroke.
            let slope = ((hw - l.abs() + 0.5) / (0.2 * hw + 1.0)).clamp(0.0, 1.0) * lengthwise;
            hrow[px - x0] += (t - hrow[px - x0]) * slope;
        }
    };
    let mut lines: Vec<(&mut [[f32; 3]], &mut [f32])> = Vec::with_capacity(o.spans.len());
    let (mut c, mut t) = (canvas, height);
    for span in &o.spans {
        let (c0, c1) = c.split_at_mut(span.1 - span.0);
        let (t0, t1) = t.split_at_mut(span.1 - span.0);
        lines.push((c0, t0));
        (c, t) = (c1, t1);
    }
    // A broad stroke's rows are shared out; a small one is not worth it.
    if o.len() >= 16_384 {
        crate::ops::develop::color::par_each_heavy(&mut lines, |j, (c, hgt)| row(y0 + j, c, hgt));
    } else {
        for (j, (c, hgt)) in lines.iter_mut().enumerate() {
            row(y0 + j, c, hgt);
        }
    }
}

/// One stroke before it is painted: where it starts and what was drawn at
/// random for it.
struct Plan {
    at: (usize, usize),
    sh: Shape,
    steps: usize,
    waver: f32,
}

/// A painted part of the canvas and of the paint's thickness.
struct Patch {
    outline: Outline,
    canvas: Vec<[f32; 3]>,
    height: Vec<f32>,
}

/// How many strokes are planned at a time, and the most painted side by
/// side.
const AT_ONCE: usize = 16_384;
const TOGETHER: usize = 2_048;

/// Paints `roi` of `src` with strokes; pixels outside `roi` are unchanged.
pub fn stroke_paint(src: &Image, roi: Rect, p: &Params) -> Image {
    stroke_paint_by(src, roi, p, TOGETHER)
}

/// [`stroke_paint`] with at most `together` strokes painted side by side
/// (1: one after another). The picture is the same for any number: two
/// strokes that may touch are always painted in their order.
fn stroke_paint_by(src: &Image, roi: Rect, p: &Params, together: usize) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 25.0) else {
        return out;
    };
    let gate = 0.02 + 0.3 * (1.0 - p.detail.min(100) as f32 / 100.0);
    let bend = 0.2 + 0.8 * p.curvature.min(100) as f32 / 100.0;
    let jitter = p.jitter.min(100) as f32 / 100.0;
    let variation = p.variation.min(100) as f32 / 100.0;
    let tens = tensor(&c, w, h);
    let rs = radii(w, h, p.largest, p.smallest);
    // The canvas starts as a soft underpainting of the picture, so what the
    // first strokes leave bare is not a flat gray.
    let mut canvas = blur_color(&c, w, h, (rs[0] * 1.5).max(1.0));
    // The thickness of the paint at each pixel.
    let mut height = vec![0.0f32; w * h];
    let mut rng = Rng(p.seed.wrapping_mul(2_654_435_761).max(1));
    for (layer, &r) in rs.iter().enumerate() {
        let reference = blur_color(&c, w, h, (r * 0.5).max(0.5));
        let (dirs, strength) = directions(&tens, w, h, (r * 1.5).max(1.5));
        let field = Field {
            w,
            h,
            reference: &reference,
            dirs: &dirs,
            strength: &strength,
        };
        // Where the canvas is off by more than the threshold: a stroke
        // from the worst pixel of each cell of the brush's size.
        let cell = (r as usize).max(1);
        let mut starts = Vec::new();
        for cy in (0..h).step_by(cell) {
            for cx in (0..w).step_by(cell) {
                let (mut sum, mut worst, mut at, mut n) = (0.0f32, -1.0f32, (cx, cy), 0.0f32);
                for y in cy..(cy + cell).min(h) {
                    for x in cx..(cx + cell).min(w) {
                        let e = dist(canvas[y * w + x], reference[y * w + x]);
                        sum += e;
                        n += 1.0;
                        if e > worst {
                            worst = e;
                            at = (x, y);
                        }
                    }
                }
                if layer == 0 || sum / n > gate {
                    starts.push(at);
                }
            }
        }
        for i in (1..starts.len()).rev() {
            starts.swap(i, rng.next() as usize % (i + 1));
        }
        let step = (r * 0.5).max(1.0);
        // Each stroke's own shape, length and waver, drawn in the strokes'
        // order; then the strokes are painted, those that cannot touch
        // each other side by side.
        for some in starts.chunks(AT_ONCE) {
            let plans: Vec<Plan> = some
                .iter()
                .map(|&(x, y)| {
                    let sh = shape(r, variation, jitter, &mut rng);
                    let steps = ((p.length.max(1) as f32 * (1.0 - 0.6 * variation * rng.unit()))
                        as usize)
                        .max(2);
                    let waver = 0.3 * variation * rng.unit();
                    Plan {
                        at: (x, y),
                        sh,
                        steps,
                        waver,
                    }
                })
                .collect();
            let one = |plan: &Plan, canvas: &[[f32; 3]], height: &[f32]| -> Option<Patch> {
                let (x, y) = plan.at;
                let color = reference[y * w + x];
                let from = (x as f32 + 0.5, y as f32 + 0.5);
                let mut back = trace(
                    &field,
                    canvas,
                    color,
                    from,
                    -1.0,
                    plan.steps,
                    step,
                    bend,
                    plan.waver,
                    plan.sh.seed,
                );
                let ahead = trace(
                    &field,
                    canvas,
                    color,
                    from,
                    1.0,
                    plan.steps,
                    step,
                    bend,
                    plan.waver,
                    plan.sh.seed ^ 0x5555,
                );
                back.reverse();
                back.push(from);
                back.extend(ahead);
                // A stroke much shorter than it is wide is a fleck or a
                // blob, not a brush stroke: only the broadest layer keeps
                // those.
                let need = (4.0 * r).min(0.75 * p.length.max(1) as f32 * r);
                if layer > 0 && (back.len() as f32 - 1.0) * step < need {
                    return None;
                }
                let outline = outline(&back, r, w, h)?;
                let (y0, n) = (outline.area[1], outline.len());
                let (mut pc, mut ph) = (Vec::with_capacity(n), Vec::with_capacity(n));
                for (j, span) in outline.spans.iter().enumerate() {
                    let at = (y0 + j) * w;
                    pc.extend_from_slice(&canvas[at + span.0..at + span.1]);
                    ph.extend_from_slice(&height[at + span.0..at + span.1]);
                }
                lay(&mut pc, &mut ph, &outline, r, color, &plan.sh);
                let patch = Patch {
                    outline,
                    canvas: pc,
                    height: ph,
                };
                Some(patch)
            };
            // How far from its start a stroke reads or paints: its longest
            // path and its breadth.
            let span = |plan: &Plan| plan.steps as f32 * step + reach_of(r) + 2.0;
            let tile = ((2.0 * span(&plans[0])) as usize / 3).max(8);
            let (tw, th) = (w.div_ceil(tile), h.div_ceil(tile));
            let mut taken = vec![0u32; tw * th];
            let mut round = 0u32;
            let mut waiting: Vec<usize> = (0..plans.len()).collect();
            while !waiting.is_empty() {
                round += 1;
                // A stroke goes in this round unless an earlier one still
                // to paint may touch where it reads or paints; then it
                // waits, and so does every later one that may touch it.
                let (mut now, mut later) = (Vec::new(), Vec::new());
                let mut seen = 0;
                for &i in &waiting {
                    if now.len() >= together {
                        break;
                    }
                    seen += 1;
                    let (x, y) = (plans[i].at.0 as f32, plans[i].at.1 as f32);
                    let d = span(&plans[i]);
                    let tx0 = ((x - d).max(0.0) as usize) / tile;
                    let ty0 = ((y - d).max(0.0) as usize) / tile;
                    let tx1 = (((x + d + 1.0) as usize) / tile).min(tw - 1);
                    let ty1 = (((y + d + 1.0) as usize) / tile).min(th - 1);
                    let mut free = true;
                    for ty in ty0..=ty1 {
                        for t in &mut taken[ty * tw + tx0..=ty * tw + tx1] {
                            free &= *t != round;
                            *t = round;
                        }
                    }
                    if free {
                        now.push(i);
                    } else {
                        later.push(i);
                    }
                }
                later.extend_from_slice(&waiting[seen..]);
                let patches: Vec<Option<Patch>> = if now.len() == 1 {
                    vec![one(&plans[now[0]], &canvas, &height)]
                } else {
                    crate::ops::oil_paint::each(&now, |&i| one(&plans[i], &canvas, &height))
                };
                for patch in patches.into_iter().flatten() {
                    let (y0, mut from) = (patch.outline.area[1], 0);
                    for (j, span) in patch.outline.spans.iter().enumerate() {
                        let (at, n) = ((y0 + j) * w + span.0, span.1 - span.0);
                        canvas[at..at + n].copy_from_slice(&patch.canvas[from..from + n]);
                        height[at..at + n].copy_from_slice(&patch.height[from..from + n]);
                        from += n;
                    }
                }
                waiting = later;
            }
        }
    }
    // Paint is not a cliff: its edges are rounded a little.
    let height = blurred(&height, w, h, 1.0);
    let flat = vec![0.0f32; w * h];
    lit_with(
        &canvas,
        &flat,
        Some(&height),
        0.15,
        w,
        h,
        0,
        p.relief,
        roi,
        &mut out,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                img.set(x, y, f(x, y));
            }
        }
        img
    }

    fn quiet() -> Params {
        // No relief: the strokes' own colors show.
        Params {
            relief: 0,
            variation: 0,
            jitter: 0,
            ..Params::default()
        }
    }

    /// The brushes go from broad to the smallest, each half the one before.
    #[test]
    fn the_brushes_run_from_broad_to_small() {
        let r = radii(800, 600, 16, 2);
        assert_eq!(r, vec![16.0, 8.0, 4.0, 2.0]);
        let auto = radii(1600, 1200, 0, 2);
        assert!(auto.windows(2).all(|p| p[0] > p[1]), "{auto:?}");
        assert_eq!(*auto.last().unwrap(), 2.0);
        // The smallest never exceeds the largest.
        assert_eq!(radii(100, 100, 3, 9), vec![9.0]);
    }

    /// The same settings and seed give the same picture; another seed
    /// another one.
    #[test]
    fn the_seed_decides_the_strokes() {
        let img = picture(64, 48, |x, y| [(x * 4) as u8, (y * 5) as u8, 120]);
        let a = stroke_paint(&img, img.rect(), &Params::default());
        let b = stroke_paint(&img, img.rect(), &Params::default());
        assert_eq!(a, b);
        let c = stroke_paint(
            &img,
            img.rect(),
            &Params {
                seed: 7,
                ..Params::default()
            },
        );
        assert_ne!(a, c);
    }

    /// Painting strokes side by side gives the picture that painting them
    /// one after another does.
    #[test]
    fn strokes_side_by_side_paint_the_same_picture() {
        let img = picture(300, 220, |x, y| {
            let v = ((x * 7) ^ (y * 13)) as u8;
            [
                v,
                (x + y) as u8,
                if (x / 40 + y / 30) % 2 == 0 { 220 } else { 30 },
            ]
        });
        for p in [
            Params::default(),
            Params {
                largest: 12,
                length: 3,
                seed: 9,
                ..Params::default()
            },
        ] {
            let one = stroke_paint_by(&img, img.rect(), &p, 1);
            assert_eq!(one, stroke_paint_by(&img, img.rect(), &p, 2_048), "{p:?}");
            assert_eq!(one, stroke_paint_by(&img, img.rect(), &p, 3), "{p:?}");
        }
    }

    /// Pixels outside the area are not touched.
    #[test]
    fn it_paints_only_the_area() {
        let img = picture(60, 40, |x, _| [(x * 4) as u8, 80, 200]);
        let roi = Rect {
            x: 10,
            y: 8,
            w: 30,
            h: 20,
        };
        let out = stroke_paint(&img, roi, &Params::default());
        for y in 0..40 {
            for x in 0..60 {
                let inside = (10..40).contains(&x) && (8..28).contains(&y);
                if !inside {
                    assert_eq!(out.get(x, y), img.get(x, y), "({x}, {y})");
                }
            }
        }
    }

    /// A flat picture stays flat (without relief).
    #[test]
    fn a_flat_picture_stays_flat() {
        let img = Image::new(48, 36, [90, 140, 200]);
        let out = stroke_paint(&img, img.rect(), &quiet());
        for y in 0..36 {
            for x in 0..48 {
                let p = out.get(x, y);
                assert!(
                    (p[0] as i32 - 90).abs() <= 5 && (p[2] as i32 - 200).abs() <= 5,
                    "({x}, {y}) {p:?}"
                );
            }
        }
    }

    /// Strokes do not run over an edge: a black and a white half stay black
    /// and white right up to the edge.
    #[test]
    fn strokes_keep_to_an_edge() {
        let img = picture(
            96,
            64,
            |x, _| if x < 48 { [0, 0, 0] } else { [255, 255, 255] },
        );
        let out = stroke_paint(&img, img.rect(), &quiet());
        for y in 0..64 {
            for x in 0..96 {
                let v = out.get(x, y)[0];
                if x < 44 {
                    assert!(v < 40, "left ({x}, {y}) = {v}");
                } else if x >= 52 {
                    assert!(v > 215, "right ({x}, {y}) = {v}");
                }
            }
        }
    }

    /// Small brushes paint the details: a thin dark line on a light ground
    /// is there in the result, while the broadest brush alone would lose it.
    #[test]
    fn small_brushes_paint_the_details() {
        let img = picture(96, 64, |x, _| {
            if (46..49).contains(&x) {
                [20, 20, 20]
            } else {
                [230, 230, 230]
            }
        });
        let fine = stroke_paint(&img, img.rect(), &quiet());
        let darkest = (0..64).map(|y| fine.get(47, y)[0]).min().unwrap();
        assert!(darkest < 90, "the line survives: {darkest}");
        // Only the broadest brush: the line is gone.
        let coarse = stroke_paint(
            &img,
            img.rect(),
            &Params {
                largest: 12,
                smallest: 12,
                ..quiet()
            },
        );
        let mean: f32 = (0..64).map(|y| coarse.get(47, y)[0] as f32).sum::<f32>() / 64.0;
        assert!(mean > 120.0, "a broad brush loses it: {mean}");
    }

    /// Strokes lie along the stripes of a striped picture: painting vertical
    /// stripes keeps them vertical and crisp.
    #[test]
    fn strokes_follow_the_stripes() {
        let img = picture(96, 64, |x, _| {
            if (x / 6) % 2 == 0 {
                [20, 20, 20]
            } else {
                [235, 235, 235]
            }
        });
        let out = stroke_paint(&img, img.rect(), &quiet());
        // Down the middle of every stripe the color stays the stripe's:
        // nearly everywhere (an odd stray stroke is allowed).
        let (mut total, mut off) = (0, 0);
        for stripe in 0..16usize {
            let (x, dark) = (stripe * 6 + 2, stripe % 2 == 0);
            for y in 4..60 {
                let v = out.get(x, y)[0];
                total += 1;
                if !(if dark { v < 90 } else { v > 160 }) {
                    off += 1;
                }
            }
        }
        assert!(off * 100 <= total * 3, "{off} of {total} off their stripe");
    }
    /// A stroke's paint is thickest where it starts, thicker where it
    /// ends, ridged at its edges, and thinner between.
    #[test]
    fn a_stroke_is_thick_at_its_edges_and_start() {
        let (r, len) = (6.0, 80.0);
        let middle = thickness(0.0, len / 2.0, len, r);
        let edge = thickness(0.85, len / 2.0, len, r);
        let start = thickness(0.0, 0.0, len, r);
        let end = thickness(0.0, len, len, r);
        assert!(edge > middle * 1.4, "edge ridge {edge} vs middle {middle}");
        assert!(start > edge, "the start is the thickest: {start} vs {edge}");
        assert!(end > middle * 1.2, "the end bulges: {end} vs {middle}");
        assert!(start > end, "more at the start than at the end");
    }

    /// The strokes' own relief shows on a flat picture, and goes with the
    /// Relief setting.
    #[test]
    fn relief_shows_the_strokes() {
        let img = Image::new(64, 48, [150, 150, 150]);
        let spread = |relief: u32| {
            let out = stroke_paint(
                &img,
                img.rect(),
                &Params {
                    jitter: 0,
                    variation: 0,
                    relief,
                    ..Params::default()
                },
            );
            let v: Vec<u8> = out.px.iter().map(|p| p[0]).collect();
            *v.iter().max().unwrap() as i32 - *v.iter().min().unwrap() as i32
        };
        assert!(spread(0) <= 12, "no relief: nearly flat, {}", spread(0));
        assert!(
            spread(100) > spread(0) + 15,
            "relief: the strokes' ridges show, {}",
            spread(100)
        );
    }
    /// Every stroke is its own: with variation the widths, tapers and
    /// bristles of many strokes differ; without it they are alike.
    #[test]
    fn strokes_differ_with_variation() {
        let widths = |v: f32| {
            let mut rng = Rng(12345);
            (0..60)
                .map(|_| shape(8.0, v, 0.0, &mut rng).half)
                .collect::<Vec<_>>()
        };
        let spread = |w: &[f32]| {
            w.iter().cloned().fold(f32::MIN, f32::max) - w.iter().cloned().fold(f32::MAX, f32::min)
        };
        assert!(
            spread(&widths(1.0)) > 8.0 * 0.25,
            "{}",
            spread(&widths(1.0))
        );
        assert!(spread(&widths(0.0)) < 1e-3, "{}", spread(&widths(0.0)));
        // Their bristles differ too: some start late, some run dry.
        let mut rng = Rng(777);
        let all: Vec<Shape> = (0..40).map(|_| shape(8.0, 1.0, 0.5, &mut rng)).collect();
        assert!(all.iter().any(|s| s.bristles.iter().any(|b| b.dry <= 1.0)));
        let begins: Vec<f32> = all
            .iter()
            .flat_map(|s| s.bristles.iter().map(|b| b.begin))
            .collect();
        assert!(
            begins.iter().cloned().fold(0.0, f32::max) > 1.0,
            "ragged starts"
        );
    }

    /// A stroke is not a rounded rectangle: its width narrows toward the
    /// end, and the edges wander.
    #[test]
    fn a_stroke_tapers_and_its_edges_wander() {
        // A straight stroke along a row, 60 pixels long, brush radius 8.
        let (w, h) = (100usize, 40usize);
        let mut canvas = vec![[0.0f32; 3]; w * h];
        let mut height = vec![0.0f32; w * h];
        let mut rng = Rng(99);
        let mut sh = shape(8.0, 1.0, 0.0, &mut rng);
        sh.tail = 0.5;
        sh.tail_end = 0.3;
        sh.start = 4.0;
        sh.wander = 0.0;
        for b in &mut sh.bristles {
            b.begin = 0.0;
            b.end = 0.0;
            b.dry = 2.0;
        }
        let pts: Vec<(f32, f32)> = (0..=60).map(|i| (20.0 + i as f32, 20.0)).collect();
        // Laid on its spans, then put back on the canvas.
        let o = outline(&pts, 8.0, w, h).unwrap();
        let mut packed = vec![[0.0f32; 3]; o.len()];
        let mut thick = vec![0.0f32; o.len()];
        lay(&mut packed, &mut thick, &o, 8.0, [1.0; 3], &sh);
        let mut from = 0;
        for (j, span) in o.spans.iter().enumerate() {
            let n = span.1 - span.0;
            let at = (o.area[1] + j) * w + span.0;
            canvas[at..at + n].copy_from_slice(&packed[from..from + n]);
            height[at..at + n].copy_from_slice(&thick[from..from + n]);
            from += n;
        }
        let width_at = |x: usize| (0..h).filter(|&y| canvas[y * w + x][0] > 0.5).count();
        assert!(
            width_at(30) > width_at(78) + 3,
            "{} against {}",
            width_at(30),
            width_at(78)
        );
        assert!(
            width_at(30) >= 2 * sh.half as usize - 3,
            "full width near the start"
        );
    }
}
