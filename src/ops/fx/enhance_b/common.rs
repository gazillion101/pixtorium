//! Helpers shared by the filters in this module.

use crate::core::{Image, Rect};

/// Clip `roi` to the image. Returns an empty rect if it lies outside.
pub fn clip_roi(src: &Image, roi: Rect) -> Rect {
    let x = roi.x.min(src.w);
    let y = roi.y.min(src.h);
    Rect {
        x,
        y,
        w: roi.w.min(src.w - x),
        h: roi.h.min(src.h - y),
    }
}

/// Saturate an `i32` to `0..=255`.
#[inline]
pub fn clamp_u8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Test helpers.
#[cfg(test)]
pub mod testutil {
    use crate::core::{Image, Rect};

    /// A deterministic RGB gradient with a little texture.
    pub fn gradient(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let r = (x * 255 / w.max(1)) as u8;
                let g = (y * 255 / h.max(1)) as u8;
                let b = (((x * 7 + y * 13) % 32) * 8) as u8;
                img.set(x, y, [r, g, b]);
            }
        }
        img
    }

    /// Asserts that every pixel outside `roi` equals the source.
    pub fn assert_outside_untouched(src: &Image, out: &Image, roi: Rect) {
        assert_eq!((src.w, src.h), (out.w, out.h));
        for y in 0..src.h {
            for x in 0..src.w {
                if !roi.contains(x, y) {
                    assert_eq!(
                        src.get(x, y),
                        out.get(x, y),
                        "pixel ({x},{y}) outside ROI changed"
                    );
                }
            }
        }
    }

    /// Runs `f` on degenerate sizes and edge ROIs; it must not panic.
    pub fn smoke<F: Fn(&Image, Rect) -> Image>(f: F) {
        for &(w, h) in &[(1, 1), (1, 7), (7, 1), (2, 2), (5, 3), (17, 11)] {
            let img = gradient(w, h);
            let out = f(&img, img.rect());
            assert_eq!((out.w, out.h), (w, h));
            // ROI touching the bottom-right edge, and an oversized ROI.
            let r = Rect {
                x: w / 2,
                y: h / 2,
                w: w - w / 2,
                h: h - h / 2,
            };
            let out = f(&img, r);
            assert_outside_untouched(&img, &out, r);
            let _ = f(
                &img,
                Rect {
                    x: 0,
                    y: 0,
                    w: w + 10,
                    h: h + 10,
                },
            );
            let _ = f(
                &img,
                Rect {
                    x: w + 3,
                    y: 0,
                    w: 4,
                    h: 4,
                },
            );
        }
    }
}
