//! Filters › Remove chromatic aberration (UX-357).
//!
//! A lens focuses the colors a little differently: toward the corners the
//! red and blue images are slightly larger or smaller than the green, which
//! shows as colored fringes along edges.
//!
//! - The size error: the red and the blue channel are rescaled about the
//!   center to line up with the green. With `auto` the error is found by
//!   trying a range of scales on a reduced copy and taking the one at which
//!   the channel's edges lie best on the green's.
//! - The fringes that remain (purple and green along high-contrast edges)
//!   are pulled toward gray, by `defringe`.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::{prepared, rows, wide_blurred};
use crate::ops::retro_effects::bilinear;

/// Remove chromatic aberration's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ChromaticParams {
    /// Find the size error of the red and the blue by itself.
    pub auto: bool,
    /// Rescaling added to the red and the blue, -100..=100 (a hundredth of
    /// a percent each, so 100 is one percent).
    pub red: i32,
    pub blue: i32,
    /// How much of the purple and green fringes is taken out, 0..=100.
    pub defringe: u32,
}

impl Default for ChromaticParams {
    fn default() -> Self {
        ChromaticParams {
            auto: true,
            red: 0,
            blue: 0,
            defringe: 40,
        }
    }
}

/// The gradient magnitude of a plane.
fn gradient(v: &[f32], w: usize, h: usize) -> Vec<f32> {
    let at = |x: i64, y: i64| {
        v[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            let gx = at(x + 1, y) - at(x - 1, y);
            let gy = at(x, y + 1) - at(x, y - 1);
            (gx * gx + gy * gy).sqrt()
        })
        .collect()
}

/// The scale (1 is none) at which `plane`, rescaled about the center, has
/// its edges best on those of `reference`'s gradient: searched over about
/// plus and minus a half percent.
fn best_scale(plane: &[f32], reference_gradient: &[f32], w: usize, h: usize) -> f32 {
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    // Only where the reference has an edge.
    let strong: Vec<usize> = (0..w * h)
        .filter(|&i| reference_gradient[i] > 0.12)
        .step_by(3)
        .collect();
    if strong.len() < 50 {
        return 1.0;
    }
    let cost = |s: f32| -> f32 {
        let scaled: Vec<f32> = rows(h, |y| {
            (0..w)
                .map(|x| {
                    bilinear(
                        plane,
                        w,
                        h,
                        cx + (x as f32 + 0.5 - cx) * s,
                        cy + (y as f32 + 0.5 - cy) * s,
                    )
                })
                .collect()
        });
        let g = gradient(&scaled, w, h);
        strong
            .iter()
            .map(|&i| (g[i] - reference_gradient[i]).abs())
            .sum::<f32>()
    };
    let (mut best, mut best_cost) = (1.0f32, cost(1.0));
    let start = best_cost;
    for k in -25..=25 {
        let s = 1.0 + k as f32 * 0.0002;
        if k == 0 {
            continue;
        }
        let c = cost(s);
        if c < best_cost {
            (best, best_cost) = (s, c);
        }
    }
    // A gain that is not clear is noise: leave the channel as it is.
    if best_cost > start * 0.97 { 1.0 } else { best }
}

