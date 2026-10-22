//! Shared plumbing for the window filters in this module.
//!
//! All six filters share one row framework (an RGB or gray row routine per
//! output row). For output row `y` they read the `CellY` source rows
//! `y - CellY/2 ..= y - CellY/2 + CellY - 1`; rows outside the image are
//! replaced by the nearest valid row, i.e. rows are clamped to the image.
//! Columns are clamped to the image as well (`get_clamped`).

use crate::core::{Image, Rect};

/// Largest cell size accepted. The dialogs enforce a minimum (3) and force
/// odd values; the sizes are also capped so a huge parameter cannot stall
/// the editor.
pub const MAX_CELL: usize = 255;

/// The ROI clipped to the image.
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

/// Cell size as the dialogs store it: values `<= 3` become 3, everything
/// else is forced odd with `(v / 2) * 2 + 1` (so 4 -> 5, 6 -> 7), then
/// capped at `max` (which must be odd).
pub fn norm_cell(v: usize, max: usize) -> usize {
    let v = v.max(3);
    ((v / 2) * 2 + 1).min(max)
}

/// For row `y` and every ROI column, the per-channel sum of `weight[value]`
/// over the `cx × cy` window centered on the pixel, with edge replication on
/// both axes. `hx = cx / 2`, `hy = cy / 2`. Writes `roi.w` entries to `out`.
pub fn box_row(
    src: &Image,
    roi: Rect,
    y: usize,
    (cx, cy): (usize, usize),
    weight: &[i64; 256],
    colsum: &mut Vec<[i64; 3]>,
    out: &mut Vec<[i64; 3]>,
) {
    let hx = (cx / 2) as isize;
    let hy = (cy / 2) as isize;
    let ext = roi.w + 2 * hx as usize;
    colsum.clear();
    colsum.reserve(ext + 1);
    // prefix sums of the column sums over the extended (clamped) range
    colsum.push([0; 3]);
    let mut acc = [0i64; 3];
    for i in 0..ext {
        let x = roi.x as isize + i as isize - hx;
        let mut s = [0i64; 3];
        for dy in -hy..=hy {
            let p = src.get_clamped(x, y as isize + dy);
            for c in 0..3 {
                s[c] += weight[p[c] as usize];
            }
        }
        for c in 0..3 {
            acc[c] += s[c];
        }
        colsum.push(acc);
    }
    out.clear();
    for j in 0..roi.w {
        let a = colsum[j];
        let b = colsum[j + cx];
        out.push([b[0] - a[0], b[1] - a[1], b[2] - a[2]]);
    }
}

/// Identity weight table (plain sums).
pub const fn identity_weights() -> [i64; 256] {
    let mut t = [0i64; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = i as i64;
        i += 1;
    }
    t
}

#[inline]
pub fn clamp_u8(v: i64) -> u8 {
    v.clamp(0, 255) as u8
}
