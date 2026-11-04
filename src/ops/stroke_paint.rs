//! Effects › Paint & ink › Stroke painting (UX-349): the picture painted
//! with curved brush strokes, first very broad ones, then smaller and
//! smaller ones only where the canvas still differs from the picture.
//!
//! - Brush sizes run from the largest down, halving, to the smallest. At
//!   each size the picture is blurred to that brush's scale and compared
//!   with the canvas.
//! - The canvas is cut into cells the brush's size. A cell whose canvas
//!   differs from the blurred picture by more than the detail threshold
//!   gets a stroke, started at its worst pixel (the first, broadest layer
//!   covers everything). Strokes go in random order.
//! - A stroke has the blurred picture's color where it starts. It runs
//!   both ways along the picture's local direction of least variation (the
//!   structure tensor's tangent, along the edges), bending as the
//!   direction does, and stops where the canvas already matches the
//!   picture better than the stroke's color would, so it does not run
//!   across an edge.
//! - Afterwards the paint gets the bristle streaks and the raised, lit
//!   surface of Oil paint.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::{
    blurred, directions, lit_with, prepared, streaks, tensor, wide_blurred,
};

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
    /// How strong the bristle streaks are, 0..=100.
    pub bristles: u32,
    /// How raised the paint looks, 0..=100.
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
            bristles: 40,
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
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// `c` blurred by `sigma`.
fn blur_color(c: &[[f32; 3]], w: usize, h: usize, sigma: f32) -> Vec<[f32; 3]> {
    let planes: Vec<Vec<f32>> = (0..3)
        .map(|k| {
            let p: Vec<f32> = c.iter().map(|q| q[k]).collect();
            wide_blurred(&p, w, h, sigma)
        })
        .collect();
    (0..w * h)
        .map(|i| [planes[0][i], planes[1][i], planes[2][i]])
        .collect()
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
/// it follows the field.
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

/// Paints the capsule along `pts` of radius `r` in `color` (edges
/// antialiased), and lays its thickness (`amp` times the usual) into
/// `height`, over what was there.
#[allow(clippy::too_many_arguments)]
fn lay(
    canvas: &mut [[f32; 3]],
    height: &mut [f32],
    w: usize,
    h: usize,
    pts: &[(f32, f32)],
    r: f32,
    color: [f32; 3],
    amp: f32,
) {
    let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (0.0f32, 0.0f32));
    for p in pts {
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
    }
    let x0 = (lo.0 - r - 1.0).floor().max(0.0) as usize;
    let y0 = (lo.1 - r - 1.0).floor().max(0.0) as usize;
    let x1 = ((hi.0 + r + 1.0).ceil() as usize).min(w);
    let y1 = ((hi.1 + r + 1.0).ceil() as usize).min(h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let bw = x1 - x0;
    // For each pixel: its distance to the stroke's path, and how far along
    // the path that nearest point is.
    let mut best = vec![(f32::MAX, 0.0f32); bw * (y1 - y0)];
    let segments: Vec<[(f32, f32); 2]> = if pts.len() == 1 {
        vec![[pts[0], pts[0]]]
    } else {
        pts.windows(2).map(|s| [s[0], s[1]]).collect()
    };
    let mut along = 0.0f32;
    for [a, b] in segments {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let len = len2.sqrt();
        let sx0 = (a.0.min(b.0) - r - 1.0).floor().max(x0 as f32) as usize;
        let sy0 = (a.1.min(b.1) - r - 1.0).floor().max(y0 as f32) as usize;
        let sx1 = ((a.0.max(b.0) + r + 1.0).ceil() as usize).min(x1);
        let sy1 = ((a.1.max(b.1) + r + 1.0).ceil() as usize).min(y1);
        for py in sy0..sy1 {
            for px in sx0..sx1 {
                let (qx, qy) = (px as f32 + 0.5 - a.0, py as f32 + 0.5 - a.1);
                let t = if len2 > 1e-9 {
                    ((qx * dx + qy * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let d = ((qx - t * dx).powi(2) + (qy - t * dy).powi(2)).sqrt();
                let cell = &mut best[(py - y0) * bw + (px - x0)];
                if d < cell.0 {
                    *cell = (d, along + t * len);
                }
            }
        }
        along += len;
    }
    for py in y0..y1 {
        for px in x0..x1 {
            let (d, s) = best[(py - y0) * bw + (px - x0)];
            let cover = (r + 0.5 - d).clamp(0.0, 1.0);
            if cover > 0.0 {
                let i = py * w + px;
                for k in 0..3 {
                    canvas[i][k] += (color[k] - canvas[i][k]) * cover;
                }
                let t = thickness((d / r).min(1.0), s, along, r) * amp;
                // The paint's edge is a slope as wide as a fifth of the
                // brush, where the color's is sharp.
                let slope = ((r + 0.5 - d) / (0.2 * r + 1.0)).clamp(0.0, 1.0);
                height[i] += (t - height[i]) * slope;
            }
        }
    }
}

/// Paints `roi` of `src` with strokes; pixels outside `roi` are unchanged.
pub fn stroke_paint(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 25.0) else {
        return out;
    };
    let gate = 0.02 + 0.3 * (1.0 - p.detail.min(100) as f32 / 100.0);
    let bend = 0.2 + 0.8 * p.curvature.min(100) as f32 / 100.0;
    let jitter = p.jitter.min(100) as f32 / 100.0;
    let tens = tensor(&c, w, h);
    let mean = {
        let n = (w * h) as f32;
        let s = c
            .iter()
            .fold([0.0f32; 3], |a, q| [a[0] + q[0], a[1] + q[1], a[2] + q[2]]);
        [s[0] / n, s[1] / n, s[2] / n]
    };
    let mut canvas = vec![mean; w * h];
    // The thickness of the paint at each pixel.
    let mut height = vec![0.0f32; w * h];
    let mut rng = Rng(p.seed.wrapping_mul(2_654_435_761).max(1));
    let rs = radii(w, h, p.largest, p.smallest);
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
        let steps = (p.length.max(1) as usize).max(2);
        for (x, y) in starts {
            let mut color = reference[y * w + x];
            let v = 1.0 + jitter * (rng.unit() - 0.5) * 0.3;
            color = color.map(|k| (k * v).clamp(0.0, 1.0));
            let from = (x as f32 + 0.5, y as f32 + 0.5);
            let mut back = trace(&field, &canvas, color, from, -1.0, steps, step, bend);
            let ahead = trace(&field, &canvas, color, from, 1.0, steps, step, bend);
            back.reverse();
            back.push(from);
            back.extend(ahead);
            // A stroke much shorter than it is wide is a fleck or a blob,
            // not a brush stroke: only the broadest layer keeps those.
            let need = (4.0 * r).min(0.75 * p.length.max(1) as f32 * r);
            if layer > 0 && (back.len() as f32 - 1.0) * step < need {
                continue;
            }
            let amp = 0.75 + 0.5 * rng.unit();
            lay(&mut canvas, &mut height, w, h, &back, r, color, amp);
        }
    }
    // The bristles follow the broad direction field.
    let rm = rs[rs.len() / 2];
    let (broad, _) = directions(&tens, w, h, (rs[0] * 1.5).max(1.5));
    let lic = streaks(
        w,
        h,
        &broad,
        (rm / 3.0).max(0.8),
        rm * 0.9,
        rm as usize + 2,
        p.seed,
    );
    // Paint is not a cliff: its edges are rounded a little.
    let height = blurred(&height, w, h, 1.0);
    lit_with(
        &canvas,
        &lic,
        Some(&height),
        0.15,
        w,
        h,
        p.bristles,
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
        // No bristles or relief: the strokes' own colors show.
        Params {
            bristles: 0,
            relief: 0,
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

    /// A flat picture stays flat (without bristles and relief).
    #[test]
    fn a_flat_picture_stays_flat() {
        let img = Image::new(48, 36, [90, 140, 200]);
        let out = stroke_paint(&img, img.rect(), &quiet());
        for y in 0..36 {
            for x in 0..48 {
                let p = out.get(x, y);
                assert!(
                    (p[0] as i32 - 90).abs() <= 2 && (p[2] as i32 - 200).abs() <= 2,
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
                    bristles: 0,
                    jitter: 0,
                    relief,
                    ..Params::default()
                },
            );
            let v: Vec<u8> = out.px.iter().map(|p| p[0]).collect();
            *v.iter().max().unwrap() as i32 - *v.iter().min().unwrap() as i32
        };
        assert!(spread(0) <= 2, "no relief: flat, {}", spread(0));
        assert!(
            spread(100) > 20,
            "relief: the strokes' ridges show, {}",
            spread(100)
        );
    }
}
