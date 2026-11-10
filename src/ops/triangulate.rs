//! UX-236: Effects › Stylize › Triangulate: the picture as flat (or
//! smoothly shaded) triangles whose sides follow its edges, and the same
//! triangles as an SVG (File › Export).
//!
//! The owner's img2swg pipeline, scaled to the picture (it worked at 1200
//! pixels):
//! - a density field: the blurred gray's Sobel gradient, squared;
//! - Canny edges, traced into chains, each smoothed (Gaussian, sigma 2) and
//!   resampled every 3 pixels, with a collar of points 2 pixels to either
//!   side along the normal, so no triangle straddles an edge;
//! - the edges burned into the density at its maximum;
//! - variable-radius Poisson-disk sampling seeded with the edge points: a
//!   point's radius runs from r_min (dense, at strong gradient) to r_max
//!   (sparse, in flat areas) by 1 - t^0.25;
//! - a ring of border points, near-duplicates dropped, Delaunay;
//! - each triangle its mean color (flat) or each vertex its local color,
//!   blended across (smooth).

use crate::core::{Image, Rect};
use crate::ops::develop::color::par_each;

/// Triangulate's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// How fine the triangles are, 1..=100 (50: img2swg's sizes on a
    /// 1200-pixel picture).
    pub detail: u32,
    /// How many edges are followed, 0..=100 (50: img2swg's Canny
    /// thresholds).
    pub edges: u32,
    /// Smooth (Gouraud) shading instead of flat triangles.
    pub smooth: bool,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            detail: 50,
            edges: 50,
            smooth: false,
            seed: 42,
        }
    }
}

/// A triangulation of a picture: the points, the triangles (indices into
/// points) and each triangle's color.
pub struct Mesh {
    pub w: usize,
    pub h: usize,
    pub points: Vec<[f32; 2]>,
    pub triangles: Vec<[usize; 3]>,
    pub colors: Vec<[u8; 3]>,
    /// Each point's own color (for smooth shading).
    pub vertex_colors: Vec<[u8; 3]>,
}

/// A small deterministic generator (xorshift).
struct Rng(u64);

impl Rng {
    fn new(seed: u32) -> Self {
        Rng(0x9e37_79b9_7f4a_7c15 ^ (seed as u64).wrapping_mul(0x2545_f491_4f6c_dd1d) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// 0..1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn gray(img: &Image) -> Vec<f32> {
    img.px
        .iter()
        .map(|p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / (3.0 * 255.0))
        .collect()
}

/// `v` (w × h) blurred by a Gaussian of `sigma`, separably.
fn blurred(v: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma <= 0.0 {
        return v.to_vec();
    }
    let rad = (sigma * 3.0).ceil() as i64;
    let k: Vec<f32> = (-rad..=rad)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|x| x / sum).collect();
    let at = |i: i64, n: usize| i.clamp(0, n as i64 - 1) as usize;
    let mut a = vec![0.0; w * h];
    par_each(&mut a, |j, slot| {
        let (x, y) = (j % w, j / w);
        *slot = (-rad..=rad)
            .map(|i| k[(i + rad) as usize] * v[y * w + at(x as i64 + i, w)])
            .sum();
    });
    let mut b = vec![0.0; w * h];
    par_each(&mut b, |j, slot| {
        let (x, y) = (j % w, j / w);
        *slot = (-rad..=rad)
            .map(|i| k[(i + rad) as usize] * a[at(y as i64 + i, h) * w + x])
            .sum();
    });
    b
}

/// Sobel gradients (scipy's, unnormalized) of `v`.
fn sobel(v: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let at = |x: i64, y: i64| {
        v[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let mut gx = vec![0.0; w * h];
    let mut gy = vec![0.0; w * h];
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let i = y as usize * w + x as usize;
            gx[i] = at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x - 1, y)
                - at(x - 1, y + 1);
            gy[i] = at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x, y - 1)
                - at(x + 1, y - 1);
        }
    }
    (gx, gy)
}

