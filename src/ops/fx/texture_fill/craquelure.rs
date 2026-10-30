//! UX-210: Craquelure, the crack network of old paint, generated rather than
//! tiled: as Photoshop's Filter › Texture › Craquelure (Crack Spacing,
//! Crack Depth, Crack Brightness), and Texture › Cracks.
//!
//! The cracks are the borders of irregular cells (a Voronoi diagram of
//! jittered points) in a space warped by fractal noise, so they run jagged
//! at every scale and never repeat; a finer network splits some of the
//! islands but not all, as real craquelure does. The paint islands are
//! slightly cupped, the cracks are grooves of varying width, and the
//! result is shaded as a relief lit from the upper left.

use crate::core::{Image, Rect};
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Crack Spacing: the cells' size, pixels (2..100).
    pub spacing: u32,
    /// Crack Depth (0..10).
    pub depth: u32,
    /// Crack Brightness (0..10): 0 black cracks, 10 as light as the paint.
    pub brightness: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            spacing: 15,
            depth: 6,
            brightness: 9,
            seed: 1,
        }
    }
}

pub(crate) fn hash(x: i64, y: i64, s: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ s.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^ (h >> 15)
}

pub(crate) fn unit(h: u32) -> f32 {
    (h & 0xff_ffff) as f32 / 16_777_216.0
}

/// The unit vector (sin, cos) of the angle a hash picks, in steps of 1/4096
/// of a turn (a table, so that a pixel costs no trigonometry).
fn direction(h: u32) -> (f32, f32) {
    static TABLE: std::sync::OnceLock<Vec<(f32, f32)>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        (0..4096)
            .map(|i| (i as f32 / 4096.0 * std::f32::consts::TAU).sin_cos())
            .collect()
    });
    t[((h & 0xff_ffff) >> 12) as usize]
}

/// Gradient noise, about -0.7..0.7.
pub(crate) fn noise(x: f32, y: f32, s: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (ix, iy) = (ix as i64, iy as i64);
    let g = |dx: i64, dy: i64| {
        let (sa, ca) = direction(hash(ix + dx, iy + dy, s));
        ca * (fx - dx as f32) + sa * (fy - dy as f32)
    };
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (fade(fx), fade(fy));
    let a = g(0, 0) + u * (g(1, 0) - g(0, 0));
    let b = g(0, 1) + u * (g(1, 1) - g(0, 1));
    a + v * (b - a)
}

/// Fractal (fBm) noise: `octaves` of [`noise`], each twice as fine and
/// half as strong.
pub(crate) fn fbm(x: f32, y: f32, octaves: u32, s: u32) -> f32 {
    let (mut sum, mut amp, mut f) = (0.0, 1.0, 1.0);
    for o in 0..octaves {
        sum += amp * noise(x * f, y * f, s.wrapping_add(o * 101));
        amp *= 0.5;
        f *= 2.0;
    }
    sum
}

