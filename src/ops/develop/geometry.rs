//! Rotated crops and straightening, resampled bicubically (G-1,
//! docs/requirements/geometry.md: Photoshop's default; bilinear lost about
//! a third of the fine detail).

use crate::core::{Image, Rgb};

/// Catmull-Rom weights for the four taps around a fraction `t` (0..1).
#[inline]
fn cubic_weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        -0.5 * t3 + t2 - 0.5 * t,
        1.5 * t3 - 2.5 * t2 + 1.0,
        -1.5 * t3 + 2.0 * t2 + 0.5 * t,
        0.5 * t3 - 0.5 * t2,
    ]
}

/// Bicubic sample at (fx, fy), where an integer is a pixel's center;
/// `px` gives a pixel (the background outside the picture).
#[inline]
pub fn bicubic(fx: f32, fy: f32, px: impl Fn(i64, i64) -> Rgb) -> Rgb {
    let (x0, y0) = (fx.floor(), fy.floor());
    let (wx, wy) = (cubic_weights(fx - x0), cubic_weights(fy - y0));
    let (x0, y0) = (x0 as i64, y0 as i64);
    let mut acc = [0f32; 3];
    for (j, wyj) in wy.iter().enumerate() {
        if *wyj == 0.0 {
            continue;
        }
        for (i, wxi) in wx.iter().enumerate() {
            let w = wxi * wyj;
            if w == 0.0 {
                continue;
            }
            let p = px(x0 + i as i64 - 1, y0 + j as i64 - 1);
            for k in 0..3 {
                acc[k] += w * p[k] as f32;
            }
        }
    }
    acc.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)
}

/// Bicubic sample at (x, y) (pixel centers at integer + 0.5); outside the
/// image is `bg`, blended at the border so edges are smooth.
#[inline]
fn sample(src: &Image, x: f32, y: f32, bg: Rgb) -> Rgb {
    bicubic(x - 0.5, y - 0.5, |x, y| {
        if x >= 0 && y >= 0 && (x as usize) < src.w && (y as usize) < src.h {
            src.get(x as usize, y as usize)
        } else {
            bg
        }
    })
}

/// A `w` × `h` crop centered at (cx, cy) in `src`, turned by `degrees`
/// (positive turns the picture counter-clockwise, as the rotate
/// operation; the crop frame stays level).
pub fn rotated_crop(
    src: &Image,
    cx: f32,
    cy: f32,
    w: usize,
    h: usize,
    degrees: f32,
    bg: Rgb,
) -> Image {
    let mut out = Image::new(w, h, bg);
    let (s, c) = degrees.to_radians().sin_cos();
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    super::color::par_each(&mut out.px, |i, p| {
        let (u, v) = ((i % w) as f32 + 0.5 - hw, (i / w) as f32 + 0.5 - hh);
        // Output → source: rotate the offset back.
        let (x, y) = (cx + u * c - v * s, cy + u * s + v * c);
        *p = sample(src, x, y, bg);
    });
    out
}

/// The size of the canvas that holds the whole picture turned by
/// `degrees` (Straighten without Crop).
pub fn turned_size(w: usize, h: usize, degrees: f32) -> (usize, usize) {
    let (s, c) = degrees.to_radians().sin_cos();
    let (w, h) = (w as f32, h as f32);
    (
        (w * c.abs() + h * s.abs()).round().max(1.0) as usize,
        (w * s.abs() + h * c.abs()).round().max(1.0) as usize,
    )
}

/// Where a pixel of the `ow` × `oh` canvas of a turn by `degrees` comes
/// from in the `w` × `h` picture.
fn turned_source(
    w: usize,
    h: usize,
    ow: usize,
    oh: usize,
    degrees: f32,
) -> impl Fn(usize, usize) -> (f32, f32) {
    let (s, c) = degrees.to_radians().sin_cos();
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    let (ohw, ohh) = (ow as f32 / 2.0, oh as f32 / 2.0);
    move |x, y| {
        let (u, v) = (x as f32 + 0.5 - ohw, y as f32 + 0.5 - ohh);
        (hw + u * c - v * s, hh + u * s + v * c)
    }
}

