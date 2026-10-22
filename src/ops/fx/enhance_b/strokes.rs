//! Effects → Strokes.
//!
//! Rows are processed top to bottom. Each pixel looks at the already
//! processed pixel diagonally up-left of it; if the two brightnesses
//! (`(r+g+b)/3`, integer) differ by less than the tolerance, the pixel takes
//! that neighbor's color. Colors therefore smear along the down-right
//! diagonal into stroke-like streaks that stop at edges.
//!
//! See `specs/enhance_b.md`.

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::enhance_b::common::clip_roi;

/// Parameters of Strokes.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokesParams {
    /// Tolerance, 0..=255, default 32. A pixel is replaced by its
    /// up-left neighbor when their brightness differs by less than this.
    pub tolerance: i32,
}

impl Default for StrokesParams {
    fn default() -> Self {
        StrokesParams { tolerance: 32 }
    }
}

impl StrokesParams {
    pub const MIN: i32 = 0;
    pub const MAX: i32 = 255;
}

#[inline]
fn bright(c: Rgb) -> i32 {
    (c[0] as i32 + c[1] as i32 + c[2] as i32) / 3
}

/// Strokes. Pixels outside `roi` are unchanged; the effect reads only
/// pixels inside the ROI.
pub fn strokes(src: &Image, roi: Rect, params: &StrokesParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let tol = params
        .tolerance
        .clamp(StrokesParams::MIN, StrokesParams::MAX);
    // Previous output row (ROI-relative). The first ROI row is copied.
    // For a selection not touching the top edge, the first row is the
    // selection's own top row, not image row 0.
    let mut prev: Vec<Rgb> = src.row(roi.y)[roi.x..roi.x + roi.w].to_vec();
    let mut cur: Vec<Rgb> = vec![[0; 3]; roi.w];
    for y in roi.y + 1..roi.y + roi.h {
        let row = &src.row(y)[roi.x..roi.x + roi.w];
        for i in 0..roi.w {
            let c = row[i];
            // Leftmost column: the neighbor is the pixel itself (no change).
            let n = if i == 0 { c } else { prev[i - 1] };
            cur[i] = if (bright(c) - bright(n)).abs() < tol {
                n
            } else {
                c
            };
        }
        out.row_mut(y)[roi.x..roi.x + roi.w].copy_from_slice(&cur);
        std::mem::swap(&mut prev, &mut cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    #[test]
    fn smoke_sizes() {
        smoke(|img, r| strokes(img, r, &StrokesParams::default()));
        smoke(|img, r| strokes(img, r, &StrokesParams { tolerance: 1000 }));
        smoke(|img, r| strokes(img, r, &StrokesParams { tolerance: -5 }));
    }

    #[test]
    fn deterministic_and_roi() {
        let img = gradient(23, 17);
        let r = Rect {
            x: 3,
            y: 4,
            w: 12,
            h: 9,
        };
        let a = strokes(&img, r, &StrokesParams::default());
        let b = strokes(&img, r, &StrokesParams::default());
        assert_eq!(a, b);
        assert_outside_untouched(&img, &a, r);
        // First ROI row is copied.
        for x in r.x..r.x + r.w {
            assert_eq!(a.get(x, r.y), img.get(x, r.y));
        }
    }

    #[test]
    fn zero_tolerance_is_identity() {
        let img = gradient(9, 9);
        let out = strokes(&img, img.rect(), &StrokesParams { tolerance: 0 });
        assert_eq!(out, img);
    }

    #[test]
    fn max_tolerance_propagates_diagonal() {
        // Tolerance 255: every pixel (not in column 0 or row 0) copies its
        // up-left neighbor, so pixel (x,y) = src(x-k, 0) or src(0, y-k).
        let img = gradient(6, 5);
        let out = strokes(&img, img.rect(), &StrokesParams { tolerance: 255 });
        for y in 0..5 {
            for x in 0..6 {
                let k = x.min(y);
                assert_eq!(out.get(x, y), img.get(x - k, y - k));
            }
        }
    }

    #[test]
    fn known_values() {
        // brightness 100 vs 120: diff 20 < 32 → copy; 100 vs 140: keep.
        let mut img = Image::new(2, 2, [0; 3]);
        img.set(0, 0, [100, 100, 100]);
        img.set(1, 1, [120, 120, 120]);
        let out = strokes(&img, img.rect(), &StrokesParams::default());
        assert_eq!(out.get(1, 1), [100, 100, 100]);
        img.set(1, 1, [140, 140, 140]);
        let out = strokes(&img, img.rect(), &StrokesParams::default());
        assert_eq!(out.get(1, 1), [140, 140, 140]);
        // Truncating brightness: (1+1+0)/3 = 0 vs 0 → diff 0 < 1.
        let mut img = Image::new(2, 2, [0; 3]);
        img.set(1, 1, [1, 1, 0]);
        let out = strokes(&img, img.rect(), &StrokesParams { tolerance: 1 });
        assert_eq!(out.get(1, 1), [0, 0, 0]);
    }
}
