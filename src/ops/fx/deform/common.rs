//! Helpers shared by the deformation ports.

#[cfg(test)]
use crate::core::Image;
use crate::core::Rect;

/// Clamp a rectangle to the image; `None` if the intersection is empty.
pub fn clamp_roi(roi: Rect, w: usize, h: usize) -> Option<Rect> {
    let x1 = roi.x.saturating_add(roi.w).min(w);
    let y1 = roi.y.saturating_add(roi.h).min(h);
    if roi.x >= x1 || roi.y >= y1 {
        return None;
    }
    Some(Rect {
        x: roi.x,
        y: roi.y,
        w: x1 - roi.x,
        h: y1 - roi.y,
    })
}

/// Synthetic RGB gradient used by the tests of every module.
#[cfg(test)]
pub fn gradient(w: usize, h: usize) -> Image {
    let mut img = Image::new(w, h, [0; 3]);
    for y in 0..h {
        for x in 0..w {
            img.set(
                x,
                y,
                [
                    (x * 255 / w.max(2).saturating_sub(1).max(1)).min(255) as u8,
                    (y * 255 / h.max(2).saturating_sub(1).max(1)).min(255) as u8,
                    ((x * 7 + y * 13) % 256) as u8,
                ],
            );
        }
    }
    img
}

/// Pixels outside `roi` equal in both images.
#[cfg(test)]
pub fn outside_unchanged(a: &Image, b: &Image, roi: Rect) -> bool {
    for y in 0..a.h {
        for x in 0..a.w {
            if !roi.contains(x, y) && a.get(x, y) != b.get(x, y) {
                return false;
            }
        }
    }
    true
}