/// The corners a turn of a `w` × `h` picture by `degrees` leaves empty on
/// its grown canvas (`turned_size`): each empty triangle along a side whole,
/// one mask each, reaching a few pixels into the picture (the turned edge
/// is soft there). No turn leaves none.
pub fn empty_corners(w: usize, h: usize, degrees: f32) -> Vec<crate::core::Mask> {
    // How far into the picture the fill reaches.
    const MARGIN: isize = 3;
    let (ow, oh) = turned_size(w, h, degrees);
    let from = turned_source(w, h, ow, oh, degrees);
    let empty: Vec<bool> = (0..ow * oh)
        .map(|i| {
            let (sx, sy) = from(i % ow, i / ow);
            !(sx >= 0.0 && sx <= w as f32 && sy >= 0.0 && sy <= h as f32)
        })
        .collect();
    // The empty triangles apart: each connected region of empty pixels.
    let mut seen = vec![false; ow * oh];
    let mut out = Vec::new();
    for start in 0..ow * oh {
        if !empty[start] || seen[start] {
            continue;
        }
        let mut m = crate::core::Mask {
            w: ow,
            h: oh,
            data: vec![0; ow * oh],
        };
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let (x, y) = ((i % ow) as isize, (i / ow) as isize);
            for yy in (y - MARGIN).max(0)..(y + MARGIN + 1).min(oh as isize) {
                for xx in (x - MARGIN).max(0)..(x + MARGIN + 1).min(ow as isize) {
                    m.data[yy as usize * ow + xx as usize] = 255;
                }
            }
            for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= ow as isize || ny >= oh as isize {
                    continue;
                }
                let n = ny as usize * ow + nx as usize;
                if empty[n] && !seen[n] {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        out.push(m);
    }
    out
}

/// The scale of the largest rectangle with the picture's proportions that
/// fits inside the picture turned by `degrees` (1 = no loss).
pub fn inscribed_scale(w: f32, h: f32, degrees: f32) -> f32 {
    let t = degrees.to_radians().abs() % std::f32::consts::PI;
    let t = if t > std::f32::consts::FRAC_PI_2 {
        std::f32::consts::PI - t
    } else {
        t
    };
    let (s, c) = t.sin_cos();
    (w / (w * c + h * s)).min(h / (w * s + h * c))
}

/// Turns the picture by `degrees` (counter-clockwise) to level it and, with
/// `crop`, cuts it to the largest rectangle of the same proportions that
/// has no empty corners; else the canvas grows and the corners are `bg`.
pub fn straighten(src: &Image, degrees: f32, crop: bool, bg: Rgb) -> Image {
    let (w, h) = (src.w as f32, src.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    if crop {
        let k = inscribed_scale(w, h, degrees);
        let (nw, nh) = (
            ((w * k).floor() as usize).max(1),
            ((h * k).floor() as usize).max(1),
        );
        rotated_crop(src, cx, cy, nw, nh, degrees, bg)
    } else {
        let (nw, nh) = turned_size(src.w, src.h, degrees);
        rotated_crop(src, cx, cy, nw, nh, degrees, bg)
    }
}

/// How far from level a picture may be for `detect_tilt` to look, degrees.
const TILT_RANGE: f32 = 15.0;

/// The turn (counter-clockwise degrees, as `straighten` takes it) that
/// levels the picture's long straight lines: a horizon, a shoreline, the
/// sides of a building (#673). For each angle within `TILT_RANGE` of level
/// (tenths of a degree), the edge pixels running at about that angle (or at
/// right angles to it) are projected across their lines: a long straight
/// line piles its pixels into one narrow band, clutter spreads thin. The
/// angle whose bands are the most concentrated wins. `None` when no line is
/// long enough to go by (a fifth of the picture's width or height); a
/// picture level within a tenth of a degree is `Some(0.0)`.
/// When the edges give nothing, the sky's lower edge is tried
/// (`sky_tilt`): a hazy horizon fades rather than making a line.
pub fn detect_tilt(src: &Image) -> Option<f32> {
    edge_tilt(src).or_else(|| sky_tilt(src))
}

/// The tilt of the sky's lower edge (G-3): a hazy horizon fades instead of
/// making a line, but the open sky (Select sky, UX-135) still ends along
/// it. A straight line is fitted to where the sky ends in each column, the
/// columns that disagree (a head, a tree against the sky) left out; it
/// counts when half the columns lie on it, over three fifths of the width,
/// leaning less than `TILT_RANGE`.
fn sky_tilt(src: &Image) -> Option<f32> {
    let m = crate::ops::develop::sky::sky_mask(src).ok()?;
    let (w, h) = (m.w, m.h);
    if w < 16 || h < 16 {
        return None;
    }
    // Where the sky ends in each column (only columns where it ends inside
    // the picture).
    let ends: Vec<(f32, f32)> = (0..w)
        .filter_map(|x| {
            let y = (0..h).find(|&y| m.data[y * w + x] <= 127).unwrap_or(h);
            (y > 0 && y < h).then_some((x as f32, y as f32))
        })
        .collect();
    if ends.len() < w / 2 {
        return None;
    }
    let tol = (h as f32 * 0.01).max(1.5);
    // Every pair of about 64 columns spread over the width proposes a line;
    // the one most columns lie on wins (a fixed search: the same answer
    // every time).
    let step = (ends.len() / 64).max(1);
    let picks: Vec<(f32, f32)> = ends.iter().step_by(step).copied().collect();
    let on = |a: f32, b: f32| {
        ends.iter()
            .filter(|(x, y)| (y - (a * x + b)).abs() < tol)
            .count()
    };
    let mut best = (0usize, 0f32, 0f32);
    for (i, &(x0, y0)) in picks.iter().enumerate() {
        for &(x1, y1) in &picks[i + 1..] {
            if x1 - x0 < w as f32 * 0.2 {
                continue;
            }
            let a = (y1 - y0) / (x1 - x0);
            let b = y0 - a * x0;
            let n = on(a, b);
            if n > best.0 {
                best = (n, a, b);
            }
        }
    }
    let (n, a, b) = best;
    if n < w / 2 {
        return None;
    }
    // Least squares over the columns on the line.
    let inl: Vec<(f64, f64)> = ends
        .iter()
        .filter(|(x, y)| (y - (a * x + b)).abs() < tol)
        .map(|&(x, y)| (x as f64, y as f64))
        .collect();
    let (lo, hi) = inl.iter().fold((f64::MAX, f64::MIN), |(l, r), (x, _)| {
        (l.min(*x), r.max(*x))
    });
    if hi - lo < 0.6 * w as f64 {
        return None;
    }
    let k = inl.len() as f64;
    let (mx, my) = (
        inl.iter().map(|p| p.0).sum::<f64>() / k,
        inl.iter().map(|p| p.1).sum::<f64>() / k,
    );
    let sxy: f64 = inl.iter().map(|(x, y)| (x - mx) * (y - my)).sum();
    let sxx: f64 = inl.iter().map(|(x, _)| (x - mx) * (x - mx)).sum();
    let angle = (sxy / sxx).atan().to_degrees() as f32;
    if angle.abs() > TILT_RANGE {
        return None;
    }
    // The line leans by `angle` clockwise (y down), as `edge_tilt` says it.
    Some(if angle.abs() < 0.1 { 0.0 } else { angle })
}

/// The tilt from the picture's long straight edges (#673).
fn edge_tilt(src: &Image) -> Option<f32> {
    let scale = (600.0 / src.w.max(src.h) as f32).min(1.0);
    let small = if scale < 1.0 {
        crate::ops::transform::resize(
            src,
            ((src.w as f32 * scale) as usize).max(8),
            ((src.h as f32 * scale) as usize).max(8),
        )
    } else {
        src.clone()
    };
    let (w, h) = (small.w, small.h);
    if w < 16 || h < 16 {
        return None;
    }
    let g: Vec<f32> = small
        .px
        .iter()
        .map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32)
        .collect();
    // Edge pixels: position and the direction of the edge through them
    // (perpendicular to the Sobel gradient), degrees in picture
    // coordinates (y down), folded to -45..45 around the nearest axis;
    // `vertical` says which axis.
    struct Edge {
        x: f32,
        y: f32,
        fold: f32,
        vertical: bool,
    }
    let mut mags = Vec::with_capacity(w * h);
    let mut cand = Vec::with_capacity(w * h);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let a = |dx: isize, dy: isize| {
                g[(y as isize + dy) as usize * w + (x as isize + dx) as usize]
            };
            let gx = (a(1, -1) + 2.0 * a(1, 0) + a(1, 1)) - (a(-1, -1) + 2.0 * a(-1, 0) + a(-1, 1));
            let gy = (a(-1, 1) + 2.0 * a(0, 1) + a(1, 1)) - (a(-1, -1) + 2.0 * a(0, -1) + a(1, -1));
            let mag = (gx * gx + gy * gy).sqrt();
            if mag > 0.0 {
                let edge = (gy.atan2(gx).to_degrees() + 90.0).rem_euclid(180.0);
                let vertical = (45.0..135.0).contains(&edge);
                let fold = if vertical {
                    edge - 90.0
                } else if edge >= 135.0 {
                    edge - 180.0
                } else {
                    edge
                };
                mags.push(mag);
                // Pixel centers, so a level line sits in the middle of its band.
                cand.push((
                    mag,
                    Edge {
                        x: x as f32 + 0.5,
                        y: y as f32 + 0.5,
                        fold,
                        vertical,
                    },
                ));
            }
        }
    }
    if cand.len() < 100 {
        return None;
    }
    // The strongest fifth of the edges, and only those near an axis.
    mags.sort_by(|a, b| a.total_cmp(b));
    let floor = mags[mags.len() * 80 / 100].max(40.0);
    let edges: Vec<Edge> = cand
        .into_iter()
        .filter(|(m, e)| *m >= floor && e.fold.abs() <= TILT_RANGE + 4.0)
        .map(|(_, e)| e)
        .collect();
    if edges.len() < 50 {
        return None;
    }
    // For each angle, the bands (one pixel wide) across the lines at that
    // angle; an edge pixel votes when its own direction is within 4
    // degrees. Score: the sum of the squared band counts (a long line counts
    // far more than many short ones), and the longest band.
    let diag = ((w * w + h * h) as f32).sqrt().ceil() as usize + 2;
    let steps = (TILT_RANGE * 20.0) as usize + 1;
    let mut score = vec![0f64; steps];
    let mut longest = vec![0f32; steps];
    let mut hband = vec![0f32; 2 * diag];
    let mut vband = vec![0f32; 2 * diag];
    for (i, sc) in score.iter_mut().enumerate() {
        let angle = i as f32 / 10.0 - TILT_RANGE;
        let (s, c) = angle.to_radians().sin_cos();
        hband.iter_mut().for_each(|v| *v = 0.0);
        vband.iter_mut().for_each(|v| *v = 0.0);
        for e in &edges {
            if (e.fold - angle).abs() > 4.0 {
                continue;
            }
            if e.vertical {
                let r = e.x * c + e.y * s;
                vband[(r.floor() as isize + diag as isize).clamp(0, 2 * diag as isize - 1)
                    as usize] += 1.0;
            } else {
                let r = -e.x * s + e.y * c;
                hband[(r.floor() as isize + diag as isize).clamp(0, 2 * diag as isize - 1)
                    as usize] += 1.0;
            }
        }
        // Three neighboring bands make one line (a soft or slightly bent
        // edge is a few pixels wide).
        let mut best = 0f32;
        let mut sum = 0f64;
        for (band, len) in [(&hband, w as f32), (&vband, h as f32)] {
            for k in 1..band.len() - 1 {
                let v = band[k - 1] + band[k] + band[k + 1];
                sum += (band[k] as f64) * (band[k] as f64);
                best = best.max(v / len);
            }
        }
        *sc = sum;
        longest[i] = best;
    }
    let (best, top) = score
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, v)| (i, *v))?;
    // A line to go by: its pixels cover a fifth of the picture's side, and
    // its angle stands out from the rest (a fifth above the median angle's
    // score); otherwise any answer would be a guess.
    let mut sorted = score.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = sorted[sorted.len() / 2];
    if longest[best] < 0.2 || top < 1.2 * median {
        return None;
    }
    // Between the tenths: the top of a parabola through the best score and
    // its two neighbors.
    let off = if best > 0 && best + 1 < steps {
        let (a, b, c) = (score[best - 1], score[best], score[best + 1]);
        let d = a - 2.0 * b + c;
        if d < 0.0 {
            (0.5 * (a - c) / d) as f32
        } else {
            0.0
        }
    } else {
        0.0
    };
    let angle = (best as f32 + off) / 10.0 - TILT_RANGE;
    // The lines lean by `angle` clockwise: turn the picture back by as
    // much counter-clockwise.
    Some(if angle.abs() < 0.1 { 0.0 } else { angle })
}

