//! UX-212: Mosaic tiles, generated: as Photoshop's Filter › Texture ›
//! Mosaic Tiles (Tile Size, Grout Width, Lighten Grout), laid the way a
//! mosaicist lays tesserae: squarish tiles in courses that turn to follow
//! the picture's edges, each the picture's color under it, set in grout,
//! no two alike and nothing repeating.
//!
//! The courses follow a direction field from the picture's smoothed
//! structure tensor (flat areas keep level courses); the tiles are the
//! cells of jittered centers under a square (L∞) distance turned to that
//! field, a little larger or smaller each; grout fills between cells; a
//! tile's face is its cell's mean color, slightly varied, and gently
//! beveled under light from the upper left.

use super::craquelure::{hash, unit};
use crate::core::{Image, Rect};
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Tile Size, pixels (2..100).
    pub tile: u32,
    /// Grout Width, pixels (1..15).
    pub grout: u32,
    /// Lighten Grout (0..10): 0 dark grout, 10 white.
    pub lighten: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            tile: 18,
            grout: 2,
            lighten: 9,
            seed: 1,
        }
    }
}

fn luma(p: [u8; 3]) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// The courses' direction (radians) on a grid of `s` pixels over the
/// area: across the iso-lines of the distance to the picture's edges, so
/// rows of tiles run along the edges and echo them outward (Hausner's
/// decorative mosaics). With no edges, level courses.
fn directions(src: &Image, roi: Rect, s: usize) -> (Vec<f32>, usize, usize) {
    let (gw, gh) = (roi.w.div_ceil(s), roi.h.div_ceil(s));
    // The grey of each cell.
    let mut g = vec![0f32; gw * gh];
    for cy in 0..gh {
        for cx in 0..gw {
            let (x0, y0) = (roi.x + cx * s, roi.y + cy * s);
            let (x1, y1) = ((x0 + s).min(roi.x + roi.w), (y0 + s).min(roi.y + roi.h));
            let mut sum = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += luma(src.get(x, y));
                }
            }
            g[cy * gw + cx] = sum / ((x1 - x0) * (y1 - y0)).max(1) as f32;
        }
    }
    let at = |v: &[f32], x: i64, y: i64| {
        v[(y.clamp(0, gh as i64 - 1) as usize) * gw + x.clamp(0, gw as i64 - 1) as usize]
    };
    // Edges: the strongest changes of grey.
    let mag: Vec<f32> = (0..gw * gh)
        .map(|i| {
            let (x, y) = ((i % gw) as i64, (i / gw) as i64);
            let gx = at(&g, x + 1, y) - at(&g, x - 1, y);
            let gy = at(&g, x, y + 1) - at(&g, x, y - 1);
            (gx * gx + gy * gy).sqrt()
        })
        .collect();
    let mut sorted = mag.clone();
    sorted.sort_by(f32::total_cmp);
    let cut = sorted[(sorted.len() * 88 / 100).min(sorted.len() - 1)].max(24.0);
    if sorted.last().is_none_or(|&m| m < cut) {
        return (vec![0.0; gw * gh], gw, gh);
    }
    // Distance to the nearest edge (two-pass chamfer).
    const FAR: f32 = 1e9;
    let mut d: Vec<f32> = mag
        .iter()
        .map(|&m| if m >= cut { 0.0 } else { FAR })
        .collect();
    let r2 = std::f32::consts::SQRT_2;
    for y in 0..gh {
        for x in 0..gw {
            let i = y * gw + x;
            let mut v = d[i];
            if x > 0 {
                v = v.min(d[i - 1] + 1.0);
            }
            if y > 0 {
                v = v.min(d[i - gw] + 1.0);
                if x > 0 {
                    v = v.min(d[i - gw - 1] + r2);
                }
                if x + 1 < gw {
                    v = v.min(d[i - gw + 1] + r2);
                }
            }
            d[i] = v;
        }
    }
    for y in (0..gh).rev() {
        for x in (0..gw).rev() {
            let i = y * gw + x;
            let mut v = d[i];
            if x + 1 < gw {
                v = v.min(d[i + 1] + 1.0);
            }
            if y + 1 < gh {
                v = v.min(d[i + gw] + 1.0);
                if x + 1 < gw {
                    v = v.min(d[i + gw + 1] + r2);
                }
                if x > 0 {
                    v = v.min(d[i + gw - 1] + r2);
                }
            }
            d[i] = v;
        }
    }
    // The distance's direction, as doubled angles (a square tile turned a
    // quarter is the same tile), smoothed.
    let mut c2 = vec![0f32; gw * gh];
    let mut s2 = vec![0f32; gw * gh];
    for i in 0..gw * gh {
        let (x, y) = ((i % gw) as i64, (i / gw) as i64);
        let (dx, dy) = (
            at(&d, x + 1, y) - at(&d, x - 1, y),
            at(&d, x, y + 1) - at(&d, x, y - 1),
        );
        let a = dy.atan2(dx);
        let w = if dx == 0.0 && dy == 0.0 { 0.0 } else { 1.0 };
        c2[i] = w * (4.0 * a).cos();
        s2[i] = w * (4.0 * a).sin();
    }
    for _ in 0..3 {
        let (pc, ps) = (c2.clone(), s2.clone());
        for i in 0..gw * gh {
            let (x, y) = ((i % gw) as i64, (i / gw) as i64);
            let (mut a, mut b) = (0.0, 0.0);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    a += at(&pc, x + dx, y + dy);
                    b += at(&ps, x + dx, y + dy);
                }
            }
            c2[i] = a;
            s2[i] = b;
        }
    }
    let ang = (0..gw * gh).map(|i| s2[i].atan2(c2[i]) / 4.0).collect();
    (ang, gw, gh)
}

