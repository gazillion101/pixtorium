//! Tune → Colorize.
//!
//! The tool reduces every
//! pixel to its gray level and re-tints it with one color. The tint is a
//! linear blend between the gray level `v` (where the color component is
//! 255) and `v²/255`, a darker gamma-2 curve (where the component is 0):
//!
//! ```text
//! v   = (R + G + B + 2) / 3          // integer, rounds up a little
//! w   = v * v / 255
//! out = (v * C + (255 - C) * w) / 255   // per channel, C = color component
//! ```
//!
//! All divisions are unsigned and truncating. White keeps the gray image
//! unchanged, black gives `v²/255` and a pure hue keeps the gray level in its
//! own channel while darkening the others.

use crate::core::{Image, Rect, Rgb};

/// Default tint color: black (a missing stored color reads as 0).
pub const DEFAULT_COLOR: Rgb = [0, 0, 0];

/// A sample packed color, `327496` (0x04FF48: blue, green, red bytes from
/// the top), which is R=72, G=255, B=4.
pub const SAMPLE_COLOR: Rgb = [72, 255, 4];

/// Parameters of Colorize. The dialog has one color well and a pipette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorizeParams {
    /// Tint color (any RGB).
    pub color: Rgb,
}

impl Default for ColorizeParams {
    fn default() -> Self {
        ColorizeParams {
            color: DEFAULT_COLOR,
        }
    }
}

/// Converts a COLORREF (low byte = red) to RGB.
pub fn packed_to_rgb(c: u32) -> Rgb {
    [c as u8, (c >> 8) as u8, (c >> 16) as u8]
}

/// One pixel through Colorize.
#[inline]
pub fn colorize_pixel(p: Rgb, color: Rgb) -> Rgb {
    // (R+G+B+2)/3.
    let v = (p[0] as u32 + p[1] as u32 + p[2] as u32).div_ceil(3);
    let w = v * v / 255;
    color.map(|c| {
        let c = c as u32;
        ((v * c + (255 - c) * w) / 255) as u8
    })
}

fn clip(src: &Image, roi: Rect) -> Rect {
    let x = roi.x.min(src.w);
    let y = roi.y.min(src.h);
    Rect {
        x,
        y,
        w: roi.w.min(src.w - x),
        h: roi.h.min(src.h - y),
    }
}

/// **Tune → Colorize**. Re-tints the ROI with `params.color` (see the
/// module docs for the formula). Pixels outside the ROI are copied.
pub fn colorize(src: &Image, roi: Rect, params: &ColorizeParams) -> Image {
    let mut out = src.clone();
    let roi = clip(src, roi);
    for y in roi.y..roi.y + roi.h {
        for p in &mut out.row_mut(y)[roi.x..roi.x + roi.w] {
            *p = colorize_pixel(*p, params.color);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                im.set(
                    x,
                    y,
                    [(x * 17 + y) as u8, (y * 13) as u8, (x * 5 + y * 3) as u8],
                );
            }
        }
        im
    }

    #[test]
    fn known_values() {
        // v = (270+2)/3 = 90, w = 8100/255 = 31.
        assert_eq!(colorize_pixel([90, 90, 90], [255, 0, 0]), [90, 31, 31]);
        // White keeps the gray level, black gives v²/255.
        assert_eq!(colorize_pixel([10, 20, 31], [255, 255, 255]), [21, 21, 21]);
        assert_eq!(colorize_pixel([10, 20, 31], [0, 0, 0]), [1, 1, 1]);
        assert_eq!(colorize_pixel([255, 255, 255], [0, 0, 0]), [255; 3]);
        assert_eq!(colorize_pixel([0, 0, 0], [200, 7, 99]), [0; 3]);
        assert_eq!(packed_to_rgb(327496), SAMPLE_COLOR);
    }

    #[test]
    fn roi_and_determinism() {
        let im = gradient(12, 9);
        let roi = Rect {
            x: 3,
            y: 2,
            w: 4,
            h: 5,
        };
        let p = ColorizeParams {
            color: [200, 100, 50],
        };
        let a = colorize(&im, roi, &p);
        assert_eq!(a, colorize(&im, roi, &p));
        for y in 0..9 {
            for x in 0..12 {
                if !roi.contains(x, y) {
                    assert_eq!(a.get(x, y), im.get(x, y));
                } else {
                    assert_eq!(a.get(x, y), colorize_pixel(im.get(x, y), p.color));
                }
            }
        }
    }

    #[test]
    fn degenerate_sizes() {
        let p = ColorizeParams::default();
        for (w, h) in [(1, 1), (1, 7), (7, 1)] {
            let im = gradient(w, h);
            let _ = colorize(&im, im.rect(), &p);
            // A ROI that hangs over the edge is clipped.
            let r = Rect {
                x: w - 1,
                y: h - 1,
                w: 10,
                h: 10,
            };
            let _ = colorize(&im, r, &p);
            let r = Rect {
                x: 50,
                y: 50,
                w: 10,
                h: 10,
            };
            assert_eq!(colorize(&im, r, &p), im);
        }
    }

    #[test]
    fn default_is_plausible() {
        let im = gradient(16, 16);
        let out = colorize(&im, im.rect(), &ColorizeParams::default());
        // Black tint: gray, never brighter than the mean.
        for (o, i) in out.px.iter().zip(&im.px) {
            assert!(o[0] == o[1] && o[1] == o[2]);
            let v = (i[0] as u32 + i[1] as u32 + i[2] as u32).div_ceil(3);
            assert!(o[0] as u32 <= v);
        }
    }
}
