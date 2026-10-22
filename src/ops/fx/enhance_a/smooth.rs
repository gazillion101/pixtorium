//! Harmonic smoothing, True Despeckle, Unsharp Mask.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_a::common::{
    MAX_CELL, box_row, clamp_u8, clip_roi, identity_weights, norm_cell,
};

// ---------------------------------------------------------------------------
// Harmonic smoothing
// ---------------------------------------------------------------------------

/// Enhancement → Harmonic smoothing.
#[derive(Clone, Debug, PartialEq)]
pub struct HarmonicSmoothingParams {
    /// "CellX": window width, odd, >= 3 (default 3). Even values are rounded
    /// up to the next odd number, values < 3 become 3, capped at [`MAX_CELL`].
    pub cell_x: usize,
    /// "CellY": window height, same rules (default 3).
    pub cell_y: usize,
    /// Use the coarse 1024-based integer arithmetic (see the function
    /// docs). Default `false`.
    pub legacy_precision: bool,
}

impl Default for HarmonicSmoothingParams {
    fn default() -> Self {
        HarmonicSmoothingParams {
            cell_x: 3,
            cell_y: 3,
            legacy_precision: false,
        }
    }
}

const LEGACY_WEIGHTS: [i64; 256] = {
    let mut t = [0i64; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = 1024 / (i as i64 + 1);
        i += 1;
    }
    t
};

const HP_SHIFT: u32 = 24;
const HP_WEIGHTS: [i64; 256] = {
    let mut t = [0i64; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = (1i64 << HP_SHIFT) / (i as i64 + 1);
        i += 1;
    }
    t
};