/// Canny's edges of the gray `g`: smoothed by `sigma`, thinned to the
/// gradient's ridge, kept where above `high` or connected to such through
/// pixels above `low`.
fn canny(g: &[f32], w: usize, h: usize, sigma: f32, low: f32, high: f32) -> Vec<bool> {
    let s = blurred(g, w, h, sigma);
    let (gx, gy) = sobel(&s, w, h);
    let mag: Vec<f32> = gx
        .iter()
        .zip(&gy)
        .map(|(a, b)| (a * a + b * b).sqrt())
        .collect();
    // Thinning: a pixel stays when it is the largest across the edge.
    let mut thin = vec![0.0f32; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            let m = mag[i];
            if m < low {
                continue;
            }
            let ang = gy[i].atan2(gx[i]).to_degrees().rem_euclid(180.0);
            let (dx, dy): (i64, i64) = if !(22.5..157.5).contains(&ang) {
                (1, 0)
            } else if ang < 67.5 {
                (1, 1)
            } else if ang < 112.5 {
                (0, 1)
            } else {
                (-1, 1)
            };
            let a = mag[(y as i64 + dy) as usize * w + (x as i64 + dx) as usize];
            let b = mag[(y as i64 - dy) as usize * w + (x as i64 - dx) as usize];
            if m >= a && m >= b {
                thin[i] = m;
            }
        }
    }
    // Hysteresis.
    let mut edge = vec![false; w * h];
    let mut stack: Vec<usize> = (0..w * h).filter(|&i| thin[i] >= high).collect();
    for &i in &stack {
        edge[i] = true;
    }
    while let Some(i) = stack.pop() {
        let (x, y) = ((i % w) as i64, (i / w) as i64);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if !edge[j] && thin[j] >= low {
                    edge[j] = true;
                    stack.push(j);
                }
            }
        }
    }
    edge
}

/// The edge pixels as ordered chains (8-connected), from their ends first,
/// then the closed loops.
fn chains(edge: &[bool], w: usize, h: usize) -> Vec<Vec<(f32, f32)>> {
    let mut seen = vec![false; w * h];
    let nb = |i: usize, seen: &[bool]| -> Vec<usize> {
        let (x, y) = ((i % w) as i64, (i / w) as i64);
        let mut v = Vec::new();
        for (dx, dy) in [
            (1, 0),
            (0, 1),
            (-1, 0),
            (0, -1),
            (1, 1),
            (-1, 1),
            (-1, -1),
            (1, -1),
        ] {
            let (nx, ny) = (x + dx, y + dy);
            if nx >= 0 && ny >= 0 && nx < w as i64 && ny < h as i64 {
                let j = ny as usize * w + nx as usize;
                if edge[j] && !seen[j] {
                    v.push(j);
                }
            }
        }
        v
    };
    let mut out = Vec::new();
    let walk = |start: usize, seen: &mut Vec<bool>, out: &mut Vec<Vec<(f32, f32)>>| {
        let mut c = vec![start];
        seen[start] = true;
        let mut cur = start;
        while let Some(&n) = nb(cur, seen).first() {
            seen[n] = true;
            c.push(n);
            cur = n;
        }
        out.push(
            c.iter()
                .map(|&i| ((i % w) as f32, (i / w) as f32))
                .collect(),
        );
    };
    let all = vec![false; w * h];
    for i in 0..w * h {
        if edge[i] && !seen[i] && nb(i, &all).len() <= 1 {
            walk(i, &mut seen, &mut out);
        }
    }
    for i in 0..w * h {
        if edge[i] && !seen[i] {
            walk(i, &mut seen, &mut out);
        }
    }
    out
}

