//! Shared helpers.  The work areas of these tools are bottom-up: row 0 is
//! the *bottom* of the picture and every row-dependent formula (gradient
//! direction, generator row order, texture tiling phase, stitch offsets)
//! is written in bottom-up row numbers.  The functions take ordinary
//! top-down `Image`s and convert with `yb = h - 1 - y`.

use crate::core::{Image, Rect, Rgb};

#[inline]
pub fn bu(h: usize, y: usize) -> usize {
    h - 1 - y
}

/// ROI columns clipped to the image: (first column, width).
pub fn roi_x(src: &Image, roi: Rect) -> (usize, usize) {
    let x0 = roi.x.min(src.w);
    let x1 = roi.x.saturating_add(roi.w).min(src.w);
    (x0, x1.saturating_sub(x0))
}

/// ROI rows in bottom-up numbering, clipped: (first bottom-up row, count).
pub fn roi_bu(src: &Image, roi: Rect) -> (usize, usize) {
    let y0 = roi.y.min(src.h);
    let y1 = roi.y.saturating_add(roi.h).min(src.h);
    (src.h - y1, y1.saturating_sub(y0))
}

#[inline]
pub fn clamp_u8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

#[inline]
pub fn max3(c: Rgb) -> u8 {
    c[0].max(c[1]).max(c[2])
}