/// Per-channel harmonic mean over a `cell_x × cell_y` window.
///
/// With `legacy_precision`:
/// `out = clamp(N·1024 / Σ floor(1024 / (v + 1)), 0, 255)` with
/// `N = cell_x·cell_y`, integer division. This is the harmonic mean of
/// `v + 1` (the `- 1` is missing) computed with only ~2-3 significant bits
/// for bright values: `floor(1024/(v+1))` is 4 for every v in 204..=255, so a
/// flat area of 204 or brighter comes out as 255, 170..=203 as 204, and black
/// comes out as 1.
///
/// Default: weights `2^24 / (v + 1)`, result rounded and the `+1`
/// offset removed, so flat areas are preserved.
pub fn harmonic_smoothing(src: &Image, roi: Rect, params: &HarmonicSmoothingParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let cx = norm_cell(params.cell_x, MAX_CELL);
    let cy = norm_cell(params.cell_y, MAX_CELL);
    let n = (cx * cy) as i64;
    let weights = if params.legacy_precision {
        &LEGACY_WEIGHTS
    } else {
        &HP_WEIGHTS
    };
    let mut colsum = Vec::new();
    let mut sums = Vec::new();
    for y in roi.y..roi.y + roi.h {
        box_row(src, roi, y, (cx, cy), weights, &mut colsum, &mut sums);
        let row = out.row_mut(y);
        for (j, s) in sums.iter().enumerate() {
            let mut p = [0u8; 3];
            for c in 0..3 {
                // sums are always > 0: every weight is >= 4 (legacy) or >= 2^16.
                let d = s[c].max(1);
                p[c] = if params.legacy_precision {
                    clamp_u8((n * 1024) / d)
                } else {
                    clamp_u8(((n << HP_SHIFT) + d / 2) / d - 1)
                };
            }
            row[roi.x + j] = p;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// True Despeckle
// ---------------------------------------------------------------------------

/// Largest cell size for [`true_despeckle`] (it visits the full window per
/// pixel, so it is capped lower than the box filters).
pub const DESPECKLE_MAX_CELL: usize = 63;

/// Enhancement → True Despeckle.
#[derive(Clone, Debug, PartialEq)]
pub struct TrueDespeckleParams {
    /// "Gap": 0..=100, default 30. A pixel is an
    /// outlier when it differs from the mean of its neighbors by more than
    /// this many levels.
    pub gap: u32,
    /// "Degree": 0..=100 %, default 35. An outlier is
    /// replaced only when no more than this percentage of the window lies on
    /// the same side beyond the gap. 0 = no-op.
    pub degree: u32,
    /// "CellX": odd, >= 3, default 3 (capped at [`DESPECKLE_MAX_CELL`]).
    pub cell_x: usize,
    /// "CellY": odd, >= 3, default 3.
    pub cell_y: usize,
}

impl Default for TrueDespeckleParams {
    fn default() -> Self {
        TrueDespeckleParams {
            gap: 30,
            degree: 35,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

/// Adaptive (outlier-only) noise removal, per channel.
///
/// For each channel with center value `v` and window sum `S` (edge-replicated,
/// `N = cell_x·cell_y`):
/// * `m = (S - v) / (N - 1)` (mean of the neighbors, truncated);
/// * over the window (rows clamped, columns outside the image skipped):
///   `low` = pixels `p < m - gap`, `high` = pixels `p > m + gap`;
///   `A` = mean of the pixels that are not low, `B` = mean of the pixels that
///   are not high (counts floored at 1, integer division);
/// * if `v < m - gap` (dark outlier): `v' = (|low|·100/N > degree) ? v : A`;
///   if `v > m + gap` (bright outlier): `v' = (|high|·100/N > degree) ? v : B`;
///   otherwise `v' = v`.
pub fn true_despeckle(src: &Image, roi: Rect, params: &TrueDespeckleParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let cx = norm_cell(params.cell_x, DESPECKLE_MAX_CELL);
    let cy = norm_cell(params.cell_y, DESPECKLE_MAX_CELL);
    let hx = (cx / 2) as isize;
    let hy = (cy / 2) as isize;
    let n = (cx * cy) as i64;
    let gap = params.gap.min(100) as i64;
    let degree = params.degree.min(100) as i64;
    let w = src.w as isize;
    let ident = identity_weights();
    let mut colsum = Vec::new();
    let mut sums = Vec::new();
    for y in roi.y..roi.y + roi.h {
        box_row(src, roi, y, (cx, cy), &ident, &mut colsum, &mut sums);
        for (j, s) in sums.iter().enumerate() {
            let x = roi.x + j;
            let v = src.get(x, y);
            let mut mean = [0i64; 3];
            for c in 0..3 {
                mean[c] = (s[c] - v[c] as i64) / (n - 1);
            }
            let mut low_cnt = [0i64; 3];
            let mut high_cnt = [0i64; 3];
            let mut notlow_sum = [0i64; 3];
            let mut notlow_cnt = [0i64; 3];
            let mut nothigh_sum = [0i64; 3];
            let mut nothigh_cnt = [0i64; 3];
            for dy in -hy..=hy {
                let yy = (y as isize + dy).clamp(0, src.h as isize - 1) as usize;
                let row = src.row(yy);
                for dx in -hx..=hx {
                    let xx = x as isize + dx;
                    if xx < 0 || xx >= w {
                        continue;
                    }
                    let p = row[xx as usize];
                    for c in 0..3 {
                        let pv = p[c] as i64;
                        if mean[c] - gap > pv {
                            low_cnt[c] += 1;
                            nothigh_sum[c] += pv;
                            nothigh_cnt[c] += 1;
                        } else if mean[c] + gap < pv {
                            high_cnt[c] += 1;
                            notlow_sum[c] += pv;
                            notlow_cnt[c] += 1;
                        } else {
                            nothigh_sum[c] += pv;
                            nothigh_cnt[c] += 1;
                            notlow_sum[c] += pv;
                            notlow_cnt[c] += 1;
                        }
                    }
                }
            }
            let mut o = v;
            for c in 0..3 {
                let vc = v[c] as i64;
                let r = if mean[c] - gap > vc {
                    if low_cnt[c] * 100 / n > degree {
                        vc
                    } else {
                        notlow_sum[c] / notlow_cnt[c].max(1)
                    }
                } else if mean[c] + gap < vc {
                    if high_cnt[c] * 100 / n > degree {
                        vc
                    } else {
                        nothigh_sum[c] / nothigh_cnt[c].max(1)
                    }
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
// Unsharp Mask
// ---------------------------------------------------------------------------

/// Enhancement → Unsharp Mask.
#[derive(Clone, Debug, PartialEq)]
pub struct UnsharpMaskParams {
    /// "Percentage": 0..=100, default 0 (= no change). The processing
    /// clamps it to 99.
    pub percent: u32,
    /// "CellX": odd, >= 3, default 3.
    pub cell_x: usize,
    /// "CellY": odd, >= 3, default 3.
    pub cell_y: usize,
}

impl Default for UnsharpMaskParams {
    fn default() -> Self {
        UnsharpMaskParams {
            percent: 0,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

/// Classic unsharp mask against the box mean:
/// `p = min(percent, 99)`, `m = S / N` (truncated),
/// `v' = clamp((100·v - p·m) / (100 - p))` with C (truncating) division.
/// Equivalent to `v + p/(100-p)·(v - m)`.
pub fn unsharp_mask(src: &Image, roi: Rect, params: &UnsharpMaskParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let cx = norm_cell(params.cell_x, MAX_CELL);
    let cy = norm_cell(params.cell_y, MAX_CELL);
    let n = (cx * cy) as i64;
    let p = params.percent.min(99) as i64;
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
                o[c] = clamp_u8((100 * v[c] as i64 - m * p) / (100 - p));
            }
            out.set(x, y, o);
        }
    }
    out
}