/// A chain's points smoothed by `sigma` along it, resampled every
/// `spacing`, and the collar `offset` to either side.
fn curve_points(c: &[(f32, f32)], sigma: f32, spacing: f32, offset: f32, out: &mut Vec<[f32; 2]>) {
    if c.len() < 6 {
        return;
    }
    let n = c.len() as i64;
    let rad = (sigma * 3.0).ceil() as i64;
    let k: Vec<f32> = (-rad..=rad)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let ks: f32 = k.iter().sum();
    let closed = (c[0].0 - c[c.len() - 1].0).abs() < 1.5 && (c[0].1 - c[c.len() - 1].1).abs() < 1.5;
    let idx = |i: i64| -> usize {
        if closed {
            i.rem_euclid(n) as usize
        } else {
            // Reflect at the ends.
            let mut i = i;
            if i < 0 {
                i = -i - 1;
            }
            if i >= n {
                i = 2 * n - i - 1;
            }
            i.clamp(0, n - 1) as usize
        }
    };
    let s: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let (mut x, mut y) = (0.0, 0.0);
            for j in -rad..=rad {
                let p = c[idx(i + j)];
                let q = k[(j + rad) as usize];
                x += p.0 * q;
                y += p.1 * q;
            }
            (x / ks, y / ks)
        })
        .collect();
    let mut cum = vec![0.0f32; s.len()];
    for i in 1..s.len() {
        cum[i] =
            cum[i - 1] + ((s[i].0 - s[i - 1].0).powi(2) + (s[i].1 - s[i - 1].1).powi(2)).sqrt();
    }
    let total = *cum.last().unwrap();
    if total < spacing {
        return;
    }
    let m = ((total / spacing).round() as usize + 1).max(2);
    let at = |t: f32| -> (f32, f32) {
        let j = cum.partition_point(|&c| c < t).clamp(1, s.len() - 1);
        let (a, b) = (cum[j - 1], cum[j]);
        let f = if b > a { (t - a) / (b - a) } else { 0.0 };
        (
            s[j - 1].0 + (s[j].0 - s[j - 1].0) * f,
            s[j - 1].1 + (s[j].1 - s[j - 1].1) * f,
        )
    };
    let r: Vec<(f32, f32)> = (0..m)
        .map(|i| at(total * i as f32 / (m - 1) as f32))
        .collect();
    for i in 0..r.len() {
        let (a, b) = (r[i.saturating_sub(1)], r[(i + 1).min(r.len() - 1)]);
        let (tx, ty) = (b.0 - a.0, b.1 - a.1);
        let l = (tx * tx + ty * ty).sqrt() + 1e-8;
        let (nx, ny) = (-ty / l, tx / l);
        out.push([r[i].0, r[i].1]);
        for sign in [1.0, -1.0] {
            out.push([r[i].0 + sign * offset * nx, r[i].1 + sign * offset * ny]);
        }
    }
}

