//! Effects → Accidents: Explosions, Storm (Gravity, Wind, Wash Out),
//! Patches, 3D Mosaic and Posterize.

pub mod accid;
pub mod black_hole;
pub mod mosaic3d;
pub mod patches;
pub mod posterize;
pub mod splash;
pub mod wash;

pub use crate::core::{Image, LcgRand, Rect, Rgb};

/// Clip `roi` to the image; `None` if nothing is left to process.
pub(crate) fn clip_roi(src: &Image, roi: Rect) -> Option<Rect> {
    if src.w == 0 || src.h == 0 || src.px.len() != src.w * src.h {
        return None;
    }
    let x0 = roi.x.min(src.w);
    let y0 = roi.y.min(src.h);
    let x1 = roi.x.saturating_add(roi.w).min(src.w);
    let y1 = roi.y.saturating_add(roi.h).min(src.h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

/// Copies `r` out of `src` as a bottom-up work area.
///
/// A work area is stored like a DIB: row 0 is the *bottom* line of the
/// area, and rows are processed in increasing row-index order, i.e. bottom
/// to top. Every op here runs its arithmetic on such a bottom-up copy;
/// directions (gravity, angles, bevel faces, tile anchoring) and the order
/// in which random numbers are drawn are defined in that frame.
pub(crate) fn wa_from_roi(src: &Image, r: Rect) -> Image {
    let mut a = Image::new(r.w, r.h, [0; 3]);
    for k in 0..r.h {
        let y = r.y + r.h - 1 - k;
        a.row_mut(k).copy_from_slice(&src.row(y)[r.x..r.x + r.w]);
    }
    a
}

/// Writes a bottom-up work area back into `out` at `r` (inverse of
/// [`wa_from_roi`]).
pub(crate) fn wa_to_roi(out: &mut Image, r: Rect, a: &Image) {
    for k in 0..r.h {
        let y = r.y + r.h - 1 - k;
        out.row_mut(y)[r.x..r.x + r.w].copy_from_slice(a.row(k));
    }
}

/// Bilinear sample of a work area at the 1/16-pixel position `(u, v)`
/// (pixel centers at multiples of 16), reads clamped to the area.
///
/// The weights are `(16-f)` / `f` products summing to 256, with rounding,
/// so an exactly hit pixel comes back unchanged (weights on a 0..15 scale
/// would sum to less than 256 and darken every sample by a few levels).
pub(crate) fn sample_bilinear(a: &Image, u: i64, v: i64) -> Rgb {
    let (w, h) = (a.w as i64, a.h as i64);
    let (x0, y0) = (u >> 4, v >> 4);
    let (fx, fy) = (u & 15, v & 15);
    let cx = |x: i64| x.clamp(0, w - 1) as usize;
    let cy = |y: i64| y.clamp(0, h - 1) as usize;
    let p00 = a.get(cx(x0), cy(y0));
    let p10 = a.get(cx(x0 + 1), cy(y0));
    let p01 = a.get(cx(x0), cy(y0 + 1));
    let p11 = a.get(cx(x0 + 1), cy(y0 + 1));
    let w00 = (16 - fx) * (16 - fy);
    let w10 = fx * (16 - fy);
    let w01 = (16 - fx) * fy;
    let w11 = fx * fy;
    let mut o = [0u8; 3];
    for c in 0..3 {
        let s =
            p00[c] as i64 * w00 + p10[c] as i64 * w10 + p01[c] as i64 * w01 + p11[c] as i64 * w11;
        o[c] = ((s + 128) >> 8).clamp(0, 255) as u8;
    }
    o
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;

    /// Small synthetic RGB gradient used by every module's tests.
    pub fn gradient(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let r = (x * 255 / w.max(2).saturating_sub(1).max(1)).min(255) as u8;
                let g = (y * 255 / h.max(2).saturating_sub(1).max(1)).min(255) as u8;
                let b = ((x * 7 + y * 13) % 256) as u8;
                img.set(x, y, [r, g, b]);
            }
        }
        img
    }

    /// Asserts every pixel outside `roi` equals the source.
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

    /// Odd sizes and ROIs at the edges must not panic.
    pub fn smoke(f: impl Fn(&Image, Rect) -> Image) {
        for &(w, h) in &[(1, 1), (1, 7), (7, 1), (2, 2), (5, 3), (33, 17)] {
            let img = gradient(w, h);
            let full = img.rect();
            let out = f(&img, full);
            assert_eq!((out.w, out.h), (w, h));
            let edge = Rect {
                x: w - 1,
                y: h - 1,
                w: 1,
                h: 1,
            };
            let out = f(&img, edge);
            assert_outside_untouched(&img, &out, edge);
            let over = Rect {
                x: w / 2,
                y: h / 2,
                w: w * 3,
                h: h * 3,
            };
            let _ = f(&img, over);
            let empty = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            assert_eq!(f(&img, empty), img);
        }
    }
}