/// A tile: its center, turn, size and the picture's color under it.
#[derive(Clone, Copy)]
struct Tile {
    x: f32,
    y: f32,
    a: f32,
    size: f32,
}

/// The square (L∞) distance from (px, py) to tile `t`, in its turn.
fn reach(t: &Tile, px: f32, py: f32) -> f32 {
    let (sa, ca) = t.a.sin_cos();
    let (vx, vy) = (px - t.x, py - t.y);
    let (u, v) = (vx * ca + vy * sa, -vx * sa + vy * ca);
    u.abs().max(v.abs()) / t.size
}

/// Tiles bucketed by the cell of size `t` their center lies in.
struct Buckets {
    cols: usize,
    rows: usize,
    t: f32,
    of: Vec<Vec<usize>>,
}

impl Buckets {
    fn new(tiles: &[Tile], w: usize, h: usize, t: f32) -> Buckets {
        let (cols, rows) = (
            (w as f32 / t).ceil() as usize + 1,
            (h as f32 / t).ceil() as usize + 1,
        );
        let mut of = vec![Vec::new(); cols * rows];
        for (k, tl) in tiles.iter().enumerate() {
            let (cx, cy) = (
                (tl.x / t).floor().clamp(0.0, cols as f32 - 1.0) as usize,
                (tl.y / t).floor().clamp(0.0, rows as f32 - 1.0) as usize,
            );
            of[cy * cols + cx].push(k);
        }
        Buckets { cols, rows, t, of }
    }

    /// The nearest tile and the gap to the next nearest, at (px, py).
    fn nearest(&self, tiles: &[Tile], px: f32, py: f32) -> (usize, f32) {
        let (cx, cy) = ((px / self.t).floor() as i64, (py / self.t).floor() as i64);
        let (mut f1, mut f2, mut best) = (f32::MAX, f32::MAX, 0);
        for dy in -2..=2 {
            for dx in -2..=2 {
                let (x, y) = (cx + dx, cy + dy);
                if x < 0 || y < 0 || x as usize >= self.cols || y as usize >= self.rows {
                    continue;
                }
                for &k in &self.of[y as usize * self.cols + x as usize] {
                    let d = reach(&tiles[k], px, py);
                    if d < f1 {
                        f2 = f1;
                        f1 = d;
                        best = k;
                    } else if d < f2 {
                        f2 = d;
                    }
                }
            }
        }
        (best, (f2 - f1) / 2.0)
    }
}

