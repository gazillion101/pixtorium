//! **Hot wax** (Artistic effects): the
//! picture as if coated in wax of a color. Two passes, all in integers but
//! one square root:
//!
//! 1. An edge map: a grey copy (the channels' mean, truncated), then a
//!    Sobel operator whose taps are 2 pixels apart, its magnitude
//!    `trunc(sqrt(gx² + gy²))` clamped to 255.
//! 2. Each channel mixed with the coating color by `coating` percent, then
//!    darkened by the edge: `o = ((c·(100−k) + F·k) / 100) · (255 − e) / 255`,
//!    every division truncating.
//!
//! Neighbors outside the picture repeat the edge pixels, so a
//! whole-picture run has no dark frame at its border.

use crate::core::{Image, Rect, Rgb};

/// The stride-2 Sobel magnitude of the grey picture at (x, y), edges
/// repeated, clamped to 255.
fn edge(grey: &[i32], w: usize, h: usize, x: usize, y: usize) -> u32 {
    let g = |dx: i64, dy: i64| {
        let sx = (x as i64 + dx).clamp(0, w as i64 - 1) as usize;
        let sy = (y as i64 + dy).clamp(0, h as i64 - 1) as usize;
        grey[sy * w + sx]
    };
    let (nw, n, ne) = (g(-2, -2), g(0, -2), g(2, -2));
    let (we, ea) = (g(-2, 0), g(2, 0));
    let (sw, s, se) = (g(-2, 2), g(0, 2), g(2, 2));
    let gx = 2 * (we - ea) + nw + sw - ne - se;
    let gy = 2 * (n - s) + nw + ne - sw - se;
    let m = ((gx as f64) * (gx as f64) + (gy as f64) * (gy as f64)).sqrt() as u32;
    m.min(255)
}

/// Hot wax over `roi`: `coating` 0..100 percent of `color`, darkened along
/// the picture's edges.
pub fn hot_wax(src: &Image, roi: Rect, coating: u32, color: Rgb) -> Image {
    let (w, h) = (src.w, src.h);
    let mut out = src.clone();
    if w == 0 || h == 0 {
        return out;
    }
    let k = coating.min(100) as i32;
    let grey: Vec<i32> = src
        .px
        .iter()
        .map(|p| (p[0] as i32 + p[1] as i32 + p[2] as i32) / 3)
        .collect();
    for y in roi.y..(roi.y + roi.h).min(h) {
        for x in roi.x..(roi.x + roi.w).min(w) {
            let e = edge(&grey, w, h, x, y) as i32;
            let c = src.get(x, y);
            let v: Rgb = std::array::from_fn(|ch| {
                let t = (c[ch] as i32 * (100 - k) + color[ch] as i32 * k) / 100;
                (t * (255 - e) / 255) as u8
            });
            out.set(x, y, v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat picture has no edges: each pixel is the plain mix, every
    /// division truncating.
    #[test]
    fn a_flat_picture_is_the_mix() {
        let src = Image::new(10, 10, [200, 100, 50]);
        let out = hot_wax(&src, src.rect(), 50, [0, 0, 0]);
        assert_eq!(out.get(5, 5), [100, 50, 25]);
        let out = hot_wax(&src, src.rect(), 30, [255, 255, 255]);
        // (200·70 + 255·30)/100 = 216; (100·70 + 7650)/100 = 146; (3500 + 7650)/100 = 111
        assert_eq!(out.get(5, 5), [216, 146, 111]);
        assert_eq!(
            hot_wax(&src, src.rect(), 0, [0, 0, 0]),
            src,
            "no coating, no edges"
        );
        // No dark frame at the picture's border (edges repeat, no 0 padding).
        assert_eq!(out.get(0, 0), [216, 146, 111]);
    }

    /// Along an edge the result darkens, more for a stronger edge; far from
    /// it the mix is untouched; outside the roi nothing changes.
    #[test]
    fn edges_darken() {
        let mut src = Image::new(20, 10, [40, 40, 40]);
        for y in 0..10 {
            for x in 10..20 {
                src.set(x, y, [200, 200, 200]);
            }
        }
        let out = hot_wax(&src, src.rect(), 0, [0, 0, 0]);
        // gx at the step = 4·160 = 640 > 255: black along it.
        assert_eq!(out.get(10, 5), [0, 0, 0]);
        assert_eq!(out.get(3, 5), [40, 40, 40]);
        assert_eq!(out.get(16, 5), [200, 200, 200]);
        let half = hot_wax(
            &src,
            Rect {
                x: 0,
                y: 0,
                w: 5,
                h: 10,
            },
            0,
            [0, 0, 0],
        );
        assert_eq!(half.get(10, 5), [200, 200, 200], "outside the roi");
    }
}
