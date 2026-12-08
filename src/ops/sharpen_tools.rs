//! Filters › Deblur and High pass (UX-354).
//!
//! - Deblur undoes a blur of a known kind: the streak of a shaken camera
//!   (a line of a length and a direction) or a soft blur (a Gaussian), by
//!   Richardson-Lucy deconvolution of the lightness (a few rounds of
//!   "blur the guess, compare with the picture, correct the guess"), the
//!   colors following. The corrections are damped by `noise`, which also
//!   keeps rings from forming at edges.
//! - High pass keeps what changes quickly: the picture minus its blur.
//!   Sharpen lays it over the picture as an overlay blend, which strengthens
//!   edges without clipping the shadows and highlights; Detail gives it
//!   alone around mid-gray, to use as a layer; Low gives the blur itself
//!   (the other half of a frequency separation).

use crate::core::{Image, Rect};
use crate::ops::oil_paint::{prepared, rows, wide_blurred};

/// What a deblur undoes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blur {
    /// A streak: a camera that moved.
    Motion,
    /// A soft, even blur.
    Gaussian,
}

/// Deblur's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct DeblurParams {
    pub kind: Blur,
    /// The streak's length, or the soft blur's size, pixels.
    pub size: u32,
    /// The streak's direction, degrees from horizontal.
    pub angle: i32,
    /// How hard to work, 1..=100.
    pub strength: u32,
    /// How much to hold back for noise and rings, 0..=100.
    pub noise: u32,
}

impl Default for DeblurParams {
    fn default() -> Self {
        DeblurParams {
            kind: Blur::Motion,
            size: 8,
            angle: 0,
            strength: 40,
            noise: 30,
        }
    }
}

/// A blur's kernel.
pub(crate) enum Kernel {
    /// A set of taps (dx, dy, weight), adding up to one.
    Taps(Vec<(i32, i32, f32)>),
    /// A Gaussian, as its one-dimensional half-width taps (separable).
    Gauss(Vec<f32>),
}

impl Kernel {
    fn new(kind: Blur, size: u32, angle: i32) -> Kernel {
        match kind {
            Blur::Motion => {
                let len = size.max(1) as f32;
                let (s, c) = (angle as f32).to_radians().sin_cos();
                let n = (len * 3.0).ceil() as usize + 1;
                let mut taps: std::collections::BTreeMap<(i32, i32), f32> = Default::default();
                for i in 0..n {
                    let t = (i as f32 / (n - 1).max(1) as f32 - 0.5) * (len - 1.0).max(0.0);
                    let (x, y) = (t * c, t * s);
                    let (x0, y0) = (x.floor(), y.floor());
                    let (fx, fy) = (x - x0, y - y0);
                    for (dx, dy, w) in [
                        (0, 0, (1.0 - fx) * (1.0 - fy)),
                        (1, 0, fx * (1.0 - fy)),
                        (0, 1, (1.0 - fx) * fy),
                        (1, 1, fx * fy),
                    ] {
                        if w > 1e-4 {
                            *taps.entry((x0 as i32 + dx, y0 as i32 + dy)).or_default() += w;
                        }
                    }
                }
                let total: f32 = taps.values().sum();
                Kernel::Taps(
                    taps.into_iter()
                        .map(|((x, y), w)| (x, y, w / total))
                        .collect(),
                )
            }
            Blur::Gaussian => {
                let sigma = (size.max(1) as f32 / 2.0).max(0.4);
                let r = (sigma * 3.0).ceil() as i32;
                let k: Vec<f32> = (-r..=r)
                    .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
                    .collect();
                let sum: f32 = k.iter().sum();
                Kernel::Gauss(k.iter().map(|v| v / sum).collect())
            }
        }
    }

