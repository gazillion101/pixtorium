//! Enhancement → Sharpsmooth.
//!
//! For every pixel and channel, the local mean `m` of the `CellX × CellY`
//! window is computed. Values inside the band `[m - Gap, m + Gap]` are
//! pulled toward the mean (smoothing); values outside it are pushed further
//! away from the band edge (sharpening). Both moves are `Contrast` percent of
//! the distance.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_b::common::{clamp_u8, clip_roi};
use crate::ops::fx::enhance_b::sigma_common::{box_sums, normalize_cell};

#[derive(Clone, Debug, PartialEq)]
pub struct SharpsmoothParams {
    /// "Gap": half-width of the smoothing band around the local mean, in
    /// levels. Dialog clamps edits to 0..=32, but the default is 70; we
    /// accept 0..=255.
    pub gap: i32,
    /// "Contrast": strength in percent, 0..=100. Default 20.
    pub contrast: i32,
    /// "CellX": window width, odd, >= 3 (default 5).
    pub cell_x: usize,
    /// "CellY": window height, odd, >= 3 (default 5).
    pub cell_y: usize,
}

impl Default for SharpsmoothParams {
    fn default() -> Self {
        // Defaults: cell 5×5, Contrast 20 %, Gap 70.
        SharpsmoothParams {
            gap: 70,
            contrast: 20,
            cell_x: 5,
            cell_y: 5,
        }
    }
}

pub fn sharpsmooth(src: &Image, roi: Rect, params: &SharpsmoothParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let cx = normalize_cell(params.cell_x);
    let cy = normalize_cell(params.cell_y);
    let n = (cx * cy) as i32;
    let gap = params.gap.clamp(0, 255);
    let pct = params.contrast.clamp(0, 100);
    let sums = box_sums(src, roi, cx, cy);
    for dy in 0..roi.h {
        let y = roi.y + dy;
        for dx in 0..roi.w {
            let x = roi.x + dx;
            let s = sums[dy * roi.w + dx];
            let p = src.get(x, y);
            let mut o = p;
            for ch in 0..3 {
                let c = p[ch] as i32;
                let m = s[ch] as i32 / n;
                let hi = (m + gap).min(255);
                let lo = (m - gap).max(0);
                // Integer division truncates toward zero.
                let d = if c > hi {
                    (c - hi) * pct / 100
                } else if c < lo {
                    (c - lo) * pct / 100
                } else {
                    (m - c) * pct / 100
                };
                o[ch] = clamp_u8(c + d);
            }
            out.set(x, y, o);
        }
    }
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

    #[test]
    fn known_values() {
        // 3x3 window, mean = (8*100 + 190)/9 = 110, band [78, 142].
        let p = SharpsmoothParams {
            gap: 32,
            contrast: 50,
            cell_x: 3,
            cell_y: 3,
        };
        let img = spot(190);
        let out = sharpsmooth(&img, img.rect(), &p);
        // Center above the band: 190 + (190-142)*50/100 = 214.
        assert_eq!(out.get(1, 1), [214; 3]);
        // Corner: clamped window still holds the center once -> mean 110,
        // 100 is inside the band: 100 + (110-100)*50/100 = 105.
        assert_eq!(out.get(0, 0), [105; 3]);
    }

    #[test]
    fn negative_push() {
        // Mean (800+10)/9 = 90, band [58,122]; 10 < 58 -> 10 + (10-58)/2 = -14 -> 0.
        let p = SharpsmoothParams {
            gap: 32,
            contrast: 50,
            cell_x: 3,
            cell_y: 3,
        };
        let img = spot(10);
        assert_eq!(sharpsmooth(&img, img.rect(), &p).get(1, 1), [0; 3]);
    }

    #[test]
    fn deterministic_and_roi() {
        let img = gradient(20, 15);
        let roi = Rect {
            x: 3,
            y: 4,
            w: 9,
            h: 7,
        };
        let a = sharpsmooth(&img, roi, &SharpsmoothParams::default());
        let b = sharpsmooth(&img, roi, &SharpsmoothParams::default());
        assert_eq!(a, b);
        assert_outside_untouched(&img, &a, roi);
    }

    #[test]
    fn uniform_is_fixed_point() {
        let img = Image::new(8, 8, [77, 140, 3]);
        assert_eq!(
            sharpsmooth(&img, img.rect(), &SharpsmoothParams::default()),
            img
        );
    }

    #[test]
    fn plausible_on_gradient() {
        // A linear ramp is (almost) its own local mean: changes stay small.
        let img = gradient(32, 32);
        let out = sharpsmooth(&img, img.rect(), &SharpsmoothParams::default());
        for (a, b) in img.px.iter().zip(&out.px) {
            for c in 0..3 {
                assert!((a[c] as i32 - b[c] as i32).abs() <= 40);
            }
        }
    }

    #[test]
    fn no_panic() {
        smoke(|i, r| sharpsmooth(i, r, &SharpsmoothParams::default()));
        let huge = SharpsmoothParams {
            gap: i32::MAX,
            contrast: i32::MIN,
            cell_x: usize::MAX,
            cell_y: 0,
        };
        smoke(|i, r| sharpsmooth(i, r, &huge));
    }
}
