//! UX-216: Effects › Distort › Glass, as Photoshop's Filter › Distort ›
//! Glass: the picture as seen through textured glass. Distortion (0..20),
//! Smoothness (1..15), Texture (Frosted, Blocks, Canvas, Tiny lens),
//! Scaling (50..200 %) and Invert.
//!
//! The texture is a height map, generated (never a repeated tile except
//! the lens array, which is one by nature): frosted glass is fractal noise,
//! blocks are irregular beveled cells, canvas a weave with uneven threads,
//! tiny lens a hexagonal array of round lenses. Smoothness blurs it; the
//! picture is displaced along its slope, as light bends through glass.

use super::craquelure::{fbm, hash, unit};
use crate::core::{Image, Rect};
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Texture {
    Frosted,
    Blocks,
    Canvas,
    TinyLens,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub distortion: u32,
    pub smoothness: u32,
    pub texture: Texture,
    /// Scaling, percent (50..200).
    pub scaling: u32,
    pub invert: bool,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            distortion: 5,
            smoothness: 3,
            texture: Texture::Frosted,
            scaling: 100,
            invert: false,
            seed: 1,
        }
    }
}

/// The glass's height (0..1) at (x, y), before smoothing.
fn height(t: Texture, x: f32, y: f32, s: f32, seed: u32) -> f32 {
    match t {
        Texture::Frosted => 0.5 + 0.6 * fbm(x / (6.0 * s), y / (6.0 * s), 4, seed),
        Texture::Blocks => {
            // Irregular cells (jittered points), beveled to their borders.
            let size = 28.0 * s;
            let (cx, cy) = ((x / size).floor() as i64, (y / size).floor() as i64);
            let (mut f1, mut f2) = (f32::MAX, f32::MAX);
            for j in -1..=1 {
                for i in -1..=1 {
                    let h = hash(cx + i, cy + j, seed);
                    let px = ((cx + i) as f32 + 0.2 + 0.6 * unit(h)) * size;
                    let py = ((cy + j) as f32 + 0.2 + 0.6 * unit(h.rotate_left(13))) * size;
                    let d = (px - x).abs().max((py - y).abs());
                    if d < f1 {
                        f2 = f1;
                        f1 = d;
                    } else if d < f2 {
                        f2 = d;
                    }
                }
            }
            ((f2 - f1) / (0.35 * size)).min(1.0)
        }
        Texture::Canvas => {
            // Threads over and under, of uneven thickness.
            let p = 5.0 * s;
            let (u, v) = (x / p, y / p);
            let wob = 0.25 * fbm(x / (40.0 * s), y / (40.0 * s), 2, seed);
            let warp = (std::f32::consts::PI * (u + wob)).sin();
            let weft = (std::f32::consts::PI * (v - wob)).sin();
            let over = if ((u.floor() + v.floor()) as i64) % 2 == 0 {
                warp.abs()
            } else {
                weft.abs()
            };
            0.3 + 0.6 * over * (0.8 + 0.4 * fbm(x / (3.0 * p), y / (3.0 * p), 2, seed ^ 7).abs())
        }
        Texture::TinyLens => {
            // Round lenses in a hexagonal array.
            let r = 7.0 * s;
            let row_h = r * 3f32.sqrt();
            let j = (y / row_h).round();
            let off = if (j as i64) % 2 == 0 { 0.0 } else { r };
            let i = ((x - off) / (2.0 * r)).round();
            let (cx, cy) = (i * 2.0 * r + off, j * row_h);
            let mut d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
            // The neighbouring row may be nearer.
            for dj in [-1.0f32, 1.0] {
                let jj = j + dj;
                let o2 = if (jj as i64) % 2 == 0 { 0.0 } else { r };
                let ii = ((x - o2) / (2.0 * r)).round();
                let (ax, ay) = (ii * 2.0 * r + o2, jj * row_h);
                d = d.min(((x - ax).powi(2) + (y - ay).powi(2)).sqrt());
            }
            (1.0 - (d / r).min(1.0).powi(2)).max(0.0).sqrt()
        }
    }
}

