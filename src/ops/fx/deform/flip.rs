//! Transformation → Flip.
//!
//! The "Flipping Area" dialog: two toggle buttons in a "Direction" group,
//! *Horizontal* and *Vertical*. They are independent check buttons, so both
//! can be on at once (= 180° rotation of the area). Defaults: Horizontal on,
//! Vertical off.
//!
//! Per row the output pixel at column `i` of the area's bounding rectangle
//! takes the source column `w − 1 − i` (if Horizontal) and row `h − 1 − j`
//! (if Vertical); no interpolation, an exact mirror. For a non-rectangular
//! selection the source pixel must also lie inside the selection shape,
//! otherwise the destination pixel is left alone; with a rectangular ROI that
//! is always true.
//!
//! For one direction the result is identical to the separate menu commands
//! `transform::flip_horizontal/vertical`.

use crate::core::{Image, Rect};

use crate::ops::fx::deform::common::clamp_roi;

#[derive(Clone, Debug, PartialEq)]
pub struct FlipParams {
    /// Mirror left ↔ right (default on).
    pub horizontal: bool,
    /// Mirror top ↔ bottom (default off).
    pub vertical: bool,
}

impl Default for FlipParams {
    fn default() -> Self {
        FlipParams {
            horizontal: true,
            vertical: false,
        }
    }
}

/// Mirror the pixels of `roi` horizontally and/or vertically.
pub fn flip(src: &Image, roi: Rect, params: &FlipParams) -> Image {
    let mut out = src.clone();
    let Some(r) = clamp_roi(roi, src.w, src.h) else {
        return out;
    };
    for j in 0..r.h {
        let sj = if params.vertical { r.h - 1 - j } else { j };
        for i in 0..r.w {
            let si = if params.horizontal { r.w - 1 - i } else { i };
            out.set(r.x + i, r.y + j, src.get(r.x + si, r.y + sj));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::deform::common::{gradient, outside_unchanged};

    #[test]
    fn horizontal_default_mirrors_columns() {
        let img = gradient(9, 6);
        let roi = Rect {
            x: 2,
            y: 1,
            w: 5,
            h: 4,
        };
        let out = flip(&img, roi, &FlipParams::default());
        assert_eq!(out.get(2, 1), img.get(6, 1));
        assert_eq!(out.get(4, 3), img.get(4, 3));
        assert!(outside_unchanged(&img, &out, roi));
        assert_eq!(flip(&out, roi, &FlipParams::default()), img);
    }

    #[test]
    fn both_is_180_rotation() {
        let img = gradient(7, 5);
        let p = FlipParams {
            horizontal: true,
            vertical: true,
        };
        let out = flip(&img, img.rect(), &p);
        assert_eq!(out.get(0, 0), img.get(6, 4));
        assert_eq!(out.get(6, 0), img.get(0, 4));
    }

    #[test]
    fn neither_is_identity_and_degenerate_sizes() {
        let img = gradient(5, 5);
        let p = FlipParams {
            horizontal: false,
            vertical: false,
        };
        assert_eq!(flip(&img, img.rect(), &p), img);
        for (w, h) in [(1, 1), (1, 7), (7, 1)] {
            let img = gradient(w, h);
            let p = FlipParams {
                horizontal: true,
                vertical: true,
            };
            let _ = flip(&img, img.rect(), &p);
            let _ = flip(
                &img,
                Rect {
                    x: w - 1,
                    y: h - 1,
                    w: 10,
                    h: 10,
                },
                &p,
            );
            let _ = flip(
                &img,
                Rect {
                    x: 50,
                    y: 0,
                    w: 1,
                    h: 1,
                },
                &p,
            );
        }
    }
}
