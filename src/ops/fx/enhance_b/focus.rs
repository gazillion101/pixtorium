//! Effects → Focus.
//!
//! One strength for the whole selection: positive values smooth (blur),
//! negative values sharpen. The row processing (a smoothing and a sharpening
//! kernel) is the same as Soft focus with `In = Out`, so this delegates to
//! that engine; see [`crate::ops::fx::enhance_b::soft_focus`] for the
//! algorithm and the bottom-row handling.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_b::soft_focus::focus_engine;

/// Parameters of Focus. Dialog "Focus:" -255..255 (scroll bar "Sharp" ←
/// 0 → "Smooth"), default 0.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FocusParams {
    /// -255..=255: < 0 sharpens, > 0 smooths, 0 leaves the image unchanged.
    pub focus: i32,
}

/// Effects → Focus.
pub fn focus(src: &Image, roi: Rect, params: &FocusParams) -> Image {
    focus_engine(src, roi, params.focus, params.focus)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};
    use crate::ops::fx::enhance_b::soft_focus::{SoftFocusParams, soft_focus};

    #[test]
    fn default_is_identity() {
        let img = gradient(9, 7);
        assert_eq!(focus(&img, img.rect(), &FocusParams::default()), img);
    }

    #[test]
    fn equals_soft_focus_with_equal_ends() {
        let img = gradient(12, 10);
        for f in [-255, -40, 17, 255] {
            let a = focus(&img, img.rect(), &FocusParams { focus: f });
            let b = soft_focus(&img, img.rect(), &SoftFocusParams { inner: f, outer: f });
            assert_eq!(a, b);
        }
    }

    #[test]
    fn known_two_by_two() {
        // 2x2, k = 32 (smooth), single channel values:
        // row0 = [0, 100] -> fwd [0, 50] -> bwd x=1 identity -> [0, 50]
        // row1 = [200, 0] -> fwd [200, 100] -> [200, 100]; last row: no
        // top-down step; bottom-up: row0 = K(row1, row0):
        // (200*32+0*32)/64=100, (100*32+50*32)/64=75.
        let mut img = Image::new(2, 2, [0; 3]);
        img.set(1, 0, [100; 3]);
        img.set(0, 1, [200; 3]);
        let o = focus(&img, img.rect(), &FocusParams { focus: 32 });
        assert_eq!(o.get(0, 0), [100; 3]);
        assert_eq!(o.get(1, 0), [75; 3]);
        assert_eq!(o.get(0, 1), [200; 3]);
        assert_eq!(o.get(1, 1), [100; 3]);
    }

    #[test]
    fn sharpen_increases_edge_contrast() {
        let mut img = Image::new(12, 4, [80; 3]);
        for y in 0..4 {
            for x in 6..12 {
                img.set(x, y, [160; 3]);
            }
        }
        let o = focus(&img, img.rect(), &FocusParams { focus: -255 });
        // Sharpening overshoots on both sides of the step.
        assert!(o.px.iter().any(|p| p[0] > 160) && o.px.iter().any(|p| p[0] < 80));
        let roi = Rect {
            x: 2,
            y: 1,
            w: 5,
            h: 2,
        };
        let o = focus(&img, roi, &FocusParams { focus: -255 });
        assert_outside_untouched(&img, &o, roi);
        assert_eq!(o, focus(&img, roi, &FocusParams { focus: -255 }));
    }

    #[test]
    fn no_panic() {
        for f in [-255, 0, 255, i32::MAX, i32::MIN] {
            smoke(|img, r| focus(img, r, &FocusParams { focus: f }));
        }
    }
}
