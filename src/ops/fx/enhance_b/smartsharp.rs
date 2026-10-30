//! Enhancement → Smartsharp.
//!
//! Adaptive unsharp masking. For a pixel `c` the per-channel mean `m` of the
//! window *excluding the center* is taken, and `S = m_r + m_g + m_b`,
//! `C = c_r + c_g + c_b`. If the center is darker than its surround by more
//! than `3·Gap` (`C < S - 3·Gap`) and more than `100 - Degree` percent of the
//! window pixels are themselves darker than `S - 3·Gap` (or symmetrically for
//! brighter), every channel is sharpened:
//! `out = c + (c - m) · Contrast / 50`. Otherwise the pixel is unchanged.
//! With the defaults (all 0) the filter is the identity.

use crate::core::{Image, Rect};
use crate::ops::develop::color::par_fill;
use crate::ops::fx::enhance_b::common::{clamp_u8, clip_roi};
use crate::ops::fx::enhance_b::sigma_common::{box_sums, bsum, normalize_cell};

#[derive(Clone, Debug, PartialEq)]
pub struct SmartsharpParams {
    /// "Contrast": sharpening strength 0..=100; gain = Contrast/50 (0..2). Default 0.
    pub contrast: i32,
    /// "Degree": 0..=100. A pixel is sharpened only if
    /// more than `100 - Degree` % of its window lies on its side of the
    /// band. 0 = never, 100 = always. Default 0.
    pub degree: i32,
    /// "Gap": 0..=100 dead band in levels (per channel). Default 0.
    pub gap: i32,
    /// "CellX": window width, odd, >= 3 (default 3).
    pub cell_x: usize,
    /// "CellY": window height, odd, >= 3 (default 3).
    pub cell_y: usize,
}

impl Default for SmartsharpParams {
    fn default() -> Self {
        // Defaults: cell 3×3, Contrast, Degree and Gap 0.
        SmartsharpParams {
            contrast: 0,
            degree: 0,
            gap: 0,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

pub fn smartsharp(src: &Image, roi: Rect, params: &SmartsharpParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let cx = normalize_cell(params.cell_x);
    let cy = normalize_cell(params.cell_y);
    let (hx, hy) = (cx / 2, cy / 2);
    let n = (cx * cy) as i32;
    let contrast = params.contrast.clamp(0, 100);
    let threshold = 100 - params.degree.clamp(0, 100);
    let gap3 = 3 * params.gap.clamp(0, 100);
    let sums = box_sums(src, roi, cx, cy);

    // Brightness sums of the ROI plus a halo, coordinates clamped.
    let bw = roi.w + 2 * hx;
    let bh = roi.h + 2 * hy;
    let mut bright = Vec::with_capacity(bw * bh);
    for j in 0..bh {
        let y = roi.y as isize - hy as isize + j as isize;
        for i in 0..bw {
            let x = roi.x as isize - hx as isize + i as isize;
            bright.push(bsum(src.get_clamped(x, y)) as i32);
        }
    }

    par_fill(&mut out, roi, |dx, dy| {
        let (x, y) = (roi.x + dx, roi.y + dy);
        {
            let p = src.get(x, y);
            let s = sums[dy * roi.w + dx];
            let mut m = [0i32; 3];
            for c in 0..3 {
                m[c] = (s[c] as i32 - p[c] as i32) / (n - 1);
            }
            let ssum = m[0] + m[1] + m[2];
            let csum = bsum(p) as i32;
            let count = |pred: &dyn Fn(i32) -> bool| -> i32 {
                let mut k = 0;
                for j in dy..dy + cy {
                    for &b in &bright[j * bw + dx..j * bw + dx + cx] {
                        if pred(b) {
                            k += 1;
                        }
                    }
                }
                k
            };
            let apply = if ssum - gap3 > csum {
                count(&|b| b < ssum - gap3) * 100 / n > threshold
            } else if ssum + gap3 < csum {
                count(&|b| b > ssum + gap3) * 100 / n > threshold
            } else {
                false
            };
            if apply {
                let mut o = p;
                for c in 0..3 {
                    let v = p[c] as i32;
                    o[c] = clamp_u8(v + (v - m[c]) * contrast / 50);
                }
                Some(o)
            } else {
                None
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    fn spot(center: u8) -> Image {
        let mut img = Image::new(3, 3, [100; 3]);
        img.set(1, 1, [center; 3]);
        img
    }

    fn p(contrast: i32, degree: i32, gap: i32) -> SmartsharpParams {
        SmartsharpParams {
            contrast,
            degree,
            gap,
            cell_x: 3,
            cell_y: 3,
        }
    }

    #[test]
    fn defaults_are_identity() {
        let img = gradient(16, 16);
        assert_eq!(
            smartsharp(&img, img.rect(), &SmartsharpParams::default()),
            img
        );
    }

    #[test]
    fn known_values() {
        let img = spot(160);
        let out = smartsharp(&img, img.rect(), &p(50, 100, 0));
        // Center: m = 800/8 = 100, S = 300 < C = 480; 1 of 9 brighter
        // (11 % > 0): 160 + (160-100)*50/50 = 220.
        assert_eq!(out.get(1, 1), [220; 3]);
        // Corner: clamped window holds the center once, m = 860/8 = 107,
        // S = 321 > C = 300; 8 of 9 darker: 100 + (100-107) = 93.
        assert_eq!(out.get(0, 0), [93; 3]);
        // Degree 80 -> needs > 20 % brighter; 11 % is not enough.
        let out = smartsharp(&img, img.rect(), &p(50, 80, 0));
        assert_eq!(out.get(1, 1), [160; 3]);
        // Gap 20 (3*20 = 60): |480-300| > 60 still sharpened.
        let out = smartsharp(&img, img.rect(), &p(50, 100, 20));
        assert_eq!(out.get(1, 1), [220; 3]);
        // Gap 60 (180): 480 - 300 = 180 is not > 180: untouched.
        let out = smartsharp(&img, img.rect(), &p(50, 100, 60));
        assert_eq!(out.get(1, 1), [160; 3]);
    }

    #[test]
    fn deterministic_and_roi() {
        let img = gradient(20, 15);
        let roi = Rect {
            x: 5,
            y: 0,
            w: 15,
            h: 8,
        };
        let q = p(80, 90, 5);
        let a = smartsharp(&img, roi, &q);
        assert_eq!(a, smartsharp(&img, roi, &q));
        assert_outside_untouched(&img, &a, roi);
    }

    #[test]
    fn plausible_on_gradient() {
        // Sharpening increases local contrast: total variation should not drop.
        let img = gradient(32, 32);
        let out = smartsharp(&img, img.rect(), &p(60, 100, 2));
        let tv = |im: &Image| -> i64 {
            let mut t = 0i64;
            for y in 0..im.h {
                for x in 1..im.w {
                    for c in 0..3 {
                        t += (im.get(x, y)[c] as i64 - im.get(x - 1, y)[c] as i64).abs();
                    }
                }
            }
            t
        };
        assert_ne!(out, img);
        assert!(tv(&out) >= tv(&img));
    }

    #[test]
    fn no_panic() {
        smoke(|i, r| smartsharp(i, r, &p(100, 100, 0)));
        let huge = SmartsharpParams {
            contrast: i32::MAX,
            degree: i32::MIN,
            gap: i32::MAX,
            cell_x: usize::MAX,
            cell_y: usize::MAX,
        };
        smoke(|i, r| smartsharp(i, r, &huge));
    }
}