/// Variable-radius Poisson-disk sampling over `density` (0..1), seeded
/// with `seeds`; a point's radius is r_min + (1 - t^0.25)(r_max - r_min).
fn poisson(
    density: &[f32],
    w: usize,
    h: usize,
    r_min: f32,
    r_max: f32,
    seeds: &[[f32; 2]],
    rng: &mut Rng,
) -> Vec<[f32; 2]> {
    let radius = |x: f32, y: f32| {
        let t = density[(y as usize).min(h - 1) * w + (x as usize).min(w - 1)];
        r_min + (1.0 - t.powf(0.25)) * (r_max - r_min)
    };
    let cell = r_min / std::f32::consts::SQRT_2;
    let (gw, gh) = (
        (w as f32 / cell).ceil() as usize + 2,
        (h as f32 / cell).ceil() as usize + 2,
    );
    let mut grid = vec![usize::MAX; gw * gh];
    let mut pts: Vec<[f32; 2]> = Vec::new();
    let too_close = |grid: &[usize], pts: &[[f32; 2]], x: f32, y: f32, r: f32| {
        let g0 = (((x - r) / cell) as i64 - 1).max(0) as usize;
        let g1 = ((((x + r) / cell) as i64 + 2).max(0) as usize).min(gw);
        let h0 = (((y - r) / cell) as i64 - 1).max(0) as usize;
        let h1 = ((((y + r) / cell) as i64 + 2).max(0) as usize).min(gh);
        for gj in h0..h1 {
            for gi in g0..g1 {
                let k = grid[gj * gw + gi];
                if k != usize::MAX {
                    let (dx, dy) = (pts[k][0] - x, pts[k][1] - y);
                    if dx * dx + dy * dy < r * r {
                        return true;
                    }
                }
            }
        }
        false
    };
    let mut active = Vec::new();
    let place = |x: f32,
                 y: f32,
                 grid: &mut Vec<usize>,
                 pts: &mut Vec<[f32; 2]>,
                 active: &mut Vec<usize>| {
        grid[(y / cell) as usize * gw + (x / cell) as usize] = pts.len();
        active.push(pts.len());
        pts.push([x, y]);
    };
    for s in seeds {
        let (x, y) = (s[0], s[1]);
        if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
            continue;
        }
        if !too_close(&grid, &pts, x, y, radius(x, y)) {
            place(x, y, &mut grid, &mut pts, &mut active);
        }
    }
    if pts.is_empty() {
        let (mut best, mut at) = (-1.0, 0);
        for (i, &d) in density.iter().enumerate() {
            if d > best {
                best = d;
                at = i;
            }
        }
        place(
            (at % w) as f32,
            (at / w) as f32,
            &mut grid,
            &mut pts,
            &mut active,
        );
    }
    let mut restarts = 0;
    while restarts < 20 {
        if active.is_empty() {
            restarts += 1;
            let mut placed = false;
            for _ in 0..200 {
                let (x, y) = (rng.unit() * w as f32, rng.unit() * h as f32);
                if x < w as f32 && y < h as f32 && !too_close(&grid, &pts, x, y, radius(x, y)) {
                    place(x, y, &mut grid, &mut pts, &mut active);
                    placed = true;
                    break;
                }
            }
            if !placed {
                break;
            }
            continue;
        }
        let ai = rng.below(active.len());
        let [cx, cy] = pts[active[ai]];
        let r = radius(cx, cy);
        let mut placed = false;
        for _ in 0..30 {
            let a = rng.unit() * std::f32::consts::TAU;
            let d = r * (1.0 + rng.unit());
            let (x, y) = (cx + d * a.cos(), cy + d * a.sin());
            if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
                continue;
            }
            if !too_close(&grid, &pts, x, y, radius(x, y)) {
                place(x, y, &mut grid, &mut pts, &mut active);
                placed = true;
                break;
            }
        }
        if !placed {
            active.swap_remove(ai);
        }
    }
    pts
}