    /// `v` blurred by the kernel (`adjoint`: by the kernel turned around,
    /// which is what the corrections need), edges held. Each tap is added
    /// to a whole row at once, in the taps' order, so every pixel's sum is
    /// made in the same order as one pixel at a time would make it.
    fn apply(&self, v: &[f32], w: usize, h: usize, adjoint: bool) -> Vec<f32> {
        let row = |y: i64| y.clamp(0, h as i64 - 1) as usize;
        match self {
            Kernel::Taps(taps) => {
                let sign: i64 = if adjoint { 1 } else { -1 };
                let reach = taps.iter().map(|t| t.0.unsigned_abs()).max().unwrap_or(0) as usize;
                let (wide, across) = widened(v, w, h, reach);
                rows(h, |y| {
                    let mut acc = vec![-0.0f32; w];
                    for &(dx, dy, wt) in taps {
                        let from = row(y as i64 + sign * dy as i64) * across
                            + (reach as i64 + sign * dx as i64) as usize;
                        for (a, &p) in acc.iter_mut().zip(&wide[from..from + w]) {
                            *a += wt * p;
                        }
                    }
                    acc
                })
            }
            Kernel::Gauss(k) => {
                let r = k.len() / 2;
                let (wide, across) = widened(v, w, h, r);
                let level: Vec<f32> = rows(h, |y| {
                    let mut acc = vec![-0.0f32; w];
                    for (i, &ki) in k.iter().enumerate() {
                        let from = y * across + i;
                        for (a, &p) in acc.iter_mut().zip(&wide[from..from + w]) {
                            *a += ki * p;
                        }
                    }
                    acc
                });
                rows(h, |y| {
                    let mut acc = vec![-0.0f32; w];
                    for (i, &ki) in k.iter().enumerate() {
                        let from = row(y as i64 + i as i64 - r as i64) * w;
                        for (a, &p) in acc.iter_mut().zip(&level[from..from + w]) {
                            *a += ki * p;
                        }
                    }
                    acc
                })
            }
        }
    }

