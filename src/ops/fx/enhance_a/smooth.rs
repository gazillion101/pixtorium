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
    use rayon::prelude::*;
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
    // Each row on its own: the window's values per channel as a histogram,
    // slid along the row a column at a time (the rows above and below the
    // picture repeat its edge rows; columns outside it are not counted),
    // and read only for a channel whose pixel stands out of the mean.
    out.px
        .par_chunks_mut(src.w)
        .enumerate()
        .skip(roi.y)
        .take(roi.h)
        .for_each_init(
            || (Vec::new(), Vec::new()),
            |(colsum, sums), (y, row_out)| {
                box_row(src, roi, y, (cx, cy), &ident, colsum, sums);
                let rows: Vec<&[[u8; 3]]> = (-hy..=hy)
                    .map(|dy| src.row((y as isize + dy).clamp(0, src.h as isize - 1) as usize))
                    .collect();
                let mut hist = [[0i64; 256]; 3];
                let column = |hist: &mut [[i64; 256]; 3], xx: isize, sign: i64| {
                    if xx < 0 || xx >= w {
                        return;
                    }
                    for r in &rows {
                        let p = r[xx as usize];
                        for c in 0..3 {
                            hist[c][p[c] as usize] += sign;
                        }
                    }
                };
                let x0 = roi.x as isize;
                for xx in x0 - hx..=x0 + hx {
                    column(&mut hist, xx, 1);
                }
                for (j, s) in sums.iter().enumerate() {
                    let x = roi.x + j;
                    if j > 0 {
                        column(&mut hist, x as isize - hx - 1, -1);
                        column(&mut hist, x as isize + hx, 1);
                    }
                    let v = src.get(x, y);
                    let mut o = v;
                    for c in 0..3 {
                        let vc = v[c] as i64;
                        let mean = (s[c] - vc) / (n - 1);
                        // Count and sum of the values in lo..=hi.
                        let range = |lo: i64, hi: i64| {
                            let (lo, hi) = (lo.max(0), hi.min(255));
                            let (mut cnt, mut sum) = (0i64, 0i64);
                            if lo <= hi {
                                for b in lo..=hi {
                                    let k = hist[c][b as usize];
                                    cnt += k;
                                    sum += k * b;
                                }
                            }
                            (cnt, sum)
                        };
                        let r = if mean - gap > vc {
                            let (low_cnt, _) = range(0, mean - gap - 1);
                            if low_cnt * 100 / n > degree {
                                vc
                            } else {
                                let (cnt, sum) = range(mean - gap, 255);
                                sum / cnt.max(1)
                            }
                        } else if mean + gap < vc {
                            let (high_cnt, _) = range(mean + gap + 1, 255);
                            if high_cnt * 100 / n > degree {
                                vc
                            } else {
                                let (cnt, sum) = range(0, mean + gap);
                                sum / cnt.max(1)
                            }
                        } else {
                            vc
                        };
                        o[c] = clamp_u8(r);
                    }
                    row_out[x] = o;
                }
            },
        );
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

/// Unsharp mask with a gaussian blur: `v' = v + gain * (v - blur)`, where
/// the blur has `sigma` pixels (decimals allowed) and only the pixels whose
/// lightness differs from the blur by at least `threshold` levels are
/// changed, so noise in flat areas is left alone. `gain` 0 changes nothing.
pub fn unsharp_gaussian(src: &Image, roi: Rect, gain: f32, sigma: f32, threshold: u8) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() || gain <= 0.0 {
        return out;
    }
    let blur = crate::ops::filters::gaussian_blur(src, roi, sigma);
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let (v, b) = (src.get(x, y), blur.get(x, y));
            let d = [
                v[0] as f32 - b[0] as f32,
                v[1] as f32 - b[1] as f32,
                v[2] as f32 - b[2] as f32,
            ];
            let light = 0.299 * d[0] + 0.587 * d[1] + 0.114 * d[2];
            if light.abs() < threshold as f32 {
                continue;
            }
            let mut o = [0u8; 3];
            for c in 0..3 {
                o[c] = (v[c] as f32 + gain * d[c]).round().clamp(0.0, 255.0) as u8;
            }
            out.set(x, y, o);
        }
    }
    out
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

#[cfg(test)]
mod unsharp_gaussian_tests {
    use super::*;