/// The projective map taking the four `from` points to the four `to`
/// points, as a 3 × 3 matrix (row-major, last entry 1); None when the
/// points are degenerate.
pub fn homography(from: [[f64; 2]; 4], to: [[f64; 2]; 4]) -> Option<[f64; 9]> {
    // h = [a b c d e f g h], x' = (a x + b y + c) / (g x + h y + 1), …
    let mut m = [[0f64; 9]; 8];
    for k in 0..4 {
        let ([x, y], [u, v]) = (from[k], to[k]);
        m[2 * k] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        m[2 * k + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    // Gaussian elimination with partial pivoting.
    for c in 0..8 {
        let p = (c..8).max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs()))?;
        if m[p][c].abs() < 1e-12 {
            return None;
        }
        m.swap(c, p);
        for r in 0..8 {
            if r != c {
                let f = m[r][c] / m[c][c];
                for k in c..9 {
                    m[r][k] -= f * m[c][k];
                }
            }
        }
    }
    let h: Vec<f64> = (0..8).map(|r| m[r][8] / m[r][r]).collect();
    Some([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1.0])
}

fn apply_h(h: &[f64; 9], x: f64, y: f64) -> (f64, f64) {
    let w = h[6] * x + h[7] * y + h[8];
    (
        (h[0] * x + h[1] * y + h[2]) / w,
        (h[3] * x + h[4] * y + h[5]) / w,
    )
}