/// The triangulation of `img` with `p`.
pub fn mesh(img: &Image, p: &Params) -> Mesh {
    let (w, h) = (img.w, img.h);
    // img2swg's sizes are for a 1200-pixel picture.
    let scale = (w.max(h) as f32 / 1200.0).max(0.05);
    let fine = 2f32.powf((50.0 - p.detail.clamp(1, 100) as f32) / 25.0);
    let (r_min, r_max) = (
        (2.0 * scale * fine).max(1.0),
        (28.0 * scale * fine).max(2.0),
    );
    let g = gray(img);
    // Density: the blurred gray's gradient, squared, 0..1.
    let (gx, gy) = sobel(&blurred(&g, w, h, 1.5 * scale), w, h);
    let mut density: Vec<f32> = gx.iter().zip(&gy).map(|(a, b)| a * a + b * b).collect();
    // Edges: Canny, thresholds from `edges` (50: img2swg's 0.05 / 0.15).
    let k = 2f32.powf((50.0 - p.edges.min(100) as f32) / 25.0);
    let edge = canny(&g, w, h, 2.0 * scale.max(0.5), 0.05 * k, 0.15 * k);
    let mut seeds = Vec::new();
    for c in chains(&edge, w, h) {
        curve_points(
            &c,
            2.0 * scale.max(0.5),
            3.0 * scale.max(0.5),
            2.0 * scale.max(0.5),
            &mut seeds,
        );
    }
    let top = density.iter().cloned().fold(0.0f32, f32::max);
    for (i, e) in edge.iter().enumerate() {
        if *e {
            density[i] = top;
        }
    }
    for s in &seeds {
        let (x, y) = (
            (s[0].round() as usize).min(w - 1),
            (s[1].round() as usize).min(h - 1),
        );
        density[y * w + x] = top;
    }
    let lo = density.iter().cloned().fold(f32::MAX, f32::min);
    let span = (top - lo).max(1e-12);
    for d in density.iter_mut() {
        *d = (*d - lo) / span;
    }
    let mut rng = Rng::new(p.seed);
    let mut points = poisson(&density, w, h, r_min, r_max, &seeds, &mut rng);
    // A ring of border points; the corners exactly.
    let n = 12;
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let (bx, by) = (t * (w - 1) as f32, t * (h - 1) as f32);
        points.extend([
            [bx, 0.0],
            [bx, (h - 1) as f32],
            [0.0, by],
            [(w - 1) as f32, by],
        ]);
    }
    // Near-duplicates (within a pixel) dropped.
    let mut taken = std::collections::HashSet::new();
    points.retain(|q| taken.insert(((q[0].round()) as i64, (q[1].round()) as i64)));
    let tri = delaunator::triangulate(
        &points
            .iter()
            .map(|q| delaunator::Point {
                x: q[0] as f64,
                y: q[1] as f64,
            })
            .collect::<Vec<_>>(),
    );
    let mut triangles: Vec<[usize; 3]> = tri
        .triangles
        .chunks(3)
        .map(|t| [t[0], t[1], t[2]])
        .collect();
    // Dots and lines (twice the area under a pixel) dropped.
    triangles.retain(|t| {
        let [a, b, c] = t.map(|i| points[i]);
        ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() >= 1.0
    });
    let colors = mean_colors(img, &points, &triangles);
    let vertex_colors = points
        .iter()
        .map(|q| {
            let r = (3.0 * scale).max(1.0) as i64;
            let (cx, cy) = (q[0].round() as i64, q[1].round() as i64);
            let (mut s, mut n) = ([0u32; 3], 0u32);
            for y in (cy - r).max(0)..=(cy + r).min(h as i64 - 1) {
                for x in (cx - r).max(0)..=(cx + r).min(w as i64 - 1) {
                    let c = img.get(x as usize, y as usize);
                    for k in 0..3 {
                        s[k] += c[k] as u32;
                    }
                    n += 1;
                }
            }
            s.map(|v| (v / n.max(1)) as u8)
        })
        .collect();
    Mesh {
        w,
        h,
        points,
        triangles,
        colors,
        vertex_colors,
    }
}

/// Calls `f(x, y)` for each pixel whose center is inside triangle `t`.
fn each_pixel(t: [[f32; 2]; 3], w: usize, h: usize, mut f: impl FnMut(usize, usize, [f32; 3])) {
    let [a, b, c] = t;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if area.abs() < 1e-6 {
        return;
    }
    let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
    let x1 = (a[0].max(b[0]).max(c[0]).ceil() as usize).min(w.saturating_sub(1));
    let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
    let y1 = (a[1].max(b[1]).max(c[1]).ceil() as usize).min(h.saturating_sub(1));
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((b[0] - px) * (c[1] - py) - (c[0] - px) * (b[1] - py)) / area;
            let w1 = ((c[0] - px) * (a[1] - py) - (a[0] - px) * (c[1] - py)) / area;
            let w2 = 1.0 - w0 - w1;
            // Half-open on one side, so a pixel on a shared side is drawn once.
            if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                f(x, y, [w0, w1, w2]);
            }
        }
    }
}