    /// The window scanned pixel by pixel: what `true_despeckle` must equal.
    fn true_despeckle_reference(src: &Image, roi: Rect, params: &TrueDespeckleParams) -> Image {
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

    /// The histogram version gives exactly the scanned one, at the edges,
    /// in a part of the picture, and with every window and setting.
    #[test]
    fn specks_match_the_window_scan() {
        let (w, h) = (53, 41);
        let mut img = Image::new(w, h, [0, 0, 0]);
        let mut seed = 7u32;
        for y in 0..h {
            for x in 0..w {
                let mut p = [0u8; 3];
                for c in 0..3 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let base = ((x * 3 + y * 5 + c * 40) % 200) as u32;
                    p[c] = if seed.is_multiple_of(13) {
                        (seed >> 24) as u8
                    } else {
                        (base + (seed >> 28)) as u8
                    };
                }
                img.set(x, y, p);
            }
        }
        for roi in [
            Rect { x: 0, y: 0, w, h },
            Rect {
                x: 7,
                y: 5,
                w: 30,
                h: 20,
            },
        ] {
            for (size, gap, degree) in [
                (3, 30, 35),
                (5, 10, 0),
                (9, 0, 100),
                (21, 40, 50),
                (63, 30, 35),
            ] {
                let q = TrueDespeckleParams {
                    gap,
                    degree,
                    cell_x: size,
                    cell_y: size,
                };
                let a = true_despeckle(&img, roi, &q);
                let b = true_despeckle_reference(&img, roi, &q);
                assert!(
                    a.px == b.px,
                    "size {size}, gap {gap}, degree {degree}, {roi:?}"
                );
            }
        }
    }

    /// 100 on the left, 160 on the right of x = 32: a 60-level edge.
    fn edge() -> Image {
        let mut img = Image::new(64, 16, [100, 100, 100]);
        for y in 0..16 {
            for x in 32..64 {
                img.set(x, y, [160, 160, 160]);
            }
        }
        img
    }

    fn whole(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    /// #502: the added detail grows in step with Amount, and the top of the
    /// slider does not drive an ordinary edge to black and white.
    #[test]
    fn amount_is_linear_and_does_not_clip_a_normal_edge() {
        let img = edge();
        let at = |gain: f32| unsharp_gaussian(&img, whole(&img), gain, 1.0, 0).get(31, 8)[0] as f32;
        let (half, full, triple) = (at(0.5), at(1.0), at(3.0));
        let (d_half, d_full) = (100.0 - half, 100.0 - full);
        assert!(d_half > 3.0, "it sharpens: {d_half}");
        assert!(
            (d_full - 2.0 * d_half).abs() <= 1.0,
            "twice the amount, twice the change"
        );
        assert!(full > 70.0 && full < 95.0, "100 %: {full}");
        assert!(
            triple > 20.0,
            "300 % does not clip the edge to black: {triple}"
        );
        assert_eq!(at(0.0), 100.0, "amount 0 changes nothing");
        // The far side overshoots the same way.
        let bright = unsharp_gaussian(&img, whole(&img), 1.0, 1.0, 0).get(32, 8)[0];
        assert!(bright > 160 && bright < 200, "{bright}");
    }

    /// #502: a radius below one pixel works and reaches less far.
    #[test]
    fn a_radius_in_fractions_of_a_pixel() {
        let img = edge();
        let at =
            |sigma: f32| unsharp_gaussian(&img, whole(&img), 1.0, sigma, 0).get(29, 8)[0] as i32;
        assert!(
            (at(0.5) - 100).abs() <= 1,
            "0.5 px does not reach 3 px away: {}",
            at(0.5)
        );
        assert!((at(2.0) - 100).abs() >= 3, "2 px does: {}", at(2.0));
        assert_ne!(
            unsharp_gaussian(&img, whole(&img), 1.0, 0.5, 0).get(31, 8),
            unsharp_gaussian(&img, whole(&img), 1.0, 1.0, 0).get(31, 8)
        );
    }

    /// #502: the threshold leaves the noise of flat areas alone and still
    /// sharpens the edge.
    #[test]
    fn the_threshold_spares_flat_noise() {
        let mut img = edge();
        let mut seed = 7u32;
        for y in 0..16 {
            for x in 0..64 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = ((seed >> 28) as i32 - 8) / 4; // -2..1
                let p = img.get(x, y);
                img.set(x, y, [(p[0] as i32 + n) as u8; 3]);
            }
        }
        let loose = unsharp_gaussian(&img, whole(&img), 1.0, 1.0, 0);
        let spared = unsharp_gaussian(&img, whole(&img), 1.0, 1.0, 8);
        let changed = |o: &Image, x0: usize, x1: usize| {
            (0..16)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| o.get(x, y) != img.get(x, y))
                .count()
        };
        assert!(
            changed(&loose, 2, 26) > 100,
            "noise is sharpened without it"
        );
        assert_eq!(changed(&spared, 2, 26), 0, "and left alone with it");
        assert_ne!(
            spared.get(31, 8),
            img.get(31, 8),
            "the edge is still sharpened"
        );
    }

    /// Only the selected area changes.
    #[test]
    fn only_the_area_changes() {
        let img = edge();
        let roi = Rect {
            x: 20,
            y: 4,
            w: 24,
            h: 8,
        };
        let out = unsharp_gaussian(&img, roi, 1.0, 1.0, 0);
        assert_ne!(out.get(31, 8), img.get(31, 8));
        assert_eq!(out.get(31, 2), img.get(31, 2));
        assert_eq!(out.get(5, 8), img.get(5, 8));
    }
}
