//! Local Decontrast and Local Contrast.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_a::common::{
    MAX_CELL, box_row, clamp_u8, clip_roi, identity_weights, norm_cell,
};

// ---------------------------------------------------------------------------
// Local Decontrast
// ---------------------------------------------------------------------------

/// Enhancement → Local Decontrast.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalDecontrastParams {
    /// "Gap": 0..=100, default 0. Half-width of the
    /// band around the local mean that is left untouched.
    pub gap: u32,
    /// "Degree": 0..=100 %, default 0 (= no change).
    /// How much of the excursion beyond the band is removed.
    pub degree: u32,
    /// "CellX": odd, >= 3, default 3.
    pub cell_x: usize,
    /// "CellY": odd, >= 3, default 3.
    pub cell_y: usize,
}

impl Default for LocalDecontrastParams {
    fn default() -> Self {
        LocalDecontrastParams {
            gap: 0,
            degree: 0,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

/// Compresses values that stray from the local mean.
///
/// Per channel: `m = S / N` (box mean incl. center, truncated),
/// `hi = min(m + gap, 255)`, `lo = max(m - gap, 0)`, `k = 100 - degree`;
/// `v > hi → hi + (v - hi)·k / 100`, `v < lo → lo + (v - lo)·k / 100`
/// (C division, truncating toward zero), otherwise unchanged.
pub fn local_decontrast(src: &Image, roi: Rect, params: &LocalDecontrastParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let cx = norm_cell(params.cell_x, MAX_CELL);
    let cy = norm_cell(params.cell_y, MAX_CELL);
    let n = (cx * cy) as i64;
    let gap = params.gap.min(100) as i64;
    let k = 100 - params.degree.min(100) as i64;
    let ident = identity_weights();
    let mut colsum = Vec::new();
    let mut sums = Vec::new();
    for y in roi.y..roi.y + roi.h {
        box_row(src, roi, y, (cx, cy), &ident, &mut colsum, &mut sums);
        for (j, s) in sums.iter().enumerate() {
            let x = roi.x + j;
            let v = src.get(x, y);
            let mut o = [0u8; 3];
            for c in 0..3 {
                let m = s[c] / n;
                let hi = (m + gap).min(255);
                let lo = (m - gap).max(0);
                let vc = v[c] as i64;
                let r = if vc > hi {
                    hi + (vc - hi) * k / 100
                } else if vc < lo {
                    lo + (vc - lo) * k / 100
                } else {
                    vc
                };
                o[c] = clamp_u8(r);
            }
            out.set(x, y, o);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Local Contrast
// ---------------------------------------------------------------------------

/// Enhancement → Local Contrast.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalContrastParams {
    /// "Contrast": 0..=32 (%), default 0. How far the local brightness range
    /// is stretched toward 0 and 255.
    pub contrast: u32,
    /// "CellX": odd, >= 3, default 3.
    pub cell_x: usize,
    /// "CellY": odd, >= 3, default 3.
    pub cell_y: usize,
}

impl Default for LocalContrastParams {
    fn default() -> Self {
        LocalContrastParams {
            contrast: 0,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

/// Local min/max stretch driven by brightness.
///
/// Over the window (rows clamped, columns outside the image skipped) take
/// the max and min of `R+G+B`; `mx = max/3`, `mn = min/3` (truncated).
/// With `c = contrast`: `hi = mx + (255 - mx)·c/100`, `lo = mn - mn·c/100`,
/// and every channel maps `v' = (v - mn)·(hi - lo) / max(mx - mn, 1) + lo`
/// (C division), clamped.
///
/// When `mx == mn` (a constant-brightness neighborhood) the pixel is left
/// unchanged; the formula would divide by 1 with a zero-width target range
/// at `c = 0` and turn it into the gray `mn` (darkening or saturating it
/// for c > 0).
pub fn local_contrast(src: &Image, roi: Rect, params: &LocalContrastParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let cx = norm_cell(params.cell_x, MAX_CELL);
    let cy = norm_cell(params.cell_y, MAX_CELL);
    let hx = (cx / 2) as isize;
    let hy = (cy / 2) as isize;
    let c = params.contrast.min(32) as i64;
    let ext = roi.w + 2 * hx as usize;
    // per extended column: Some((max, min)) of R+G+B over the window rows
    let mut cols: Vec<Option<(i64, i64)>> = Vec::with_capacity(ext);
    for y in roi.y..roi.y + roi.h {
        cols.clear();
        for i in 0..ext {
            let x = roi.x as isize + i as isize - hx;
            if x < 0 || x >= src.w as isize {
                cols.push(None);
                continue;
            }
            let mut mx = 0i64;
            let mut mn = 800i64;
            for dy in -hy..=hy {
                let p = src.get_clamped(x, y as isize + dy);
                let b = p[0] as i64 + p[1] as i64 + p[2] as i64;
                mx = mx.max(b);
                mn = mn.min(b);
            }
            cols.push(Some((mx, mn)));
        }
        for j in 0..roi.w {
            let mut maxb = 0i64;
            let mut minb = 800i64;
            for (bmx, bmn) in cols[j..j + cx].iter().flatten() {
                maxb = maxb.max(*bmx);
                minb = minb.min(*bmn);
            }
            let x = roi.x + j;
            let v = src.get(x, y);
            let mx = maxb / 3;
            let mn = minb / 3;
            if mx <= mn {
                // Constant brightness: unchanged (see doc comment).
                continue;
            }
            let hi = mx + (255 - mx) * c / 100;
            let lo = mn - mn * c / 100;
            let range = mx - mn;
            let scale = hi - lo;
            let mut o = [0u8; 3];
            for ch in 0..3 {
                o[ch] = clamp_u8((v[ch] as i64 - mn) * scale / range + lo);
            }
            out.set(x, y, o);
        }
    }
    out
}