/// Mosaic tiles over `roi` of `src`; pixels outside `roi` are unchanged.
pub fn mosaic_tiles(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() {
        return out;
    }
    let t = p.tile.clamp(2, 100) as f32;
    let fs = ((t / 4.0) as usize).max(1);
    let (ang, gw, gh) = directions(src, roi, fs);
    let angle_at = |x: f32, y: f32| {
        let (cx, cy) = ((x / fs as f32) as usize, (y / fs as f32) as usize);
        ang[cy.min(gh - 1) * gw + cx.min(gw - 1)]
    };
    let (w, h) = (roi.w, roi.h);
    // Jittered centers, then relaxed toward their cells' middles (Lloyd),
    // so they settle into courses along the direction field.
    let mut tiles: Vec<Tile> = Vec::new();
    for cy in 0..(h as f32 / t).ceil() as i64 + 1 {
        for cx in 0..(w as f32 / t).ceil() as i64 + 1 {
            let hh = hash(cx, cy, p.seed);
            let (x, y) = (
                (cx as f32 + 0.15 + 0.7 * unit(hh)) * t,
                (cy as f32 + 0.15 + 0.7 * unit(hh.rotate_left(11) ^ 0x2545_f491)) * t,
            );
            // Every grid cell keeps its tile (a tiny picture still has one).
            tiles.push(Tile {
                x,
                y,
                a: 0.0,
                size: 1.0 + (unit(hh.rotate_left(5) ^ 0x9e37) - 0.5) * 0.2,
            });
        }
    }
    let sub = ((t / 6.0) as usize).max(1);
    for _ in 0..4 {
        for tl in tiles.iter_mut() {
            tl.a = angle_at(
                tl.x.clamp(0.0, w as f32 - 1.0),
                tl.y.clamp(0.0, h as f32 - 1.0),
            );
        }
        let b = Buckets::new(&tiles, w, h, t);
        // The nearest tile of each sample, rows in parallel.
        let ys: Vec<usize> = (0..h).step_by(sub).collect();
        let near = |&y: &usize| -> Vec<usize> {
            (0..w)
                .step_by(sub)
                .map(|x| b.nearest(&tiles, x as f32 + 0.5, y as f32 + 0.5).0)
                .collect()
        };
        #[cfg(not(target_arch = "wasm32"))]
        let rows: Vec<Vec<usize>> = ys.par_iter().map(near).collect();
        #[cfg(target_arch = "wasm32")]
        let rows: Vec<Vec<usize>> = ys.iter().map(near).collect();
        let mut acc = vec![[0f64; 3]; tiles.len()];
        for (&y, r) in ys.iter().zip(&rows) {
            for (i, &k) in r.iter().enumerate() {
                acc[k][0] += (i * sub) as f64 + 0.5;
                acc[k][1] += y as f64 + 0.5;
                acc[k][2] += 1.0;
            }
        }
        for (tl, a) in tiles.iter_mut().zip(&acc) {
            if a[2] > 0.0 {
                tl.x = (a[0] / a[2]) as f32;
                tl.y = (a[1] / a[2]) as f32;
            }
        }
    }
    for tl in tiles.iter_mut() {
        tl.a = angle_at(
            tl.x.clamp(0.0, w as f32 - 1.0),
            tl.y.clamp(0.0, h as f32 - 1.0),
        );
    }
    let b = Buckets::new(&tiles, w, h, t);
    let row = |y: usize| -> Vec<(usize, f32)> {
        (0..w)
            .map(|x| b.nearest(&tiles, x as f32 + 0.5, y as f32 + 0.5))
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let cells: Vec<Vec<(usize, f32)>> = (0..h).into_par_iter().map(row).collect();
    #[cfg(target_arch = "wasm32")]
    let cells: Vec<Vec<(usize, f32)>> = (0..h).map(row).collect();
    // Each tile's mean color.
    let half = p.grout.clamp(1, 15) as f32 / 2.0;
    let mut sums = vec![[0f64; 4]; tiles.len()];
    for (y, r) in cells.iter().enumerate() {
        for (x, &(k, e)) in r.iter().enumerate() {
            if e > half {
                let c = src.get(roi.x + x, roi.y + y);
                for i in 0..3 {
                    sums[k][i] += c[i] as f64;
                }
                sums[k][3] += 1.0;
            }
        }
    }
    let grout = 30.0 + 22.0 * p.lighten.min(10) as f32;
    for (y, r) in cells.iter().enumerate() {
        for (x, &(k, e)) in r.iter().enumerate() {
            let (ix, iy) = (roi.x + x, roi.y + y);
            let s = sums[k];
            let face = (s[3] > 0.0).then(|| {
                // Glass varies a little from tile to tile.
                let j = 1.0 + (unit(hash(k as i64, 0, p.seed ^ 0x77)) - 0.5) * 0.08;
                [s[0] / s[3], s[1] / s[3], s[2] / s[3]].map(|v| v as f32 * j)
            });
            // Bevel: the face's edge lit from the upper left.
            let edge = ((e - half) / 2.0).clamp(0.0, 1.0);
            let gx = r.get(x + 1).map_or(e, |c| c.1) - x.checked_sub(1).map_or(e, |i| r[i].1);
            let gy = cells.get(y + 1).map_or(e, |r| r[x].1)
                - y.checked_sub(1).map_or(e, |i| cells[i][x].1);
            let lit = 1.0 + 0.12 * (gx + gy).clamp(-1.0, 1.0) * (1.0 - edge);
            // The grout's edge is soft.
            let g = (half + 0.5 - e).clamp(0.0, 1.0);
            let c = match face {
                Some(f) => f.map(|v| (v * lit) * (1.0 - g) + grout * g),
                None => [grout; 3],
            };
            out.set(ix, iy, c.map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tiles carry the picture's colors, with grout between them: on a
    /// picture half red, half blue, the tiles are red or blue and the
    /// grout light; nothing repeats at any shift.
    #[test]
    fn tiles_take_the_pictures_colors_in_grout() {
        let mut img = Image::new(240, 160, [200, 40, 40]);
        for y in 0..160 {
            for x in 120..240 {
                img.set(x, y, [40, 60, 200]);
            }
        }
        let out = mosaic_tiles(&img, img.rect(), &Params::default());
        let grout = out.px.iter().filter(|p| p.iter().all(|&v| v > 180)).count();
        assert!(grout > 240 * 160 / 12, "grout: {grout}");
        let (l, r) = (out.get(40, 80), out.get(200, 80));
        assert!(l[0] > l[2] || l.iter().all(|&v| v > 180), "left red: {l:?}");
        assert!(
            r[2] > r[0] || r.iter().all(|&v| v > 180),
            "right blue: {r:?}"
        );
        let flat = Image::new(240, 240, [128, 128, 128]);
        let o = mosaic_tiles(&flat, flat.rect(), &Params::default());
        let v: Vec<i32> = o.px.iter().map(|p| p[0] as i32).collect();
        let diff = |dx: usize, dy: usize| -> f64 {
            let mut d = 0.0;
            for y in 0..120 {
                for x in 0..120 {
                    d += (v[y * 240 + x] - v[(y + dy) * 240 + x + dx]).abs() as f64;
                }
            }
            d / 14400.0
        };
        for s in 4..=60 {
            assert!(diff(s, 0) > 3.0 && diff(0, s) > 3.0, "repeats at {s}");
        }
    }

    /// Courses follow the picture: along a diagonal edge the tiles turn.
    #[test]
    fn courses_follow_the_edges() {
        let mut img = Image::new(200, 200, [230, 230, 230]);
        for y in 0..200 {
            for x in 0..200 {
                if x + y < 200 {
                    img.set(x, y, [20, 20, 20]);
                }
            }
        }
        let (ang, gw, _) = directions(&img, img.rect(), 3);
        // Away from the edge, still turned to it (an eighth of a turn).
        let a = ang[20 * gw + 20].abs();
        assert!((a - std::f32::consts::FRAC_PI_4).abs() < 0.2, "{a}");
        let flat = Image::new(100, 100, [128, 128, 128]);
        assert!(
            directions(&flat, flat.rect(), 3)
                .0
                .iter()
                .all(|&a| a == 0.0)
        );
    }

    /// A picture of one pixel has a tile, whatever the seed.
    #[test]
    fn a_tiny_picture_is_tiled() {
        let img = Image::new(1, 1, [10, 20, 30]);
        for seed in [0, 1, 7, 1 << 30] {
            mosaic_tiles(
                &img,
                img.rect(),
                &Params {
                    seed,
                    ..Default::default()
                },
            );
        }
    }

    #[test]
    fn larger_tiles_and_darker_grout() {
        let img = Image::new(160, 120, [128, 128, 128]);
        let light = |o: &Image| o.px.iter().filter(|p| p[0] > 180).count();
        let small = mosaic_tiles(&img, img.rect(), &Params::default());
        let big = mosaic_tiles(
            &img,
            img.rect(),
            &Params {
                tile: 40,
                ..Default::default()
            },
        );
        assert!(light(&big) < light(&small), "fewer grout lines");
        let dark = mosaic_tiles(
            &img,
            img.rect(),
            &Params {
                lighten: 0,
                ..Default::default()
            },
        );
        assert!(dark.px.iter().any(|p| p[0] < 50));
    }
}
