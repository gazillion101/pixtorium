//! Shared plumbing of the "Sigma" filter family (Sharpsmooth, Sigma Filter,
//! Smartsharp; Demoire and Shadows up use the same frame).
//!
//! All of them work on a `CellX × CellY` window centered on the pixel:
//! columns `x - CellX/2 ..= x + CellX/2`, rows `y - CellY/2 ..= y + CellY/2`.
//! The dialogs force both sizes to odd values `>= 3`
//! (`v = max(v, 3); v = 2*(v/2) + 1`). We cap at [`MAX_CELL`] to bound
//! the per-pixel cost.

use crate::core::{Image, Rect, Rgb};

/// Upper limit we impose on CellX / CellY.
pub const MAX_CELL: usize = 63;
/// Lower limit enforced by the dialogs.
pub const MIN_CELL: usize = 3;

/// The dialog's normalization: at least 3, forced odd; plus our cap.
pub fn normalize_cell(v: usize) -> usize {
    let v = v.clamp(MIN_CELL, MAX_CELL);
    (v / 2) * 2 + 1
}

/// Brightness-sum (`r + g + b`) of a pixel.
#[inline]
pub fn bsum(c: Rgb) -> u32 {
    c[0] as u32 + c[1] as u32 + c[2] as u32
}

/// Per-channel sums over the `cx × cy` window of every ROI pixel, with
/// coordinates clamped to the image (edge replication). Result is indexed
/// `dy * roi.w + dx`. `cx`, `cy` must be odd.
///
/// Computed as running column sums (rows outside the image are replaced by
/// the nearest valid row; columns are clamped to the image, see the spec).
pub fn box_sums(src: &Image, roi: Rect, cx: usize, cy: usize) -> Vec<[u32; 3]> {
    let hx = (cx / 2) as isize;
    let hy = (cy / 2) as isize;
    let ncols = roi.w + 2 * hx as usize;
    let mut out = Vec::with_capacity(roi.w * roi.h);
    let mut colsum = vec![[0u32; 3]; ncols];
    for dy in 0..roi.h {
        let y = (roi.y + dy) as isize;
        for (i, cs) in colsum.iter_mut().enumerate() {
            let x = roi.x as isize - hx + i as isize;
            let mut s = [0u32; 3];
            for r in -hy..=hy {
                let p = src.get_clamped(x, y + r);
                for c in 0..3 {
                    s[c] += p[c] as u32;
                }
            }
            *cs = s;
        }
        let mut s = [0u32; 3];
        for cs in &colsum[..cx] {
            for c in 0..3 {
                s[c] += cs[c];
            }
        }
        out.push(s);
        for j in 1..roi.w {
            let add = colsum[j + cx - 1];
            let sub = colsum[j - 1];
            for c in 0..3 {
                s[c] = s[c] + add[c] - sub[c];
            }
            out.push(s);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::gradient;

    #[test]
    fn normalize() {
        assert_eq!(normalize_cell(0), 3);
        assert_eq!(normalize_cell(4), 5);
        assert_eq!(normalize_cell(5), 5);
        assert_eq!(normalize_cell(1000), MAX_CELL);
    }

    #[test]
    fn box_sums_match_naive() {
        let img = gradient(9, 6);
        let roi = Rect {
            x: 2,
            y: 1,
            w: 5,
            h: 4,
        };
        let s = box_sums(&img, roi, 5, 3);
        for dy in 0..roi.h {
            for dx in 0..roi.w {
                let mut n = [0u32; 3];
                for r in -1..=1isize {
                    for q in -2..=2isize {
                        let p =
                            img.get_clamped((roi.x + dx) as isize + q, (roi.y + dy) as isize + r);
                        for c in 0..3 {
                            n[c] += p[c] as u32;
                        }
                    }
                }
                assert_eq!(s[dy * roi.w + dx], n);
            }
        }
    }
}