/// The quadrilateral `quad` (top-left, top-right, bottom-right,
/// bottom-left, in the picture) straightened into a `w` × `h` rectangle.
pub fn warp_quad(src: &Image, quad: [[f64; 2]; 4], w: usize, h: usize, bg: Rgb) -> Option<Image> {
    let rect = [
        [0.0, 0.0],
        [w as f64, 0.0],
        [w as f64, h as f64],
        [0.0, h as f64],
    ];
    let hm = homography(rect, quad)?;
    let mut out = Image::new(w, h, bg);
    super::color::par_each(&mut out.px, |i, p| {
        let (x, y) = apply_h(&hm, (i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
        *p = sample(src, x as f32, y as f32, bg);
    });
    Some(out)
}

/// Do the corners, in order, go round a convex four-sided shape (no sides
/// crossing, none folded in)?
pub fn is_convex(q: [[f64; 2]; 4]) -> bool {
    let turn = |k: usize| {
        let (a, b, c) = (q[k], q[(k + 1) % 4], q[(k + 2) % 4]);
        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
    };
    let t: [f64; 4] = std::array::from_fn(turn);
    t.iter().all(|&v| v > 0.0) || t.iter().all(|&v| v < 0.0)
}

/// The output size for straightening `quad`: its average width and height.
pub fn quad_size(q: [[f64; 2]; 4]) -> (usize, usize) {
    let d = |a: [f64; 2], b: [f64; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    let w = (d(q[0], q[1]) + d(q[3], q[2])) / 2.0;
    let h = (d(q[0], q[3]) + d(q[1], q[2])) / 2.0;
    (w.round().max(1.0) as usize, h.round().max(1.0) as usize)
}

/// Keystone correction (−100..100 each): `vertical` > 0 makes lines that
/// lean together toward the top (a building shot from below) parallel,
/// < 0 the same toward the bottom; `horizontal` likewise left/right.
pub fn keystone(src: &Image, vertical: f32, horizontal: f32, bg: Rgb) -> Image {
    if vertical == 0.0 && horizontal == 0.0 {
        return src.clone();
    }
    let (w, h) = (src.w as f64, src.h as f64);
    let (v, hz) = (
        vertical as f64 / 100.0 * 0.3,
        horizontal as f64 / 100.0 * 0.3,
    );
    // The source region that becomes the full frame: narrower where the
    // lines converge.
    let (top, bottom) = (v.max(0.0) * w, (-v).max(0.0) * w);
    let (left, right) = (hz.max(0.0) * h, (-hz).max(0.0) * h);
    let quad = [
        [top, left],
        [w - top, right],
        [w - bottom, h - right],
        [bottom, h - left],
    ];
    warp_quad(src, quad, src.w, src.h, bg).unwrap_or_else(|| src.clone())
}

/// UX-172: lens distortion removal (−100..100), as Photoshop's Remove
/// Distortion. Radii are measured from the middle as a fraction of the
/// half-diagonal; an output pixel at radius r is read from radius
/// r·(1 − k·r²)/scale with k = amount/400, so above 0 the edges are drawn
/// out (barrel removed) and below 0 drawn in (pincushion removed). The
/// middle stays put; uncovered edges are `bg`.
pub fn lens_distortion(src: &Image, amount: f32, scale: f32, bg: Rgb) -> Image {
    if amount == 0.0 && scale == 1.0 {
        return src.clone();
    }
    let (w, h) = (src.w, src.h);
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let half_diag = (cx * cx + cy * cy).sqrt().max(1.0);
    let k = amount / 400.0;
    let scale = scale.max(0.01);
    let row = |y: usize| -> Vec<Rgb> {
        (0..w)
            .map(|x| {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let r2 = (dx * dx + dy * dy) / (half_diag * half_diag);
                let f = (1.0 - k * r2) / scale;
                sample(src, cx + dx * f, cy + dy * f, bg)
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<Rgb>> = {
        use rayon::prelude::*;
        (0..h).into_par_iter().map(row).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<Rgb>> = (0..h).map(row).collect();
    Image {
        w,
        h,
        px: rows.into_iter().flatten().collect(),
    }
}

/// UX-182: Liquify's forward warp. Each push `[x, y, dx, dy]` moves what
/// is under a brush `size` pixels across at (x, y) by m = `pressure` ×
/// (dx, dy): a pixel q within the brush's radius R of the end e = (x, y) + m
/// reads the picture at q − m·(1 − |q−e|²/R²)², so what was at the start
/// lands on the end and the push fades to nothing at the brush's edge.
/// Pushes apply in order; edges repeat; only `roi` changes.
pub fn liquify(
    src: &Image,
    roi: crate::core::Rect,
    pushes: &[[f64; 4]],
    size: f32,
    pressure: f32,
) -> Image {
    let (w, h) = (src.w as i64, src.h as i64);
    let r = (size / 2.0).max(1.0);
    let mut img = src.clone();
    for &[x, y, dx, dy] in pushes {
        let (mx, my) = (dx as f32 * pressure, dy as f32 * pressure);
        let m2 = mx * mx + my * my;
        if m2 < 0.25 {
            continue;
        }
        let (cx, cy) = (x as f32 + mx, y as f32 + my);
        let reach = r.ceil() as i64 + 1;
        let (x0, x1) = (
            ((cx as i64) - reach).max(roi.x as i64),
            ((cx as i64) + reach).min((roi.x + roi.w) as i64 - 1),
        );
        let (y0, y1) = (
            ((cy as i64) - reach).max(roi.y as i64),
            ((cy as i64) + reach).min((roi.y + roi.h) as i64 - 1),
        );
        if x0 > x1 || y0 > y1 {
            continue;
        }
        let from = img.clone();
        let px =
            |sx: i64, sy: i64| from.get(sx.clamp(0, w - 1) as usize, sy.clamp(0, h - 1) as usize);
        for qy in y0..=y1 {
            for qx in x0..=x1 {
                let (ox, oy) = (qx as f32 + 0.5 - cx, qy as f32 + 0.5 - cy);
                let d2 = ox * ox + oy * oy;
                if d2 >= r * r {
                    continue;
                }
                let k = (1.0 - d2 / (r * r)).powi(2);
                let (sx, sy) = (qx as f32 - mx * k, qy as f32 - my * k);
                img.set(qx as usize, qy as usize, bicubic(sx, sy, px));
            }
        }
    }
    img
}

/// UX-204: Liquify's other tools, as Photoshop's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiquifyTool {
    Push,
    Pucker,
    Bloat,
    TwirlClockwise,
    TwirlCounterclockwise,
    Reconstruct,
    Freeze,
    Thaw,
}

impl LiquifyTool {
    pub const ALL: [LiquifyTool; 8] = [
        LiquifyTool::Push,
        LiquifyTool::Pucker,
        LiquifyTool::Bloat,
        LiquifyTool::TwirlClockwise,
        LiquifyTool::TwirlCounterclockwise,
        LiquifyTool::Reconstruct,
        LiquifyTool::Freeze,
        LiquifyTool::Thaw,
    ];

    pub fn name(self) -> &'static str {
        [
            "push",
            "pucker",
            "bloat",
            "twirl_clockwise",
            "twirl_counterclockwise",
            "reconstruct",
            "freeze",
            "thaw",
        ][self as usize]
    }
}

/// UX-204: Liquify with every tool. `pushes` are Forward Warp's (as
/// [`liquify`]); then each stroke `[tool, x, y, dx, dy]` in order: Forward
/// Warp pushes from (x, y) by (dx, dy); the others dab along the stroke
/// from (x, y) to (x + dx, y + dy), every half brush (once for a click):
/// Pucker draws what is under the brush toward its middle, Bloat away from
/// it, Twirl turns it around the middle (10° a dab at full pressure),
/// Reconstruct brings back the original, Freeze protects what it paints
/// from every later step, Thaw undoes that. Each dab is strongest at the
/// brush's middle and fades to nothing at its edge; `pressure` scales it.
pub fn liquify_strokes(
    src: &Image,
    roi: crate::core::Rect,
    pushes: &[[f64; 4]],
    strokes: &[[f64; 5]],
    size: f32,
    pressure: f32,
) -> Image {
    let mut img = liquify(src, roi, pushes, size, pressure);
    let (w, h) = (src.w, src.h);
    let r = (size / 2.0).max(1.0);
    // How frozen each pixel is, 0..1.
    let mut frozen = vec![0f32; w * h];
    let falloff = |ox: f32, oy: f32| -> f32 {
        let d2 = ox * ox + oy * oy;
        if d2 >= r * r {
            0.0
        } else {
            (1.0 - d2 / (r * r)).powi(2)
        }
    };
    for &[t, x, y, dx, dy] in strokes {
        let Some(&tool) = LiquifyTool::ALL.get(t.max(0.0) as usize) else {
            continue;
        };
        if tool == LiquifyTool::Push {
            let m = (dx as f32 * pressure, dy as f32 * pressure);
            if m.0 * m.0 + m.1 * m.1 < 0.25 {
                continue;
            }
            let c = (x as f32 + m.0, y as f32 + m.1);
            img = dab(&img, roi, c, r, &frozen, |q, k| {
                (q.0 - m.0 * k, q.1 - m.1 * k)
            });
            continue;
        }
        // Dabs along the stroke, every half brush.
        let len = ((dx * dx + dy * dy).sqrt() as f32).max(0.0);
        let n = (len / (r / 2.0)).ceil().max(1.0) as usize;
        for i in 0..n {
            let f = if n == 1 {
                1.0
            } else {
                i as f32 / (n - 1) as f32
            };
            let c = (x as f32 + dx as f32 * f, y as f32 + dy as f32 * f);
            match tool {
                LiquifyTool::Pucker | LiquifyTool::Bloat => {
                    let s = 0.1
                        * pressure
                        * if tool == LiquifyTool::Pucker {
                            1.0
                        } else {
                            -1.0
                        };
                    img = dab(&img, roi, c, r, &frozen, |q, k| {
                        (
                            c.0 + (q.0 - c.0) * (1.0 + s * k),
                            c.1 + (q.1 - c.1) * (1.0 + s * k),
                        )
                    });
                }
                LiquifyTool::TwirlClockwise | LiquifyTool::TwirlCounterclockwise => {
                    let a = 10f32.to_radians()
                        * pressure
                        * if tool == LiquifyTool::TwirlClockwise {
                            -1.0
                        } else {
                            1.0
                        };
                    img = dab(&img, roi, c, r, &frozen, |q, k| {
                        let (s, co) = (a * k).sin_cos();
                        let (ox, oy) = (q.0 - c.0, q.1 - c.1);
                        (c.0 + ox * co - oy * s, c.1 + ox * s + oy * co)
                    });
                }
                LiquifyTool::Reconstruct => {
                    let (x0, x1, y0, y1) = span(roi, c, r);
                    for qy in y0..=y1 {
                        for qx in x0..=x1 {
                            let i = qy as usize * w + qx as usize;
                            let k = falloff(qx as f32 + 0.5 - c.0, qy as f32 + 0.5 - c.1)
                                * 0.5
                                * pressure
                                * (1.0 - frozen[i]);
                            if k <= 0.0 {
                                continue;
                            }
                            let (a, b) = (
                                img.get(qx as usize, qy as usize),
                                src.get(qx as usize, qy as usize),
                            );
                            let mix =
                                |u: u8, v: u8| (u as f32 + (v as f32 - u as f32) * k).round() as u8;
                            img.set(
                                qx as usize,
                                qy as usize,
                                [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2])],
                            );
                        }
                    }
                }
                LiquifyTool::Freeze | LiquifyTool::Thaw => {
                    let (x0, x1, y0, y1) = span(roi, c, r);
                    for qy in y0..=y1 {
                        for qx in x0..=x1 {
                            let i = qy as usize * w + qx as usize;
                            // Full over the brush's inner half, soft at its
                            // edge (Photoshop's Freeze Mask brush).
                            let (ox, oy) = (qx as f32 + 0.5 - c.0, qy as f32 + 0.5 - c.1);
                            let d = (ox * ox + oy * oy).sqrt() / r;
                            let k = (2.0 * (1.0 - d)).clamp(0.0, 1.0) * pressure;
                            frozen[i] = if tool == LiquifyTool::Freeze {
                                frozen[i].max(k)
                            } else {
                                frozen[i].min(1.0 - k)
                            };
                        }
                    }
                }
                LiquifyTool::Push => {}
            }
        }
    }
    let _ = h;
    img
}

/// The pixels of `roi` a brush of radius `r` at `c` covers.
fn span(roi: crate::core::Rect, c: (f32, f32), r: f32) -> (i64, i64, i64, i64) {
    let reach = r.ceil() as i64 + 1;
    (
        ((c.0 as i64) - reach).max(roi.x as i64),
        ((c.0 as i64) + reach).min((roi.x + roi.w) as i64 - 1),
        ((c.1 as i64) - reach).max(roi.y as i64),
        ((c.1 as i64) + reach).min((roi.y + roi.h) as i64 - 1),
    )
}

/// One dab: each pixel q under the brush at `c` reads the picture where
/// `from(q, k)` says, k the brush's falloff there (less where frozen).
fn dab(
    img: &Image,
    roi: crate::core::Rect,
    c: (f32, f32),
    r: f32,
    frozen: &[f32],
    from: impl Fn((f32, f32), f32) -> (f32, f32),
) -> Image {
    let (w, h) = (img.w as i64, img.h as i64);
    let (x0, x1, y0, y1) = span(roi, c, r);
    if x0 > x1 || y0 > y1 {
        return img.clone();
    }
    let mut out = img.clone();
    let px = |sx: i64, sy: i64| img.get(sx.clamp(0, w - 1) as usize, sy.clamp(0, h - 1) as usize);
    for qy in y0..=y1 {
        for qx in x0..=x1 {
            let q = (qx as f32 + 0.5, qy as f32 + 0.5);
            let (ox, oy) = (q.0 - c.0, q.1 - c.1);
            let d2 = ox * ox + oy * oy;
            if d2 >= r * r {
                continue;
            }
            let k =
                (1.0 - d2 / (r * r)).powi(2) * (1.0 - frozen[qy as usize * img.w + qx as usize]);
            if k <= 0.0 {
                continue;
            }
            let s = from(q, k);
            out.set(qx as usize, qy as usize, bicubic(s.0 - 0.5, s.1 - 0.5, px));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UX-204: Pucker shrinks a ring toward its middle, Bloat grows it,
    /// Twirl turns a bar, Reconstruct brings the original back, and
    /// Freeze keeps what it covers from a later push.
    #[test]
    fn liquify_tools_do_what_photoshop_does() {
        // A white ring of radius 10 around (40, 30).
        let mut img = Image::new(80, 60, [0, 0, 0]);
        for a in 0..360 {
            let t = (a as f32).to_radians();
            let (x, y) = (40.0 + 10.0 * t.cos(), 30.0 + 10.0 * t.sin());
            img.set(x.round() as usize, y.round() as usize, [255, 255, 255]);
        }
        let all = img.rect();
        let reach = |o: &Image| {
            (40..80)
                .filter(|&x| o.get(x, 30)[0] > 100)
                .max()
                .unwrap_or(40)
        };
        let run = |tool: LiquifyTool, times: usize| {
            let s: Vec<[f64; 5]> = (0..times)
                .map(|_| [tool as usize as f64, 40.0, 30.0, 0.0, 0.0])
                .collect();
            liquify_strokes(&img, all, &[], &s, 40.0, 1.0)
        };
        assert_eq!(reach(&img), 50);
        assert!(
            reach(&run(LiquifyTool::Pucker, 5)) < 50,
            "pucker pulls in: {}",
            reach(&run(LiquifyTool::Pucker, 5))
        );
        assert!(
            reach(&run(LiquifyTool::Bloat, 5)) > 50,
            "bloat pushes out: {}",
            reach(&run(LiquifyTool::Bloat, 5))
        );
        // A bar to the right of the middle turns: its tip leaves the row.
        let mut bar = Image::new(80, 60, [0, 0, 0]);
        for x in 40..52 {
            bar.set(x, 30, [255, 255, 255]);
        }
        let tw = liquify_strokes(&bar, all, &[], &[[3.0, 40.0, 30.0, 0.0, 0.0]; 3], 40.0, 1.0);
        assert!(tw.get(50, 30)[0] < 128, "turned off the row");
        // Reconstruct: back toward the original.
        let pushed = liquify_strokes(&img, all, &[], &[[0.0, 40.0, 30.0, 8.0, 0.0]], 40.0, 1.0);
        let back = liquify_strokes(
            &img,
            all,
            &[],
            &[
                [0.0, 40.0, 30.0, 8.0, 0.0],
                [5.0, 40.0, 30.0, 0.0, 0.0],
                [5.0, 40.0, 30.0, 0.0, 0.0],
                [5.0, 40.0, 30.0, 0.0, 0.0],
            ],
            40.0,
            1.0,
        );
        // How much the picture changed in all.
        let diff = |a: &Image| -> u64 {
            a.px.iter()
                .zip(&img.px)
                .map(|(p, q)| {
                    (0..3)
                        .map(|c| (p[c] as i64 - q[c] as i64).unsigned_abs())
                        .sum::<u64>()
                })
                .sum()
        };
        assert!(
            diff(&back) < diff(&pushed) / 2,
            "{} vs {}",
            diff(&back),
            diff(&pushed)
        );
        // Freeze, then push: nothing moves.
        let frozen = liquify_strokes(
            &img,
            all,
            &[],
            &[
                [6.0, 40.0, 30.0, 0.0, 0.0],
                [6.0, 40.0, 30.0, 0.0, 0.0],
                [0.0, 40.0, 30.0, 8.0, 0.0],
            ],
            60.0,
            1.0,
        );
        assert!(
            diff(&frozen) < diff(&pushed) / 4,
            "{} vs {}",
            diff(&frozen),
            diff(&pushed)
        );
        // Forward warp strokes are pushes.
        assert_eq!(
            pushed,
            liquify(&img, all, &[[40.0, 30.0, 8.0, 0.0]], 40.0, 1.0)
        );
    }

    /// UX-182: a push moves a dot along it, less at lower pressure; far
    /// from the brush nothing moves; no pushes change nothing.
    #[test]
    fn liquify_pushes_what_is_under_the_brush() {
        let mut img = Image::new(60, 40, [0, 0, 0]);
        for (x, y) in [(20, 20), (21, 20), (20, 21), (21, 21)] {
            img.set(x, y, [255, 255, 255]);
        }
        img.set(55, 5, [200, 200, 200]);
        let all = img.rect();
        let brightest_x = |o: &Image| (0..60).max_by_key(|&x| o.get(x, 20)[0]).unwrap();
        assert_eq!(liquify(&img, all, &[], 30.0, 1.0), img);
        let full = liquify(&img, all, &[[21.0, 21.0, 10.0, 0.0]], 30.0, 1.0);
        let half = liquify(&img, all, &[[21.0, 21.0, 10.0, 0.0]], 30.0, 0.5);
        assert!(
            brightest_x(&full) >= 26,
            "pushed right: {}",
            brightest_x(&full)
        );
        assert!(
            brightest_x(&half) > 20 && brightest_x(&half) < brightest_x(&full),
            "less at half pressure"
        );
        assert_eq!(full.get(55, 5), [200, 200, 200], "outside the brush");
    }

    /// UX-172: the middle stays; above 0 a point near the edge moves out,
    /// below 0 in; 0 at 100 % changes nothing; pincushion removal leaves
    /// the corners uncovered (background), and scale 150 % fills them.
    #[test]
    fn lens_distortion_moves_edges_not_the_middle() {
        let mut img = Image::new(101, 81, [0, 0, 0]);
        img.set(50, 40, [255, 255, 255]);
        img.set(85, 40, [255, 255, 255]);
        let lit =
            |o: &Image| -> Vec<usize> { (0..o.w).filter(|&x| o.get(x, 40)[0] > 100).collect() };
        assert_eq!(lens_distortion(&img, 0.0, 1.0, [9; 3]), img);
        let out = lens_distortion(&img, 60.0, 1.0, [9; 3]);
        assert!(out.get(50, 40)[0] > 200, "the middle stays");
        assert!(
            lit(&out).iter().any(|&x| x > 85),
            "barrel removal moves it out: {:?}",
            lit(&out)
        );
        let out = lens_distortion(&img, -60.0, 1.0, [9; 3]);
        assert!(
            lit(&out).iter().any(|&x| x > 51 && x < 85),
            "pincushion removal moves it in: {:?}",
            lit(&out)
        );
        assert_eq!(
            out.get(0, 0),
            [9; 3],
            "an uncovered corner is the background"
        );
        let out = lens_distortion(&img, -60.0, 1.5, [9; 3]);
        assert_ne!(out.get(0, 0), [9; 3], "enlarged to fill the frame");
    }

    fn checker() -> Image {
        let mut img = Image::new(60, 40, [0, 0, 0]);
        for y in 0..40 {
            for x in 0..60 {
                img.set(
                    x,
                    y,
                    if (x / 10 + y / 10) % 2 == 0 {
                        [250, 250, 250]
                    } else {
                        [10, 10, 10]
                    },
                );
            }
        }
        img
    }

    /// A made-up street scene: a lit building with windows, a horizon and a
    /// pole, every edge square to the frame.
    fn scene() -> Image {
        let (w, h) = (360, 240);
        let mut img = Image::new(w, h, [200, 215, 235]);
        for y in 150..h {
            for x in 0..w {
                img.set(x, y, [70, 110, 60]);
            }
        }
        for y in 40..150 {
            for x in 60..190 {
                img.set(x, y, [150, 80, 60]);
            }
        }
        for row in 0..4 {
            for col in 0..5 {
                for y in 52 + row * 24..64 + row * 24 {
                    for x in 70 + col * 24..82 + col * 24 {
                        img.set(x, y, [240, 230, 160]);
                    }
                }
            }
        }
        for y in 20..150 {
            for x in 250..256 {
                img.set(x, y, [40, 40, 40]);
            }
        }
        img
    }

    /// Straighten by finding the tilt: a scene turned by a known angle is
    /// detected as needing the opposite turn, and a level one as level.
    #[test]
    fn the_tilt_of_a_picture_is_found() {
        let level = scene();
        assert_eq!(detect_tilt(&level), Some(0.0));
        for turn in [-8.0f32, -3.0, 2.0, 5.5, 11.0] {
            let tilted = straighten(&level, turn, false, [200, 215, 235]);
            let found = detect_tilt(&tilted).unwrap_or_else(|| panic!("no tilt for {turn}"));
            assert!((found + turn).abs() < 0.7, "turned {turn}, found {found}");
        }
        // No straight lines at all: nothing to go by.
        let mut noise = Image::new(200, 150, [0, 0, 0]);
        let mut s = 7u32;
        for y in 0..150 {
            for x in 0..200 {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                noise.set(x, y, [(s >> 24) as u8; 3]);
            }
        }
        assert_eq!(detect_tilt(&noise), None);
        assert_eq!(detect_tilt(&Image::new(4, 4, [9, 9, 9])), None);
    }

    /// G-3: a hazy horizon (a pale sky fading into a busy, leafy land along
    /// a tilted line, a head in front of part of it) has no sharp line for
    /// the edges, but the sky ends along it.
    #[test]
    fn a_hazy_horizon_is_found_by_the_sky() {
        let (w, h) = (600usize, 450usize);
        let mut s = 11u32;
        let mut img = Image::new(w, h, [0, 0, 0]);
        for turn in [-4.0f32, 3.0] {
            let slope = turn.to_radians().tan();
            for y in 0..h {
                for x in 0..w {
                    s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                    let n = (s >> 24) as f32;
                    let line = 170.0 + slope * (x as f32 - w as f32 / 2.0);
                    // 0 in the sky, 1 in the land, a soft haze between.
                    let t = ((y as f32 - line) / 25.0 + 0.5).clamp(0.0, 1.0);
                    let sky = [235.0 - y as f32 * 0.05, 240.0 - y as f32 * 0.04, 250.0];
                    let land = [40.0 + n * 0.45, 70.0 + n * 0.5, 30.0 + n * 0.3];
                    let mut p = [0u8; 3];
                    for c in 0..3 {
                        p[c] = (sky[c] * (1.0 - t) + land[c] * t) as u8;
                    }
                    // A head and shoulders against the sky, right of the middle
                    // (rounded: no straight sides of their own).
                    let (dx, dy) = (x as f32 - 420.0, y as f32 - 190.0);
                    let (bx, by) = (x as f32 - 420.0, y as f32 - 420.0);
                    if dx * dx / 3600.0 + dy * dy / 6400.0 < 1.0
                        || bx * bx / 12100.0 + by * by / 40000.0 < 1.0
                    {
                        p = [200, 170, 140];
                    }
                    img.set(x, y, p);
                }
            }
            let found = sky_tilt(&img).unwrap_or_else(|| panic!("no tilt for {turn}"));
            assert!((found - turn).abs() < 0.7, "leaning {turn}, found {found}");
            let any = detect_tilt(&img).unwrap_or_else(|| panic!("detect: none for {turn}"));
            assert!(
                (any - turn).abs() < 1.0,
                "leaning {turn}, detect found {any}"
            );
        }
        // No sky, nothing from it.
        assert_eq!(sky_tilt(&Image::new(200, 150, [30, 90, 20])), None);
    }

    /// G-4: a turn on the grown canvas leaves four empty triangles, each
    /// whole (a triangle along a side is not cut in two), and only them; no
    /// turn leaves nothing to fill.
    #[test]
    fn the_empty_corners_of_a_turn_are_found() {
        let (w, h) = (300, 200);
        assert!(empty_corners(w, h, 0.0).is_empty());
        let corners = empty_corners(w, h, 5.0);
        assert_eq!(corners.len(), 4);
        let turned = straighten(&Image::new(w, h, [255; 3]), 5.0, false, [0, 0, 0]);
        let (ow, oh) = (turned.w, turned.h);
        assert!(ow > w && oh > h, "the canvas grows");
        for m in &corners {
            assert_eq!((m.w, m.h), (ow, oh));
            assert_eq!(m.data[(oh / 2) * ow + ow / 2], 0, "not the middle");
        }
        // Each triangle is one region, however far it runs: from each
        // canvas corner, the dark run up or down its column is all in the
        // mask that holds that corner (one of them passes the middle).
        let dark = |x: usize, y: usize| turned.px[y * ow + x][0] < 128;
        let mut past_middle = false;
        for (x, y0, down) in [
            (0, 0, true),
            (ow - 1, 0, true),
            (0, oh - 1, false),
            (ow - 1, oh - 1, false),
        ] {
            let m = corners
                .iter()
                .find(|m| m.data[y0 * ow + x] == 255)
                .expect("a corner is in a mask");
            let mut y = y0;
            while dark(x, y) {
                assert_eq!(
                    m.data[y * ow + x],
                    255,
                    "({x}, {y}) is in its corner's mask"
                );
                past_middle |= if down { y > oh / 2 } else { y < oh / 2 };
                if (down && y + 1 == oh) || (!down && y == 0) {
                    break;
                }
                y = if down { y + 1 } else { y - 1 };
            }
        }
        assert!(past_middle, "a triangle runs past the middle of a side");
        // Every pixel the turn left dark is in some mask.
        for i in 0..ow * oh {
            if turned.px[i][0] < 128 {
                assert!(
                    corners.iter().any(|m| m.data[i] == 255),
                    "pixel {i} left out"
                );
            }
        }
    }

    /// #673: on real photos with long straight lines (a house's walls, a
    /// cathedral, a skyline), turned by a known angle and cropped (so no
    /// border gives the angle away), the turn is found within a degree of
    /// the photo's own reading. The detector of 2026-11-18 found none.
    #[test]
    fn the_tilt_of_a_real_photo_is_found() {
        use crate::engine::samples::SAMPLES;
        let mut tried = 0;
        for s in SAMPLES.iter().filter(|s| {
            ["Bavaria", "Notre-Dame", "Shanghai"]
                .iter()
                .any(|w| s.title.contains(w))
        }) {
            let photo = crate::formats::load_bytes(s.bytes, None).unwrap();
            let photo = crate::ops::transform::resize(&photo, 800, 800 * photo.h / photo.w);
            let own = detect_tilt(&photo).unwrap_or_else(|| panic!("{}: no reading", s.title));
            assert!(own.abs() < 1.0, "{}: reads {own}", s.title);
            for turn in [-4.5f32, 3.0] {
                tried += 1;
                let tilted = straighten(&photo, turn, true, [0, 0, 0]);
                let found =
                    detect_tilt(&tilted).unwrap_or_else(|| panic!("{}: none for {turn}", s.title));
                assert!(
                    (found - own + turn).abs() < 1.0,
                    "{}: turned {turn}, found {found} (own {own})",
                    s.title
                );
            }
        }
        assert_eq!(tried, 6);
    }

    #[test]
    fn no_turn_is_a_plain_crop() {
        let img = checker();
        let out = rotated_crop(&img, 30.0, 20.0, 20, 10, 0.0, [255, 0, 0]);
        assert_eq!(
            out,
            crate::ops::transform::clip(
                &img,
                crate::core::Rect {
                    x: 20,
                    y: 15,
                    w: 20,
                    h: 10
                }
            )
            .unwrap()
        );
        assert_eq!(straighten(&img, 0.0, true, [255, 0, 0]), img);
    }

    #[test]
    fn inscribed_rectangle_is_exact() {
        assert!((inscribed_scale(100.0, 100.0, 0.0) - 1.0).abs() < 1e-6);
        // A square turned 45° holds a square 1/√2 its size.
        assert!(
            (inscribed_scale(100.0, 100.0, 45.0) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5
        );
        assert!(
            (inscribed_scale(100.0, 50.0, -10.0) - inscribed_scale(100.0, 50.0, 10.0)).abs() < 1e-6
        );
    }

    /// Mean absolute Laplacian over the central half.
    fn edge_energy(img: &Image) -> f64 {
        let (w, h) = (img.w, img.h);
        let mut sum = 0f64;
        let mut n = 0;
        for y in h / 4..3 * h / 4 {
            for x in w / 4..3 * w / 4 {
                let g = |x: usize, y: usize| img.get(x, y)[1] as f64;
                sum +=
                    (4.0 * g(x, y) - g(x - 1, y) - g(x + 1, y) - g(x, y - 1) - g(x, y + 1)).abs();
                n += 1;
            }
        }
        sum / n as f64
    }

    /// G-1: straightening keeps the detail (bilinear kept ~65 %).
    #[test]
    fn straighten_keeps_the_fine_detail() {
        // Detail at all scales: a deterministic pattern of soft stripes.
        let (w, h) = (240, 180);
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f64, y as f64);
                let v = 128.0
                    + 50.0 * (fx * 0.9).sin() * (fy * 0.7).cos()
                    + 40.0 * ((fx + fy) * 0.45).sin();
                img.set(x, y, [v as u8; 3]);
            }
        }
        let before = edge_energy(&img);
        let turned = straighten(&img, 7.0, true, [0; 3]);
        let after = edge_energy(&turned);
        let kept = after / before;
        eprintln!("straighten kept {:.0} % of the edge energy", kept * 100.0);
        assert!(kept > 0.85, "kept {kept:.2}");
        let rot = crate::ops::transform::rotate(&img, 7.0, [0; 3]).unwrap();
        let kept = edge_energy(&rot) / before;
        eprintln!("rotate kept {:.0} %", kept * 100.0);
        assert!(kept > 0.85, "rotate kept {kept:.2}");
    }

    #[test]
    fn straightened_and_cropped_has_no_empty_corners() {
        let img = Image::new(80, 50, [90, 120, 150]);
        for deg in [-30.0, -7.5, 3.0, 12.0, 44.0] {
            let out = straighten(&img, deg, true, [255, 0, 0]);
            assert!(out.w < 80 && out.h < 50);
            let ratio = out.w as f32 / out.h as f32;
            assert!((ratio - 1.6).abs() < 0.08, "{deg}: {ratio}");
            assert!(
                out.px.iter().all(|p| p[0] < 200),
                "{deg}: no background shows"
            );
        }
        let grown = straighten(&img, 30.0, false, [255, 0, 0]);
        assert!(grown.w > 80 && grown.get(0, 0) == [255, 0, 0]);
    }

    #[test]
    fn homography_maps_the_corners() {
        let from = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let to = [[2.0, 1.0], [9.0, 0.0], [12.0, 11.0], [-1.0, 9.0]];
        let h = homography(from, to).unwrap();
        for k in 0..4 {
            let (x, y) = apply_h(&h, from[k][0], from[k][1]);
            assert!((x - to[k][0]).abs() < 1e-9 && (y - to[k][1]).abs() < 1e-9);
        }
        assert!(homography(from, [[0.0, 0.0]; 4]).is_none());
    }

    #[test]
    fn a_skewed_document_comes_out_square() {
        // A white square drawn as a trapezoid on gray.
        let mut img = Image::new(100, 100, [80, 80, 80]);
        let quad = [[30.0, 20.0], [70.0, 20.0], [85.0, 80.0], [15.0, 80.0]];
        for y in 20..80 {
            let t = (y as f64 - 20.0) / 60.0;
            let (l, r) = (30.0 - 15.0 * t, 70.0 + 15.0 * t);
            for x in l.ceil() as usize..r.floor() as usize {
                img.set(x, y, [250, 250, 250]);
            }
        }
        let out = warp_quad(&img, quad, 40, 40, [0, 0, 0]).unwrap();
        let white = out.px.iter().filter(|p| p[0] > 200).count();
        assert!(white as f32 > 0.9 * 1600.0, "{white} of 1600 white");
    }

    #[test]
    fn keystone_zero_changes_nothing_and_corrects_converging_lines() {
        let img = Image::new(40, 30, [10, 20, 30]);
        assert_eq!(keystone(&img, 0.0, 0.0, [0, 0, 0]), img);
        // Two lines converging toward the top become parallel.
        let mut img = Image::new(100, 100, [0, 0, 0]);
        for y in 0..100 {
            let t = y as f64 / 100.0; // 0 at top
            let (l, r) = (20.0 - 10.0 * t, 80.0 + 10.0 * t);
            img.set(l as usize, y, [255, 255, 255]);
            img.set(r as usize, y, [255, 255, 255]);
        }
        // Width 60 at the top, 80 at the bottom: the top edge of the region
        // must shrink to 75 %, 12.5 px each side, which is 12.5 / 0.3.
        let out = keystone(&img, 12.5 / 0.3, 0.0, [0, 0, 0]);
        let span = |y: usize| {
            let xs: Vec<usize> = (0..100).filter(|&x| out.get(x, y)[0] > 100).collect();
            xs.last().copied().unwrap_or(0) as i64 - xs.first().copied().unwrap_or(0) as i64
        };
        assert!(
            (span(10) - span(90)).abs() <= 3,
            "top {} bottom {}",
            span(10),
            span(90)
        );
    }

    #[test]
    fn quarter_turn_matches_a_rotation() {
        let mut img = Image::new(4, 2, [0, 0, 0]);
        img.set(0, 0, [255, 0, 0]);
        // 90° counter-clockwise: the top-left goes to the bottom-left.
        let out = rotated_crop(&img, 2.0, 1.0, 2, 4, 90.0, [0, 0, 0]);
        assert_eq!(out.get(0, 3), [255, 0, 0]);
    }
}
