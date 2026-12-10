//! Enhancement → Sigma Filter.
//!
//! Standard sigma filter: each channel becomes the mean of those window
//! values `v` with `|v - c| < Gap` (strict), `c` being the center value.
//! The center always qualifies when `Gap > 0`; with `Gap = 0` nothing
//! qualifies and the pixel is left unchanged.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_b::common::clip_roi;
use crate::ops::fx::enhance_b::sigma_common::normalize_cell;

#[derive(Clone, Debug, PartialEq)]
pub struct SigmaFilterParams {
    /// "Gap": tolerance in levels, 0..=32 (default 32).
    pub gap: i32,
    /// "CellX": window width, odd, >= 3 (default 3).
    pub cell_x: usize,
    /// "CellY": window height, odd, >= 3 (default 3).
    pub cell_y: usize,
}

impl Default for SigmaFilterParams {
    fn default() -> Self {
        // Defaults: Gap 32, cell 3×3.
        SigmaFilterParams {
            gap: 32,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

pub fn sigma_filter(src: &Image, roi: Rect, params: &SigmaFilterParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let gap = params.gap.clamp(0, 255);
    if gap == 0 {
        return out;
    }
    let hx = (normalize_cell(params.cell_x) / 2) as isize;
    let hy = (normalize_cell(params.cell_y) / 2) as isize;
    let (w, h) = (src.w as isize, src.h as isize);
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let p = src.get(x, y);
            let mut sum = [0u32; 3];
            let mut cnt = [0u32; 3];
            // Neighbors outside the image are skipped; columns outside the
            // ROI are read from the image.
            let y0 = (y as isize - hy).max(0);
            let y1 = (y as isize + hy).min(h - 1);
            let x0 = (x as isize - hx).max(0);
            let x1 = (x as isize + hx).min(w - 1);
            for ny in y0..=y1 {
                let row = src.row(ny as usize);
                for q in &row[x0 as usize..=x1 as usize] {
                    for c in 0..3 {
                        let v = q[c] as i32;
                        if (v - p[c] as i32).abs() < gap {
                            sum[c] += v as u32;
                            cnt[c] += 1;
                        }
                    }
                }
            }
            // A channel with a count of 0 keeps the source value (only
            // possible with Gap = 0, handled above).
            let mut o = p;
            for c in 0..3 {
                if let Some(mean) = sum[c].checked_div(cnt[c]) {
                    o[c] = mean.min(255) as u8;
                }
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
        let p = SigmaFilterParams::default();
        // Outlier (|190-100| >= 32) is kept, and does not leak out.
        let img = spot(190);
        let out = sigma_filter(&img, img.rect(), &p);
        assert_eq!(out.get(1, 1), [190; 3]);
        assert_eq!(out.get(0, 0), [100; 3]);
        // Small noise is averaged: center (800+110)/9 = 101; corner sees
        // only 4 in-image pixels: (300+110)/4 = 102.
        let img = spot(110);
        let out = sigma_filter(&img, img.rect(), &p);
        assert_eq!(out.get(1, 1), [101; 3]);
        assert_eq!(out.get(0, 0), [102; 3]);
    }

    #[test]
    fn gap_strict_and_zero() {
        let img = spot(132);
        // |132-100| = 32 is not < 32: untouched.
        assert_eq!(
            sigma_filter(&img, img.rect(), &SigmaFilterParams::default()),
            img
        );
        let p = SigmaFilterParams {
            gap: 0,
            ..Default::default()
        };
        let g = gradient(9, 9);
        assert_eq!(sigma_filter(&g, g.rect(), &p), g);
    }

    #[test]
    fn deterministic_and_roi() {
        let img = gradient(20, 15);
        let roi = Rect {
            x: 0,
            y: 5,
            w: 20,
            h: 10,
        };
        let a = sigma_filter(&img, roi, &SigmaFilterParams::default());
        assert_eq!(a, sigma_filter(&img, roi, &SigmaFilterParams::default()));
        assert_outside_untouched(&img, &a, roi);
    }

    #[test]
    fn plausible_on_gradient() {
        let img = gradient(32, 32);
        let out = sigma_filter(&img, img.rect(), &SigmaFilterParams::default());
        for (a, b) in img.px.iter().zip(&out.px) {
            for c in 0..3 {
                // A result can only move by less than Gap.
                assert!((a[c] as i32 - b[c] as i32).abs() < 32);
            }
        }
    }

    #[test]
    fn no_panic() {
        smoke(|i, r| sigma_filter(i, r, &SigmaFilterParams::default()));
        let huge = SigmaFilterParams {
            gap: i32::MAX,
            cell_x: usize::MAX,
            cell_y: usize::MAX,
        };
        smoke(|i, r| sigma_filter(i, r, &huge));
    }
}