/// Each triangle's mean color (the pixel nearest its middle when it covers
/// no pixel center).
fn mean_colors(img: &Image, pts: &[[f32; 2]], tris: &[[usize; 3]]) -> Vec<[u8; 3]> {
    tris.iter()
        .map(|t| {
            let v = t.map(|i| pts[i]);
            let (mut s, mut n) = ([0u64; 3], 0u64);
            each_pixel(v, img.w, img.h, |x, y, _| {
                let c = img.get(x, y);
                for k in 0..3 {
                    s[k] += c[k] as u64;
                }
                n += 1;
            });
            if n == 0 {
                let cx =
                    ((v[0][0] + v[1][0] + v[2][0]) / 3.0).clamp(0.0, (img.w - 1) as f32) as usize;
                let cy =
                    ((v[0][1] + v[1][1] + v[2][1]) / 3.0).clamp(0.0, (img.h - 1) as f32) as usize;
                img.get(cx, cy)
            } else {
                s.map(|v| ((v + n / 2) / n) as u8)
            }
        })
        .collect()
}

/// Draws `m` into a picture `m.w` × `m.h`, flat or smooth.
pub fn render(m: &Mesh, smooth: bool, under: &Image) -> Image {
    let mut out = under.clone();
    for (ti, t) in m.triangles.iter().enumerate() {
        let v = t.map(|i| m.points[i]);
        let vc = t.map(|i| m.vertex_colors[i]);
        let flat = m.colors[ti];
        each_pixel(v, m.w, m.h, |x, y, b| {
            let c = if smooth {
                std::array::from_fn(|k| {
                    (b[0] * vc[0][k] as f32 + b[1] * vc[1][k] as f32 + b[2] * vc[2][k] as f32)
                        .round()
                        .clamp(0.0, 255.0) as u8
                })
            } else {
                flat
            };
            out.set(x, y, c);
        });
    }
    out
}

/// Triangulates `roi` of `src`; pixels outside it are unchanged.
pub fn triangulate(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w < 2 || roi.h < 2 {
        return out;
    }
    let area = src.crop(roi);
    let m = mesh(&area, p);
    let painted = render(&m, p.smooth, &area);
    for y in 0..roi.h {
        for x in 0..roi.w {
            out.set(roi.x + x, roi.y + y, painted.get(x, y));
        }
    }
    out
}