/// Distance from (x, y) to the nearest border of the cells of size `size`
/// (the Voronoi diagram of one jittered point per cell).
fn border(x: f32, y: f32, size: f32, s: u32) -> f32 {
    let (cx, cy) = ((x / size).floor() as i64, (y / size).floor() as i64);
    let point = |i: i64, j: i64| {
        let h = hash(i, j, s);
        (
            (i as f32 + 0.1 + 0.8 * unit(h)) * size,
            (j as f32 + 0.1 + 0.8 * unit(h.rotate_left(16) ^ 0x9e37_79b9)) * size,
        )
    };
    // The feature points of the 5 x 5 cells around, computed once.
    let mut pts = [(0.0f32, 0.0f32); 25];
    for j in 0..5 {
        for i in 0..5 {
            pts[j * 5 + i] = point(cx + i as i64 - 2, cy + j as i64 - 2);
        }
    }
    let mut near = (0.0, 0.0);
    let mut best = f32::MAX;
    for j in 1..=3 {
        for i in 1..=3 {
            let p = pts[j * 5 + i];
            let d = (p.0 - x).powi(2) + (p.1 - y).powi(2);
            if d < best {
                best = d;
                near = p;
            }
        }
    }
    // The distance to each bisector between the nearest point and another.
    let mut e = f32::MAX;
    for p in pts {
        let (dx, dy) = (p.0 - near.0, p.1 - near.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-4 {
            continue;
        }
        let (mx, my) = ((p.0 + near.0) / 2.0, (p.1 + near.1) / 2.0);
        let d = ((mx - x) * dx + (my - y) * dy) / len;
        e = e.min(d);
    }
    e.max(0.0)
}

/// The relief's height at (x, y), and how much of a crack is there (0..1).
fn height(x: f32, y: f32, p: &Params) -> (f32, f32) {
    let s = p.spacing.clamp(2, 100) as f32;
    let seed = p.seed;
    // Two warps: a broad gentle one (cells of varied size and lean) and a
    // fine fractal one (the cracks' jagged edges), so the islands stay
    // polygons with nearly straight sides.
    let warp = |x: f32, y: f32, size: f32, k: u32| {
        let (bx, by) = (x / (4.0 * size), y / (4.0 * size));
        let (fx, fy) = (x / (0.9 * size), y / (0.9 * size));
        (
            x + 0.45 * size * fbm(bx, by, 2, seed ^ k)
                + 0.09 * size * fbm(fx, fy, 4, seed ^ k ^ 0x5a),
            y + 0.45 * size * fbm(bx + 9.2, by - 3.7, 2, seed ^ k.wrapping_mul(3))
                + 0.09 * size * fbm(fx - 5.1, fy + 2.3, 4, seed ^ k ^ 0xa5),
        )
    };
    let (wx, wy) = warp(x, y, s, 0x51);
    let e1 = border(wx, wy, s, seed);
    // A finer network splits some of the islands.
    let s2 = s * 0.45;
    let (vx, vy) = warp(x, y, s2, 0x77);
    let present =
        ((fbm(x / (2.0 * s), y / (2.0 * s), 3, seed ^ 0xabc) - 0.12) / 0.15).clamp(0.0, 1.0);
    let e2 = border(vx, vy, s2, seed ^ 0x1234);
    // Width varies along a crack.
    let wobble = 0.6 + 0.8 * (fbm(x / s, y / s, 3, seed ^ 0x99) + 0.5).clamp(0.0, 1.0);
    let w1 = (0.15 + 0.07 * p.depth.min(10) as f32) * wobble;
    let groove = |e: f32, w: f32| 1.0 - ((e - w) / 0.7).clamp(0.0, 1.0);
    let c = groove(e1, w1).max(groove(e2, w1 * 0.6) * present * 0.75);
    // The paint lifts a little at the islands' edges (cupping).
    let depth = p.depth.min(10) as f32 / 10.0;
    let lift = (-(e1 / (0.12 * s + 1.0))).exp() * 0.25 * depth;
    (lift - c * depth, c)
}

/// Craquelure over `roi` of `src`; pixels outside `roi` are unchanged.
pub fn craquelure(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    // Heights over the area and a pixel around it, for the shading.
    let (hw, hh) = (w + 2, h + 2);
    let row = |j: usize| -> Vec<(f32, f32)> {
        (0..hw)
            .map(|i| {
                height(
                    roi.x as f32 + i as f32 - 1.0 + 0.5,
                    roi.y as f32 + j as f32 - 1.0 + 0.5,
                    p,
                )
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let field: Vec<Vec<(f32, f32)>> = (0..hh).into_par_iter().map(row).collect();
    #[cfg(target_arch = "wasm32")]
    let field: Vec<Vec<(f32, f32)>> = (0..hh).map(row).collect();
    // Crack Brightness: how much of the paint's light the cracks keep.
    let dark = 0.12 + 0.07 * p.brightness.min(10) as f32;
    for j in 0..h {
        for i in 0..w {
            let (_, c) = field[j + 1][i + 1];
            // Light from the upper left.
            let gx = field[j + 1][i + 2].0 - field[j + 1][i].0;
            let gy = field[j + 2][i + 1].0 - field[j][i + 1].0;
            let shade = (1.0 + 0.35 * (gx + gy)).clamp(0.6, 1.4);
            let k = shade * (1.0 - c * (1.0 - dark));
            let (x, y) = (roi.x + i, roi.y + j);
            let s = src.get(x, y);
            out.set(
                x,
                y,
                s.map(|v| (v as f32 * k).round().clamp(0.0, 255.0) as u8),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(img: &Image) -> Rect {
        img.rect()
    }

    /// A grey field cracks: some pixels darker (the cracks), most near
    /// the grey (the paint), and it never repeats: no shift by up to four
    /// spacings matches it.
    #[test]
    fn cracks_form_a_network_that_does_not_repeat() {
        let img = Image::new(240, 240, [160, 160, 160]);
        let out = craquelure(&img, all(&img), &Params::default());
        let v: Vec<i32> = out.px.iter().map(|p| p[0] as i32).collect();
        let dark = v.iter().filter(|&&x| x < 120).count();
        let paint = v.iter().filter(|&&x| (130..200).contains(&x)).count();
        assert!(dark > 240 * 240 / 50, "cracks: {dark}");
        assert!(paint > 240 * 240 / 2, "paint: {paint}");
        let diff = |dx: usize, dy: usize| -> f64 {
            let mut d = 0.0;
            for y in 0..120 {
                for x in 0..120 {
                    d += (v[y * 240 + x] - v[(y + dy) * 240 + x + dx]).abs() as f64;
                }
            }
            d / (120.0 * 120.0)
        };
        let base = diff(0, 0);
        for s in 1..=60 {
            assert!(diff(s, 0) > base + 2.0, "repeats at {s} across");
            assert!(diff(0, s) > base + 2.0, "repeats at {s} down");
        }
    }

    /// Wider spacing, fewer cracks; brighter cracks are lighter; the same
    /// seed gives the same cracks and another seed others.
    #[test]
    fn the_settings_do_what_they_say() {
        let img = Image::new(200, 200, [160, 160, 160]);
        let dark = |o: &Image| o.px.iter().filter(|p| p[0] < 130).count();
        let run = |p: Params| craquelure(&img, all(&img), &p);
        let base = Params::default();
        assert!(
            dark(&run(Params {
                spacing: 40,
                ..base
            })) < dark(&run(base))
        );
        let sum = |o: &Image| o.px.iter().map(|p| p[0] as u64).sum::<u64>();
        assert!(
            sum(&run(Params {
                brightness: 2,
                ..base
            })) < sum(&run(Params {
                brightness: 10,
                ..base
            }))
        );
        assert_eq!(run(base), run(base));
        assert_ne!(run(base), run(Params { seed: 2, ..base }));
    }

    #[test]
    fn nothing_outside_the_area_changes() {
        let img = Image::new(80, 80, [160, 160, 160]);
        let out = craquelure(
            &img,
            Rect {
                x: 20,
                y: 20,
                w: 40,
                h: 40,
            },
            &Params::default(),
        );
        assert_eq!(out.get(5, 5), [160, 160, 160]);
        assert_eq!(out.get(70, 70), [160, 160, 160]);
    }
}
