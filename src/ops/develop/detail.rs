//! Detail for a soft fill (docs/requirements/inpainting.md, I-2). A model
//! that fills a large hole at low resolution gets what goes where right
//! but leaves it soft. Here the fill keeps its colors and gains the fine
//! texture of the picture around the hole: the hole is covered with
//! overlapping blocks; for each, the block outside the hole whose blurred
//! colors match best is found, and its fine detail (the picture minus its
//! blur) is added, the blocks feathered into each other.

use crate::core::{Image, LcgRand, Mask};
use crate::ops::filters::gaussian_blur;

/// `filled` is the picture with the hole (`hole` > 0) filled softly;
/// `softness` (pixels) is how blurred the fill is. Returns `filled` with
/// detail added inside the hole; outside it nothing changes.
pub fn add_detail(orig: &Image, filled: &Image, hole: &Mask, softness: f32, seed: u32) -> Image {
    let (w, h) = (orig.w, orig.h);
    let s = softness.max(1.0);
    let block = ((4.0 * s).round() as usize).clamp(8, 48);
    let step = block / 2;
    // Fine detail of the known picture, and the soft fill's colors.
    let low = gaussian_blur(orig, orig.rect(), s);
    let detail = |x: usize, y: usize, c: usize| orig.get(x, y)[c] as f32 - low.get(x, y)[c] as f32;
    let guide = gaussian_blur(filled, filled.rect(), s);
    // Where a whole block lies outside the hole (a summed-area table).
    let mut sat = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0;
        for x in 0..w {
            row += (hole.data[y * w + x] > 0) as u32;
            sat[(y + 1) * (w + 1) + x + 1] = sat[y * (w + 1) + x + 1] + row;
        }
    }
    let clear = |x: usize, y: usize| {
        let (x1, y1) = (x + block, y + block);
        x1 <= w
            && y1 <= h
            && sat[y1 * (w + 1) + x1] + sat[y * (w + 1) + x]
                == sat[y * (w + 1) + x1] + sat[y1 * (w + 1) + x]
    };
    // The hole's bounds; sources come from a ring around it.
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if hole.data[y * w + x] > 0 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 || w < block || h < block {
        return filled.clone();
    }
    let reach = (x1 - x0).max(y1 - y0).max(block * 4);
    let (sx0, sy0) = (x0.saturating_sub(reach), y0.saturating_sub(reach));
    let (sx1, sy1) = ((x1 + reach).min(w - block), (y1 + reach).min(h - block));
    // A block's look: its blurred colors on a 4 x 4 grid.
    let sig = |img: &Image, x: usize, y: usize| -> [f32; 48] {
        let mut v = [0f32; 48];
        for gy in 0..4 {
            for gx in 0..4 {
                let p = img.get(
                    x + gx * block / 4 + block / 8,
                    y + gy * block / 4 + block / 8,
                );
                for c in 0..3 {
                    v[(gy * 4 + gx) * 3 + c] = p[c] as f32;
                }
            }
        }
        v
    };
    let dist =
        |a: &[f32; 48], b: &[f32; 48]| a.iter().zip(b).map(|(p, q)| (p - q) * (p - q)).sum::<f32>();
    let mut rng = LcgRand::new(seed);
    let mut pick = |lo: usize, hi: usize| lo + rng.rand() as usize % (hi - lo + 1).max(1);
    // Feathered accumulation of detail.
    let mut acc = vec![[0f32; 3]; w * h];
    let mut weight = vec![0f32; w * h];
    let window: Vec<f32> = (0..block)
        .map(|i| {
            let t = (i as f32 + 0.5) / block as f32;
            (std::f32::consts::PI * t).sin().powi(2)
        })
        .collect();
    let mut by = y0.saturating_sub(step);
    while by < y1 {
        let ty = by.min(h - block);
        let mut bx = x0.saturating_sub(step);
        while bx < x1 {
            let tx = bx.min(w - block);
            let want = sig(&guide, tx, ty);
            // Random candidates in the ring, then a local search around
            // the best.
            let mut best: Option<(f32, usize, usize)> = None;
            let consider = |x: usize, y: usize, best: &mut Option<(f32, usize, usize)>| {
                if clear(x, y) {
                    let d = dist(&want, &sig(&low, x, y));
                    if best.is_none_or(|b| d < b.0) {
                        *best = Some((d, x, y));
                    }
                }
            };
            for _ in 0..300 {
                let (x, y) = (pick(sx0, sx1), pick(sy0, sy1));
                consider(x, y, &mut best);
            }
            if let Some((_, cx, cy)) = best {
                for r in [8usize, 4, 2, 1] {
                    for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                        let x = (cx as i64 + dx * r as i64).clamp(0, (w - block) as i64) as usize;
                        let y = (cy as i64 + dy * r as i64).clamp(0, (h - block) as i64) as usize;
                        consider(x, y, &mut best);
                    }
                }
            }
            if let Some((_, sx, sy)) = best {
                for j in 0..block {
                    for i in 0..block {
                        let k = (ty + j) * w + tx + i;
                        let wgt = window[i] * window[j];
                        for c in 0..3 {
                            acc[k][c] += wgt * detail(sx + i, sy + j, c);
                        }
                        // Squared: blending by the root keeps the texture's
                        // strength where unrelated blocks overlap.
                        weight[k] += wgt * wgt;
                    }
                }
            }
            bx += step;
        }
        by += step;
    }
    let mut out = filled.clone();
    for (k, p) in out.px.iter_mut().enumerate() {
        let a = hole.data[k] as f32 / 255.0;
        if a <= 0.0 || weight[k] <= 1e-6 {
            continue;
        }
        for c in 0..3 {
            let v = p[c] as f32 + a * acc[k][c] / weight[k].sqrt();
            p[c] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Mean absolute Laplacian over the pixels where `which` holds: how much
/// fine texture there is.
pub fn texture(img: &Image, which: &dyn Fn(usize, usize) -> bool) -> f32 {
    let (mut sum, mut n) = (0f64, 0u64);
    for y in 1..img.h.saturating_sub(1) {
        for x in 1..img.w.saturating_sub(1) {
            if !which(x, y) {
                continue;
            }
            for c in 0..3 {
                let v = |x: usize, y: usize| img.get(x, y)[c] as f64;
                let l = 4.0 * v(x, y) - v(x - 1, y) - v(x + 1, y) - v(x, y - 1) - v(x, y + 1);
                sum += l.abs();
            }
            n += 3;
        }
    }
    (sum / n.max(1) as f64) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grass-like texture with a gentle gradient; a square hole filled with
    /// the texture's blur (what a low-resolution model gives).
    fn scene() -> (Image, Mask, Image) {
        let (w, h) = (240, 200);
        let mut img = Image::new(w, h, [0, 0, 0]);
        let mut r = LcgRand::new(9);
        for y in 0..h {
            for x in 0..w {
                let n = (r.rand() % 60) - 30;
                let base = 90 + (y * 60 / h) as i32;
                img.set(
                    x,
                    y,
                    [
                        (base / 2 + n / 2).clamp(0, 255) as u8,
                        (base + n).clamp(0, 255) as u8,
                        40,
                    ],
                );
            }
        }
        let mut hole = Mask::empty(w, h);
        for y in 60..140 {
            for x in 80..160 {
                hole.data[y * w + x] = 255;
            }
        }
        let soft = gaussian_blur(&img, img.rect(), 6.0);
        let mut filled = img.clone();
        for (k, p) in filled.px.iter_mut().enumerate() {
            if hole.data[k] > 0 {
                *p = soft.px[k];
            }
        }
        (img, hole, filled)
    }

    #[test]
    fn detail_brings_the_fill_to_the_texture_around_it() {
        let (img, hole, filled) = scene();
        let inside = |x: usize, y: usize| (82..158).contains(&x) && (62..138).contains(&y);
        let ring = |x: usize, y: usize| !(70..170).contains(&x) || !(50..150).contains(&y);
        let soft = texture(&filled, &inside);
        let around = texture(&img, &ring);
        assert!(
            soft < around * 0.5,
            "the soft fill lacks texture: {soft} vs {around}"
        );
        let out = add_detail(&img, &filled, &hole, 6.0, 1);
        let got = texture(&out, &inside);
        assert!(
            (got - around).abs() <= around * 0.25,
            "I-3: {got} vs {around}"
        );
        // The fill's color stays (I-3: within 6 levels on average).
        let mean = |im: &Image| {
            let (mut s, mut n) = ([0f64; 3], 0f64);
            for y in 62..138 {
                for x in 82..158 {
                    for c in 0..3 {
                        s[c] += im.get(x, y)[c] as f64;
                    }
                    n += 1.0;
                }
            }
            s.map(|v| v / n)
        };
        let (a, b) = (mean(&filled), mean(&out));
        for c in 0..3 {
            assert!(
                (a[c] - b[c]).abs() <= 6.0,
                "color {c}: {} vs {}",
                a[c],
                b[c]
            );
        }
        // Outside the hole, nothing changes.
        assert_eq!(out.get(5, 5), filled.get(5, 5));
        assert_eq!(out.get(79, 100), filled.get(79, 100));
    }
}