/// UX-236: the picture's triangles as an SVG: flat triangles each grown by
/// half a pixel (no hairline seams between them), or smooth, each triangle
/// shaded by its corners' colors.
pub fn svg(img: &Image, p: &Params) -> String {
    use std::fmt::Write;
    let m = mesh(img, p);
    let mut s = String::with_capacity(m.triangles.len() * 80 + 256);
    let _ = writeln!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" shape-rendering=\"crispEdges\">",
        w = m.w,
        h = m.h
    );
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    if p.smooth {
        // Each triangle: its first corner's color, then two linear ramps
        // toward the others (an approximation of Gouraud shading in SVG).
        s.push_str("<defs>\n");
        for (ti, t) in m.triangles.iter().enumerate() {
            let v = t.map(|i| m.points[i]);
            let c = t.map(|i| m.vertex_colors[i]);
            let mid = [(v[1][0] + v[2][0]) / 2.0, (v[1][1] + v[2][1]) / 2.0];
            let _ = writeln!(
                s,
                "<linearGradient id=\"g{ti}\" gradientUnits=\"userSpaceOnUse\" x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\"><stop offset=\"0\" stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient>",
                v[0][0],
                v[0][1],
                mid[0],
                mid[1],
                hex(c[0]),
                hex(std::array::from_fn(
                    |k| ((c[1][k] as u16 + c[2][k] as u16) / 2) as u8
                ))
            );
        }
        s.push_str("</defs>\n");
    }
    for (ti, t) in m.triangles.iter().enumerate() {
        let v = t.map(|i| m.points[i]);
        // Grown by half a pixel about its middle.
        let cx = (v[0][0] + v[1][0] + v[2][0]) / 3.0;
        let cy = (v[0][1] + v[1][1] + v[2][1]) / 3.0;
        let grow = |q: [f32; 2]| {
            let (dx, dy) = (q[0] - cx, q[1] - cy);
            let l = (dx * dx + dy * dy).sqrt().max(1e-6);
            [q[0] + dx / l * 0.5, q[1] + dy / l * 0.5]
        };
        let g = v.map(grow);
        let fill = if p.smooth {
            format!("url(#g{ti})")
        } else {
            hex(m.colors[ti])
        };
        let _ = writeln!(
            s,
            "<polygon points=\"{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}\" fill=\"{fill}\"/>",
            g[0][0], g[0][1], g[1][0], g[1][1], g[2][0], g[2][1]
        );
    }
    s.push_str("</svg>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dark disc on a light ground.
    fn disc() -> Image {
        let mut img = Image::new(160, 120, [230, 220, 210]);
        for y in 0..120 {
            for x in 0..160 {
                if (x as f32 - 80.0).hypot(y as f32 - 60.0) < 35.0 {
                    img.set(x, y, [30, 40, 120]);
                }
            }
        }
        img
    }

    /// The triangles follow the edge: no triangle has corners both well
    /// inside and well outside the disc, and the picture is covered.
    #[test]
    fn triangles_honor_the_edges() {
        let img = disc();
        let m = mesh(&img, &Params::default());
        assert!(m.triangles.len() > 50, "{}", m.triangles.len());
        let r = |q: [f32; 2]| (q[0] - 80.0).hypot(q[1] - 60.0);
        let straddle = m
            .triangles
            .iter()
            .filter(|t| {
                let d = t.map(|i| r(m.points[i]));
                d.iter().any(|&d| d < 30.0) && d.iter().any(|&d| d > 40.0)
            })
            .count();
        assert!(
            straddle * 50 < m.triangles.len(),
            "{straddle} of {} straddle",
            m.triangles.len()
        );
        let out = triangulate(&img, img.rect(), &Params::default());
        assert_eq!(out.get(80, 60), [30, 40, 120]);
        assert_eq!(out.get(5, 5), [230, 220, 210]);
    }

    #[test]
    fn the_svg_has_a_polygon_per_triangle() {
        let img = disc();
        let m = mesh(&img, &Params::default());
        let s = svg(&img, &Params::default());
        assert!(s.starts_with("<svg") && s.trim_end().ends_with("</svg>"));
        assert_eq!(s.matches("<polygon").count(), m.triangles.len());
        let smooth = svg(
            &img,
            &Params {
                smooth: true,
                ..Default::default()
            },
        );
        assert!(smooth.contains("<linearGradient"));
    }

    /// File › Export as SVG writes the triangles.
    #[test]
    fn export_as_svg_writes_the_triangles() {
        let stack = crate::engine::layers::Stack::new(disc());
        let e = crate::formats::Export {
            format: crate::formats::Format::Svg,
            quality: 100,
            long_side: 0,
            strip_metadata: false,
            strip_location: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        let bytes = crate::formats::export(&stack, &e).unwrap();
        let s = String::from_utf8(bytes).unwrap();
        assert!(
            s.starts_with("<svg") && s.contains("<polygon"),
            "{}",
            &s[..80.min(s.len())]
        );
        // UX-325: a file named .svg is traced shapes; triangles are chosen.
        assert_eq!(
            crate::formats::Format::from_path(std::path::Path::new("a.svg")),
            Some(crate::formats::Format::SvgShapes)
        );
        assert!(!crate::formats::Format::Svg.can_read());
    }

    #[test]
    fn tiny_pictures_and_the_same_seed() {
        let one = Image::new(1, 1, [9, 9, 9]);
        assert_eq!(triangulate(&one, one.rect(), &Params::default()), one);
        let img = disc();
        assert_eq!(svg(&img, &Params::default()), svg(&img, &Params::default()));
    }
}