    /// [`Kernel::apply`] worked out one pixel at a time, for the tests to
    /// hold it to.
    #[cfg(test)]
    fn apply_plainly(&self, v: &[f32], w: usize, h: usize, adjoint: bool) -> Vec<f32> {
        let at = |x: i64, y: i64| {
            v[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
        };
        match self {
            Kernel::Taps(taps) => {
                let sign = if adjoint { 1 } else { -1 };
                rows(h, |y| {
                    (0..w)
                        .map(|x| {
                            taps.iter()
                                .map(|&(dx, dy, wt)| {
                                    wt * at(
                                        x as i64 + (sign * dx) as i64,
                                        y as i64 + (sign * dy) as i64,
                                    )
                                })
                                .sum()
                        })
                        .collect()
                })
            }
            Kernel::Gauss(k) => {
                let r = (k.len() / 2) as i64;
                let across: Vec<f32> = rows(h, |y| {
                    (0..w)
                        .map(|x| {
                            (-r..=r)
                                .map(|i| k[(i + r) as usize] * at(x as i64 + i, y as i64))
                                .sum()
                        })
                        .collect()
                });
                let atc = |x: i64, y: i64| {
                    across
                        [y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
                };
                rows(h, |y| {
                    (0..w)
                        .map(|x| {
                            (-r..=r)
                                .map(|i| k[(i + r) as usize] * atc(x as i64, y as i64 + i))
                                .sum()
                        })
                        .collect()
                })
            }
        }
    }
}

/// `v` with each row's ends repeated `reach` times, and the width of a row
/// of it: a tap `dx` to the side of column `x` is then at `reach + x + dx`
/// with no test at the picture's sides.
fn widened(v: &[f32], w: usize, h: usize, reach: usize) -> (Vec<f32>, usize) {
    let across = w + 2 * reach;
    let mut wide = Vec::with_capacity(across * h);
    for line in v.chunks_exact(w).take(h) {
        wide.extend(std::iter::repeat_n(line[0], reach));
        wide.extend_from_slice(line);
        wide.extend(std::iter::repeat_n(line[w - 1], reach));
    }
    (wide, across)
}

fn lightness(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// The lightness `y`, deconvolved by `kernel` over `rounds` rounds.
fn richardson_lucy(
    y: &[f32],
    w: usize,
    h: usize,
    kernel: &Kernel,
    rounds: usize,
    damp: f32,
) -> Vec<f32> {
    let mut guess = y.to_vec();
    for _ in 0..rounds {
        let blurred = kernel.apply(&guess, w, h, false);
        let ratio: Vec<f32> = rows(h, |r| {
            let at = r * w..(r + 1) * w;
            y[at.clone()]
                .iter()
                .zip(&blurred[at])
                .map(|(o, b)| (1.0 + (o / b.max(1e-3) - 1.0) * damp).clamp(0.5, 2.0))
                .collect()
        });
        let correction = kernel.apply(&ratio, w, h, true);
        // Raised to a power, the corrections converge in fewer rounds. The
        // power in double precision, rounded: the same on every system,
        // where the single-precision one differs in its last bit and the
        // rounds multiply that.
        guess = rows(h, |r| {
            let at = r * w..(r + 1) * w;
            guess[at.clone()]
                .iter()
                .zip(&correction[at])
                .map(|(g, c)| (*g * (*c as f64).powf(1.6f32 as f64) as f32).clamp(0.0, 1.0))
                .collect()
        });
    }
    guess
}

/// What a deblur with these settings does: the blur it undoes, over how
/// many rounds, and how much of each correction it takes.
pub(crate) fn plan(p: &DeblurParams) -> (Kernel, usize, f32) {
    let kernel = Kernel::new(p.kind, p.size, p.angle);
    let rounds = 4 + (p.strength.clamp(1, 100) as f32 * 0.4) as usize;
    let damp = 1.0 - p.noise.min(100) as f32 / 160.0;
    (kernel, rounds, damp)
}

/// Deblurs `roi` of `src`; pixels outside are unchanged.
pub fn deblur(src: &Image, roi: Rect, p: &DeblurParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let (kernel, rounds, damp) = plan(p);
    // The floor keeps the ratios of dark pixels sane.
    let y: Vec<f32> = c.iter().map(|&q| lightness(q).max(0.004)).collect();
    let better = richardson_lucy(&y, w, h, &kernel, rounds, damp);
    for yy in 0..h {
        for x in 0..w {
            let i = yy * w + x;
            let scale = better[i] / y[i];
            let px = c[i].map(|v| (v * scale * 255.0).round().clamp(0.0, 255.0) as u8);
            out.set(roi.x + x, roi.y + yy, px);
        }
    }
    out
}

/// What a high pass gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighMode {
    /// The detail laid over the picture (an overlay blend).
    Sharpen,
    /// The detail alone, around mid-gray.
    Detail,
    /// The blur: what the detail is taken from.
    Low,
}

/// High pass's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct HighPassParams {
    /// The blur's radius, pixels: detail finer than this is kept.
    pub radius: u32,
    /// How strong the detail is, percent.
    pub amount: u32,
    pub mode: HighMode,
    /// Sharpen the lightness only, so colors do not shift.
    pub lightness_only: bool,
}

impl Default for HighPassParams {
    fn default() -> Self {
        HighPassParams {
            radius: 8,
            amount: 100,
            mode: HighMode::Sharpen,
            lightness_only: true,
        }
    }
}

/// The overlay blend of `a` with `b`: it strengthens contrast without
/// clipping.
fn overlay(a: f32, b: f32) -> f32 {
    if a < 0.5 {
        2.0 * a * b
    } else {
        1.0 - 2.0 * (1.0 - a) * (1.0 - b)
    }
}

/// High pass on `roi` of `src`; pixels outside are unchanged.
pub fn high_pass(src: &Image, roi: Rect, p: &HighPassParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, _)) = prepared(src, roi, 0, 1.0) else {
        return out;
    };
    let sigma = (p.radius.max(1) as f32 / 2.0).max(0.5);
    let planes: Vec<Vec<f32>> = (0..3)
        .map(|k| wide_blurred(&c.iter().map(|q| q[k]).collect::<Vec<f32>>(), w, h, sigma))
        .collect();
    let gain = p.amount.clamp(1, 300) as f32 / 100.0;
    for yy in 0..h {
        for x in 0..w {
            let i = yy * w + x;
            let low = [planes[0][i], planes[1][i], planes[2][i]];
            let px = match p.mode {
                HighMode::Low => low,
                HighMode::Detail => {
                    [0, 1, 2].map(|k| (0.5 + (c[i][k] - low[k]) * gain).clamp(0.0, 1.0))
                }
                HighMode::Sharpen => {
                    if p.lightness_only {
                        let (y, yl) = (lightness(c[i]), lightness(low));
                        let d = overlay(y, (0.5 + (y - yl) * gain).clamp(0.0, 1.0)) - y;
                        c[i].map(|v| (v + d).clamp(0.0, 1.0))
                    } else {
                        [0, 1, 2].map(|k| {
                            overlay(c[i][k], (0.5 + (c[i][k] - low[k]) * gain).clamp(0.0, 1.0))
                        })
                    }
                }
            };
            out.set(roi.x + x, roi.y + yy, px.map(|v| (v * 255.0).round() as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with edges and thin lines, in lightness.
    fn scene(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let block = ((x / 12) + (y / 12)) % 2 == 0;
                let line = x % 17 == 3;
                let v = if line {
                    240
                } else if block {
                    60
                } else {
                    190
                };
                img.set(x, y, [v, v, v]);
            }
        }
        img
    }

    /// `img` blurred by the kernel (as a camera would).
    fn blurred_by(img: &Image, kernel: &Kernel) -> Image {
        let (w, h) = (img.w, img.h);
        let v: Vec<f32> = img.px.iter().map(|p| p[0] as f32 / 255.0).collect();
        let b = kernel.apply(&v, w, h, false);
        let mut out = img.clone();
        for (i, p) in out.px.iter_mut().enumerate() {
            let g = (b[i] * 255.0).round() as u8;
            *p = [g, g, g];
        }
        out
    }

    fn error(a: &Image, b: &Image) -> f64 {
        a.px.iter()
            .zip(&b.px)
            .map(|(p, q)| (p[0] as f64 - q[0] as f64).powi(2))
            .sum::<f64>()
            / a.px.len() as f64
    }

    /// Each kernel, either way round, gives bit for bit what one pixel at
    /// a time gives, on pictures narrower and shorter than its reach too.
    #[test]
    fn a_kernel_is_its_plain_sum_bit_for_bit() {
        for (w, h) in [(53usize, 37usize), (3, 2), (1, 1), (2, 40)] {
            let v: Vec<f32> = (0..w * h)
                .map(|i| ((i * 2654435761) % 1009) as f32 / 1009.0)
                .collect();
            for kernel in [
                Kernel::new(Blur::Motion, 9, 0),
                Kernel::new(Blur::Motion, 14, 33),
                Kernel::new(Blur::Motion, 6, -120),
                Kernel::new(Blur::Motion, 1, 90),
                Kernel::new(Blur::Gaussian, 1, 0),
                Kernel::new(Blur::Gaussian, 7, 0),
            ] {
                for adjoint in [false, true] {
                    let fast = kernel.apply(&v, w, h, adjoint);
                    let plain = kernel.apply_plainly(&v, w, h, adjoint);
                    assert!(
                        fast.iter()
                            .zip(&plain)
                            .all(|(a, b)| a.to_bits() == b.to_bits()),
                        "{w}x{h}, adjoint {adjoint}"
                    );
                }
            }
        }
    }

    /// A streak taken out of a picture is mostly put back.
    #[test]
    fn deblur_undoes_a_motion_streak() {
        let sharp = scene(96, 72);
        let p = DeblurParams {
            size: 9,
            angle: 0,
            strength: 100,
            noise: 0,
            ..Default::default()
        };
        let blurry = blurred_by(&sharp, &Kernel::new(Blur::Motion, 9, 0));
        let fixed = deblur(&blurry, blurry.rect(), &p);
        let (before, after) = (error(&sharp, &blurry), error(&sharp, &fixed));
        assert!(after < before * 0.6, "error {before:.0} -> {after:.0}");
    }

    /// The same along a slanted streak.
    #[test]
    fn deblur_follows_the_direction() {
        let sharp = scene(96, 72);
        let blurry = blurred_by(&sharp, &Kernel::new(Blur::Motion, 9, 40));
        let right = deblur(
            &blurry,
            blurry.rect(),
            &DeblurParams {
                size: 9,
                angle: 40,
                strength: 80,
                noise: 10,
                ..Default::default()
            },
        );
        let wrong = deblur(
            &blurry,
            blurry.rect(),
            &DeblurParams {
                size: 9,
                angle: -40,
                strength: 80,
                noise: 10,
                ..Default::default()
            },
        );
        assert!(
            error(&sharp, &right) < error(&sharp, &wrong),
            "{} vs {}",
            error(&sharp, &right),
            error(&sharp, &wrong)
        );
        assert!(error(&sharp, &right) < error(&sharp, &blurry) * 0.6);
    }

    /// A soft blur too.
    #[test]
    fn deblur_undoes_a_soft_blur() {
        let sharp = scene(96, 72);
        let blurry = blurred_by(&sharp, &Kernel::new(Blur::Gaussian, 4, 0));
        let p = DeblurParams {
            kind: Blur::Gaussian,
            size: 4,
            strength: 100,
            noise: 0,
            ..Default::default()
        };
        let fixed = deblur(&blurry, blurry.rect(), &p);
        assert!(
            error(&sharp, &fixed) < error(&sharp, &blurry) * 0.75,
            "{} -> {}",
            error(&sharp, &blurry),
            error(&sharp, &fixed)
        );
    }

    /// A flat picture stays flat, the area limits the work, and the colors
    /// of an edge stay as they were.
    #[test]
    fn deblur_leaves_flat_areas_and_colors_alone() {
        let flat = Image::new(40, 30, [120, 90, 60]);
        let out = deblur(&flat, flat.rect(), &DeblurParams::default());
        for p in &out.px {
            assert!(
                (p[0] as i32 - 120).abs() <= 1 && (p[2] as i32 - 60).abs() <= 1,
                "{p:?}"
            );
        }
        let img = scene(60, 40);
        let roi = Rect {
            x: 10,
            y: 10,
            w: 20,
            h: 20,
        };
        let o = deblur(&img, roi, &DeblurParams::default());
        assert_eq!(o.get(2, 2), img.get(2, 2));
        assert_eq!(o.get(50, 35), img.get(50, 35));
        // Red stays red-ish: the hue ratio holds.
        let mut col = Image::new(40, 20, [200, 100, 50]);
        for y in 0..20 {
            for x in 20..40 {
                col.set(x, y, [100, 50, 25]);
            }
        }
        let c2 = deblur(&col, col.rect(), &DeblurParams::default());
        let p = c2.get(10, 10);
        assert!((p[0] as f32 / p[2] as f32 - 4.0).abs() < 0.4, "{p:?}");
    }

    /// High pass: the detail of a flat picture is mid-gray; Sharpen with no
    /// amount of detail leaves a flat picture alone; Low is the blur.
    #[test]
    fn high_pass_modes() {
        let flat = Image::new(30, 30, [100, 150, 200]);
        let detail = high_pass(
            &flat,
            flat.rect(),
            &HighPassParams {
                mode: HighMode::Detail,
                ..Default::default()
            },
        );
        assert!(
            detail.get(15, 15).iter().all(|&v| (127..=128).contains(&v)),
            "{:?}",
            detail.get(15, 15)
        );
        let sharp = high_pass(&flat, flat.rect(), &HighPassParams::default());
        assert_eq!(sharp, flat);
        let low = high_pass(
            &flat,
            flat.rect(),
            &HighPassParams {
                mode: HighMode::Low,
                ..Default::default()
            },
        );
        assert_eq!(low, flat);
    }

    /// Sharpen raises the contrast at an edge and not in the middle of a
    /// flat area; it does not clip a bright edge.
    #[test]
    fn high_pass_sharpens_edges() {
        let mut img = Image::new(60, 20, [100, 100, 100]);
        for y in 0..20 {
            for x in 30..60 {
                img.set(x, y, [160, 160, 160]);
            }
        }
        let out = high_pass(
            &img,
            img.rect(),
            &HighPassParams {
                radius: 6,
                ..Default::default()
            },
        );
        assert!(
            out.get(29, 10)[0] < 100,
            "darker just before the edge: {:?}",
            out.get(29, 10)
        );
        assert!(
            out.get(30, 10)[0] > 160,
            "lighter just after it: {:?}",
            out.get(30, 10)
        );
        assert_eq!(out.get(2, 10), img.get(2, 10), "flat area untouched");
        let mut bright = Image::new(60, 20, [200, 200, 200]);
        for y in 0..20 {
            for x in 30..60 {
                bright.set(x, y, [255, 255, 255]);
            }
        }
        let b = high_pass(
            &bright,
            bright.rect(),
            &HighPassParams {
                radius: 6,
                amount: 300,
                ..Default::default()
            },
        );
        assert!(b.get(40, 10)[0] >= 250);
    }

    /// With lightness only the colors keep their balance across an edge.
    #[test]
    fn high_pass_lightness_only_keeps_the_hue() {
        let mut img = Image::new(60, 20, [200, 100, 50]);
        for y in 0..20 {
            for x in 30..60 {
                img.set(x, y, [120, 60, 30]);
            }
        }
        let by_lightness = high_pass(
            &img,
            img.rect(),
            &HighPassParams {
                radius: 6,
                ..Default::default()
            },
        );
        let by_channel = high_pass(
            &img,
            img.rect(),
            &HighPassParams {
                radius: 6,
                lightness_only: false,
                ..Default::default()
            },
        );
        let spread = |i: &Image| {
            let p = i.get(29, 10);
            p[0] as i32 - p[2] as i32
        };
        // Per channel the red and blue are pushed by different amounts, so
        // their difference moves more than with the lightness alone.
        assert!((spread(&by_channel) - 150).abs() >= (spread(&by_lightness) - 150).abs());
    }
}