/// Glass over `roi` of `src`; pixels outside `roi` are unchanged.
pub fn glass(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() || p.distortion == 0 {
        return out;
    }
    let s = p.scaling.clamp(50, 200) as f32 / 100.0;
    let (w, h) = (roi.w, roi.h);
    // The height map over the area and a margin, smoothed.
    let m = 2usize;
    let (hw, hh) = (w + 2 * m, h + 2 * m);
    let row = |j: usize| -> Vec<f32> {
        (0..hw)
            .map(|i| {
                let v = height(
                    p.texture,
                    (roi.x + i) as f32 - m as f32,
                    (roi.y + j) as f32 - m as f32,
                    s,
                    p.seed,
                );
                if p.invert { 1.0 - v } else { v }
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<f32>> = (0..hh).into_par_iter().map(row).collect();
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<f32>> = (0..hh).map(row).collect();
    let mut field = Image::new(hw, hh, [0, 0, 0]);
    for (j, r) in rows.iter().enumerate() {
        for (i, v) in r.iter().enumerate() {
            let g = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            field.set(i, j, [g, g, g]);
        }
    }
    let sigma = p.smoothness.clamp(1, 15) as f32 * 0.5;
    let field = crate::ops::filters::gaussian_blur(&field, field.rect(), sigma);
    let hgt = |i: usize, j: usize| field.get(i, j)[0] as f32 / 255.0;
    // Displaced along the slope, normalized by the texture's typical
    // slope, so Distortion bends every texture alike (up to about 1.6
    // pixels a step, 32 at the most); samples beyond the area reflected.
    let mut slopes: Vec<f32> = (0..h)
        .step_by(2)
        .flat_map(|y| (0..w).step_by(2).map(move |x| (x + m, y + m)))
        .map(|(i, j)| {
            ((hgt(i + 1, j) - hgt(i - 1, j)).powi(2) + (hgt(i, j + 1) - hgt(i, j - 1)).powi(2))
                .sqrt()
        })
        .collect();
    slopes.sort_by(f32::total_cmp);
    let typical = slopes.get(slopes.len() * 95 / 100).copied().unwrap_or(0.0);
    if typical <= 1e-6 {
        return out;
    }
    let k = p.distortion.min(20) as f32 * 1.6 * s / typical;
    let reflect = |v: f32, n: usize| {
        let hi = (n - 1) as f32;
        if hi <= 0.0 {
            return 0.0;
        }
        let m = v.rem_euclid(2.0 * hi);
        if m > hi { 2.0 * hi - m } else { m }
    };
    for y in 0..h {
        for x in 0..w {
            let (i, j) = (x + m, y + m);
            let gx = hgt(i + 1, j) - hgt(i - 1, j);
            let gy = hgt(i, j + 1) - hgt(i, j - 1);
            let sx = reflect(x as f32 + k * gx, w) + roi.x as f32;
            let sy = reflect(y as f32 + k * gy, h) + roi.y as f32;
            out.set(roi.x + x, roi.y + y, bilinear(src, sx, sy));
        }
    }
    out
}

fn bilinear(img: &Image, x: f32, y: f32) -> [u8; 3] {
    let (x0, y0) = (x.floor().max(0.0) as usize, y.floor().max(0.0) as usize);
    let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (a, b, c, d) = (
        img.get(x0, y0),
        img.get(x1, y0),
        img.get(x0, y1),
        img.get(x1, y1),
    );
    let mut o = [0u8; 3];
    for k in 0..3 {
        let top = a[k] as f32 * (1.0 - fx) + b[k] as f32 * fx;
        let bot = c[k] as f32 * (1.0 - fx) + d[k] as f32 * fx;
        o[k] = (top * (1.0 - fy) + bot * fy).round() as u8;
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes() -> Image {
        let mut img = Image::new(120, 90, [0, 0, 0]);
        for y in 0..90 {
            for x in 0..120 {
                if (x / 6) % 2 == 0 {
                    img.set(x, y, [255, 255, 255]);
                }
            }
        }
        img
    }

    /// Every texture bends the picture; more distortion, more change; no
    /// distortion, none; a flat picture stays flat (glass moves, it does
    /// not tint).
    #[test]
    fn glass_bends_the_picture() {
        let img = stripes();
        let changed = |o: &Image| o.px.iter().zip(&img.px).filter(|(a, b)| a != b).count();
        for t in [
            Texture::Frosted,
            Texture::Blocks,
            Texture::Canvas,
            Texture::TinyLens,
        ] {
            let lo = glass(
                &img,
                img.rect(),
                &Params {
                    texture: t,
                    distortion: 3,
                    ..Default::default()
                },
            );
            let hi = glass(
                &img,
                img.rect(),
                &Params {
                    texture: t,
                    distortion: 15,
                    ..Default::default()
                },
            );
            assert!(changed(&lo) > 100, "{t:?}");
            assert!(changed(&hi) > changed(&lo), "{t:?}");
        }
        assert_eq!(
            glass(
                &img,
                img.rect(),
                &Params {
                    distortion: 0,
                    ..Default::default()
                }
            ),
            img
        );
        let flat = Image::new(50, 40, [90, 120, 150]);
        assert_eq!(glass(&flat, flat.rect(), &Params::default()), flat);
    }

    #[test]
    fn frosted_glass_does_not_repeat() {
        let img = stripes();
        let o = glass(
            &img,
            img.rect(),
            &Params {
                distortion: 10,
                ..Default::default()
            },
        );
        // Columns of change differ along the stripes (no periodic pattern).
        let col = |x: usize| (0..90).map(|y| o.get(x, y)[0] as i32).collect::<Vec<_>>();
        let (a, b) = (col(3), col(3 + 12));
        assert_ne!(a, b);
    }
}
