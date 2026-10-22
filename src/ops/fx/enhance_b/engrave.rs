//! Effects → Engrave.
//!
//! Produces a black-and-white line drawing. A per-column "carried
//! brightness" buffer runs down the image; each pixel compares its own
//! brightness `(r+g+b)/3` with the carried value of the pixel diagonally
//! up-left. A difference greater than "Lightness" marks a black pixel and
//! restarts the carried value; otherwise the pixel is white and inherits
//! the carried value, so lines form where the brightness drifts away from a
//! diagonal run.
//!
//! See `specs/enhance_b.md`.

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::enhance_b::common::clip_roi;

/// Parameters of Engrave.
#[derive(Clone, Debug, PartialEq)]
pub struct EngraveParams {
    /// Lightness, 0..=255, default 10. Brightness difference
    /// above which a pixel becomes black. Smaller = more lines.
    pub lightness: i32,
}

impl Default for EngraveParams {
    fn default() -> Self {
        EngraveParams { lightness: 10 }
    }
}

impl EngraveParams {
    pub const MIN: i32 = 0;
    pub const MAX: i32 = 255;
}

const BLACK: Rgb = [0, 0, 0];
const WHITE: Rgb = [255, 255, 255];

#[inline]
fn bright(c: Rgb) -> i32 {
    (c[0] as i32 + c[1] as i32 + c[2] as i32) / 3
}

/// Engrave. Pixels outside `roi` are unchanged; only ROI pixels are read.
pub fn engrave(src: &Image, roi: Rect, params: &EngraveParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let tol = params
        .lightness
        .clamp(EngraveParams::MIN, EngraveParams::MAX);
    let mut carried: Vec<i32> = vec![0; roi.w];

    // First ROI row: plain threshold at 128, carried = brightness.
    // For a selection below the top edge this is the selection's own top
    // row; it is written left to right, not mirrored.
    {
        let y = roi.y;
        for i in 0..roi.w {
            let l = bright(src.get(roi.x + i, y));
            carried[i] = l;
            out.set(roi.x + i, y, if l > 128 { WHITE } else { BLACK });
        }
    }
    for y in roi.y + 1..roi.y + roi.h {
        // Walk right to left updating `carried` in place, so
        // `carried[i-1]` still holds the previous row's value.
        for i in (0..roi.w).rev() {
            let l = bright(src.get(roi.x + i, y));
            let p = if i == 0 { l } else { carried[i - 1] };
            if (l - p).abs() > tol {
                carried[i] = l;
                out.set(roi.x + i, y, BLACK);
            } else {
                carried[i] = p;
                out.set(roi.x + i, y, WHITE);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    #[test]
    fn smoke_sizes() {
        smoke(|img, r| engrave(img, r, &EngraveParams::default()));
        smoke(|img, r| {
            engrave(
                img,
                r,
                &EngraveParams {
                    lightness: i32::MAX,
                },
            )
        });
        smoke(|img, r| {
            engrave(
                img,
                r,
                &EngraveParams {
                    lightness: i32::MIN,
                },
            )
        });
    }

    #[test]
    fn deterministic_roi_and_binary() {
        let img = gradient(31, 19);
        let r = Rect {
            x: 2,
            y: 5,
            w: 20,
            h: 10,
        };
        let a = engrave(&img, r, &EngraveParams::default());
        assert_eq!(a, engrave(&img, r, &EngraveParams::default()));
        assert_outside_untouched(&img, &a, r);
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let p = a.get(x, y);
                assert!(p == BLACK || p == WHITE);
            }
        }
    }

    #[test]
    fn flat_image_is_white_after_first_row() {
        let img = Image::new(5, 4, [50, 50, 50]);
        let out = engrave(&img, img.rect(), &EngraveParams::default());
        // First row thresholded (50 <= 128 → black), rest white.
        for x in 0..5 {
            assert_eq!(out.get(x, 0), BLACK);
            for y in 1..4 {
                assert_eq!(out.get(x, y), WHITE);
            }
        }
    }

    #[test]
    fn known_values() {
        // Row 0: 128 → black, 129 → white. Row 1 pixel 1 vs carried[0]=128:
        // 139 (diff 11 > 10) → black; 138 (diff 10) → white.
        let mut img = Image::new(2, 2, [0; 3]);
        img.set(0, 0, [128, 128, 128]);
        img.set(1, 0, [129, 129, 129]);
        img.set(1, 1, [139, 139, 139]);
        let out = engrave(&img, img.rect(), &EngraveParams::default());
        assert_eq!(out.get(0, 0), BLACK);
        assert_eq!(out.get(1, 0), WHITE);
        assert_eq!(out.get(1, 1), BLACK);
        assert_eq!(out.get(0, 1), WHITE);
        img.set(1, 1, [138, 138, 138]);
        let out = engrave(&img, img.rect(), &EngraveParams::default());
        assert_eq!(out.get(1, 1), WHITE);
    }

    #[test]
    fn carried_value_propagates() {
        // Brightness ramps by 4 per row along the diagonal: each step is
        // within tolerance of the *carried* (start) value until the drift
        // exceeds 10, then a black pixel restarts it.
        let mut img = Image::new(6, 6, [0; 3]);
        for k in 0..6 {
            let v = (100 + 4 * k) as u8;
            img.set(k, k, [v, v, v]);
        }
        let out = engrave(&img, img.rect(), &EngraveParams::default());
        // k=1: 104 vs 100 white; k=2: 108 white; k=3: 112 (12) black;
        // k=4: 116 vs 112 white; k=5: 120 vs 112 white.
        let got: Vec<bool> = (1..6).map(|k| out.get(k, k) == BLACK).collect();
        assert_eq!(got, vec![false, false, true, false, false]);
    }
}