/// Removes chromatic aberration from `roi` of `src`; pixels outside are
/// unchanged.
pub fn remove_chromatic_aberration(src: &Image, roi: Rect, p: &ChromaticParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let pl: [Vec<f32>; 3] = [0, 1, 2].map(|k| c.iter().map(|q| q[k]).collect());
    let (mut sr, mut sb) = (1.0f32, 1.0f32);
    if p.auto {
        // On a copy of about 600 pixels across.
        let k = (w.max(h) / 600).max(1);
        let (sw, sh) = (w.div_ceil(k), h.div_ceil(k));
        let small = |v: &[f32]| -> Vec<f32> {
            let mut o = vec![0.0f32; sw * sh];
            let mut n = vec![0.0f32; sw * sh];
            for y in 0..h {
                for x in 0..w {
                    let i = (y / k) * sw + x / k;
                    o[i] += v[y * w + x];
                    n[i] += 1.0;
                }
            }
            o.iter().zip(&n).map(|(a, b)| a / b.max(1.0)).collect()
        };
        let (r, g, b) = (small(&pl[0]), small(&pl[1]), small(&pl[2]));
        let gg = gradient(&g, sw, sh);
        sr = best_scale(&r, &gg, sw, sh);
        sb = best_scale(&b, &gg, sw, sh);
    }
    sr += p.red.clamp(-100, 100) as f32 * 0.0001;
    sb += p.blue.clamp(-100, 100) as f32 * 0.0001;
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let resample = |plane: &[f32], s: f32| -> Vec<f32> {
        if (s - 1.0).abs() < 1e-6 {
            return plane.to_vec();
        }
        rows(h, |y| {
            (0..w)
                .map(|x| {
                    bilinear(
                        plane,
                        w,
                        h,
                        cx + (x as f32 + 0.5 - cx) * s,
                        cy + (y as f32 + 0.5 - cy) * s,
                    )
                })
                .collect()
        })
    };
    let (r, b) = (resample(&pl[0], sr), resample(&pl[2], sb));
    let mut pixels: Vec<[f32; 3]> = (0..w * h).map(|i| [r[i], pl[1][i], b[i]]).collect();
    let amount = p.defringe.min(100) as f32 / 100.0;
    if amount > 0.0 {
        let luma: Vec<f32> = pixels
            .iter()
            .map(|q| 0.3 * q[0] + 0.59 * q[1] + 0.11 * q[2])
            .collect();
        // Where an edge is: its strength, spread a little so the fringe's
        // pixels beside the edge count.
        let edge = wide_blurred(&gradient(&luma, w, h), w, h, 1.5);
        for (i, q) in pixels.iter_mut().enumerate() {
            let strength = (edge[i] * 8.0).clamp(0.0, 1.0);
            // Purple: red and blue up, green down. Green: the other way.
            let purple = q[0].min(q[2]) - q[1];
            let green = q[1] - q[0].max(q[2]);
            let fringe = (purple.max(green) * 6.0).clamp(0.0, 1.0);
            let k = amount * strength * fringe;
            if k > 0.0 {
                let l = luma[i];
                *q = q.map(|v| v + (l - v) * k);
            }
        }
    }
    for (i, q) in pixels.iter().enumerate() {
        out.set(
            roi.x + i % w,
            roi.y + i / w,
            q.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sharp gray picture with edges everywhere.
    fn scene(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let v = if ((x / 37) + (y / 41)) % 2 == 0 {
                    40
                } else {
                    215
                };
                img.set(x, y, [v, v, v]);
            }
        }
        img
    }

    /// The picture as a lens with chromatic aberration makes it: the red
    /// magnified by `r`, the blue by `b`.
    fn aberrated(img: &Image, r: f32, b: f32) -> Image {
        let (w, h) = (img.w, img.h);
        let pl: [Vec<f32>; 3] =
            [0, 1, 2].map(|k| img.px.iter().map(|q| q[k] as f32 / 255.0).collect());
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let mut out = img.clone();
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let at =
                    |v: &[f32], s: f32| bilinear(v, w, h, cx + (px - cx) / s, cy + (py - cy) / s);
                let q = [at(&pl[0], r), pl[1][y * w + x], at(&pl[2], b)];
                out.set(x, y, q.map(|v| (v * 255.0).round() as u8));
            }
        }
        out
    }

    /// How far apart the red and the green are, over the picture.
    fn misalignment(img: &Image) -> f64 {
        img.px
            .iter()
            .map(|q| (q[0] as f64 - q[1] as f64).abs() + (q[2] as f64 - q[1] as f64).abs())
            .sum::<f64>()
            / img.px.len() as f64
    }

    /// The size error is found and taken out by itself: the result is as
    /// near the original as two resamplings allow.
    #[test]
    fn the_size_error_is_found_and_corrected() {
        let sharp = scene(600, 450);
        let bad = aberrated(&sharp, 1.004, 0.997);
        let fixed = remove_chromatic_aberration(
            &bad,
            bad.rect(),
            &ChromaticParams {
                defringe: 0,
                ..Default::default()
            },
        );
        // What a perfect correction would leave: the resampling's own blur.
        let floor = misalignment(&aberrated(&bad, 1.0 / 1.004, 1.0 / 0.997));
        let (before, after) = (misalignment(&bad), misalignment(&fixed));
        assert!(
            before > floor * 1.25,
            "the picture is aberrated: {before:.2} (floor {floor:.2})"
        );
        assert!(
            after < floor * 1.12,
            "corrected to the floor: {before:.2} -> {after:.2} (floor {floor:.2})"
        );
    }

    /// A picture without the error is left as it is.
    #[test]
    fn a_clean_picture_is_left_alone() {
        let sharp = scene(600, 450);
        let out = remove_chromatic_aberration(
            &sharp,
            sharp.rect(),
            &ChromaticParams {
                defringe: 0,
                ..Default::default()
            },
        );
        let diff = sharp.px.iter().zip(&out.px).filter(|(a, b)| a != b).count();
        assert!(
            diff * 100 < sharp.px.len(),
            "{diff} of {} pixels changed",
            sharp.px.len()
        );
    }

    /// By hand, the amounts rescale the red and blue.
    #[test]
    fn by_hand_the_channels_are_rescaled() {
        let sharp = scene(600, 450);
        let bad = aberrated(&sharp, 1.004, 1.0);
        let manual = ChromaticParams {
            auto: false,
            red: 40,
            blue: 0,
            defringe: 0,
        };
        let fixed = remove_chromatic_aberration(&bad, bad.rect(), &manual);
        let floor = misalignment(&aberrated(&bad, 1.0 / 1.004, 1.0));
        assert!(
            misalignment(&fixed) < floor * 1.05,
            "{} vs floor {floor}",
            misalignment(&fixed)
        );
        assert!(misalignment(&bad) > floor * 1.25);
        // Auto off and no amounts: nothing changes.
        let none = remove_chromatic_aberration(
            &bad,
            bad.rect(),
            &ChromaticParams {
                auto: false,
                defringe: 0,
                ..Default::default()
            },
        );
        assert_eq!(none, bad);
    }

    /// A purple fringe along an edge is pulled toward gray; a plain edge
    /// and flat colors are not touched.
    #[test]
    fn defringe_takes_out_purple_at_edges_only() {
        // Black on the left, white on the right, with a purple stripe at
        // the edge.
        let mut img = Image::new(60, 30, [0, 0, 0]);
        for y in 0..30 {
            for x in 30..60 {
                img.set(x, y, [255, 255, 255]);
            }
            for x in 28..31 {
                img.set(x, y, [170, 40, 190]);
            }
        }
        let p = ChromaticParams {
            auto: false,
            defringe: 100,
            ..Default::default()
        };
        let out = remove_chromatic_aberration(&img, img.rect(), &p);
        let purple = |i: &Image| {
            let q = i.get(29, 15);
            q[0].min(q[2]) as i32 - q[1] as i32
        };
        assert!(
            purple(&out) < purple(&img) / 2,
            "{:?} -> {:?}",
            img.get(29, 15),
            out.get(29, 15)
        );
        // A purple area far from any edge stays purple.
        let mut flat = Image::new(40, 40, [170, 40, 190]);
        flat.set(0, 0, [170, 40, 190]);
        let f = remove_chromatic_aberration(&flat, flat.rect(), &p);
        assert_eq!(f.get(20, 20), [170, 40, 190]);
        // A gray edge is not changed.
        let gray = scene(60, 30);
        let g = remove_chromatic_aberration(&gray, gray.rect(), &p);
        assert_eq!(g.get(7, 4), gray.get(7, 4));
    }
}
