//! Enhancement → Demoire.
//!
//! An alpha-trimmed mean filter: for every pixel and channel the values of
//! a `cell_x × cell_y` neighborhood are sorted (via a 256-bin histogram),
//! `percent/2` % of them are discarded at each end and the rest averaged.
//! With `percent = 0` it is a plain box mean, with `percent = 100` a
//! median-like filter.

use crate::core::{Image, Rect};
use crate::ops::develop::color::par_each_heavy;
use crate::ops::fx::enhance_b::common::clip_roi;

#[derive(Clone, Debug, PartialEq)]
pub struct DemoireParams {
    /// "Percentage": share of the window discarded (half at each tail),
    /// 0..=100, default 0.
    pub percent: u32,
    /// "CellX": window width in pixels, default 3. The dialog forces an
    /// odd value ≥ 3; the filter itself works for any size ≥ 1.
    pub cell_x: usize,
    /// "CellY": window height in pixels, default 3 (same rules).
    pub cell_y: usize,
}

impl Default for DemoireParams {
    fn default() -> Self {
        DemoireParams {
            percent: 0,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

/// The trimmed mean of one channel histogram: values whose cumulative rank lies in `(lo, hi]` are averaged
/// with a truncating division.
fn trimmed_mean(hist: &[u32; 256], n: u32, percent: u32) -> u8 {
    // lo = Percent * n / 200 (idiv), hi = n - lo.
    let lo = (percent as u64 * n as u64 / 200) as i64;
    let hi = n as i64 - lo;
    let (mut cum, mut sum, mut cnt) = (0i64, 0i64, 0i64);
    let mut first = true;
    for (v, &h) in hist.iter().enumerate() {
        let h = h as i64;
        cum += h;
        if cum > lo && cum <= hi {
            let k = if first {
                first = false;
                cum - lo
            } else {
                h
            };
            sum += v as i64 * k;
            cnt += k;
        } else if cum > hi {
            // Last (partial) bin. When the whole kept range falls into one
            // bin, counting from the bin start or from `lo` gives the same
            // value.
            let mut k = h + hi - cum;
            if k == 0 && cnt == 0 {
                // lo == hi (Percent = 100 with an even sample count) and the
                // median boundary falls between two bins: take this bin's
                // value (the upper median), not 0 (which would leave black
                // specks along ROI borders).
                k = 1;
            }
            sum += v as i64 * k;
            cnt += k;
            break;
        }
    }
    (sum / cnt.max(1)) as u8
}

/// Demoire. Window placement: columns `x - cell_x/2 ..` (cell_x of them),
/// rows `y - cell_y/2 ..`. Columns outside the ROI and
/// rows outside the image are left out of the window (not replicated), so
/// the window shrinks at the borders.
pub fn demoire(src: &Image, roi: Rect, params: &DemoireParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    // Values above 100 make lo > hi and are meaningless, so clamp to 100.
    let percent = params.percent.min(100);
    let cx = params.cell_x.clamp(1, 1 << 30) as i64;
    let cy = params.cell_y.clamp(1, 1 << 30) as i64;
    let (hx, hy) = (cx / 2, cy / 2);
    let x_lo = roi.x as i64;
    let x_hi = (roi.x + roi.w) as i64; // exclusive
    // Every row is independent: the rows are computed in parallel.
    let mut done: Vec<Vec<[u8; 3]>> = vec![Vec::new(); roi.h];
    par_each_heavy(&mut done, |k, line| {
        let y = roi.y + k;
        let r0 = (y as i64 - hy).max(0);
        let r1 = (y as i64 - hy + cy).min(src.h as i64);
        let rows: Vec<&[[u8; 3]]> = (r0..r1).map(|r| src.row(r as usize)).collect();
        // Sliding per-channel histograms along the row.
        let mut hist = [[0u32; 256]; 3];
        let mut n = 0u32;
        let add = |hist: &mut [[u32; 256]; 3], n: &mut u32, col: i64, sign: bool| {
            if col < x_lo || col >= x_hi {
                return;
            }
            for r in &rows {
                let p = r[col as usize];
                for c in 0..3 {
                    if sign {
                        hist[c][p[c] as usize] += 1;
                    } else {
                        hist[c][p[c] as usize] -= 1;
                    }
                }
                if sign {
                    *n += 1;
                } else {
                    *n -= 1;
                }
            }
        };
        let first = x_lo - hx;
        for col in first.max(x_lo)..(first + cx).min(x_hi) {
            add(&mut hist, &mut n, col, true);
        }
        let mut dst = vec![[0u8; 3]; roi.w];
        for x in x_lo..x_hi {
            if x > x_lo {
                add(&mut hist, &mut n, x - hx - 1, false);
                add(&mut hist, &mut n, x - hx + cx - 1, true);
            }
            let mut px = [0u8; 3];
            for c in 0..3 {
                px[c] = trimmed_mean(&hist[c], n, percent);
            }
            dst[(x - x_lo) as usize] = px;
        }
        *line = dst;
    });
    for (k, line) in done.into_iter().enumerate() {
        out.row_mut(roi.y + k)[roi.x..roi.x + roi.w].copy_from_slice(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    #[test]
    fn smoke_sizes() {
        smoke(|i, r| demoire(i, r, &DemoireParams::default()));
        let p = DemoireParams {
            percent: 100,
            cell_x: 8,
            cell_y: 1,
        };
        smoke(|i, r| demoire(i, r, &p));
        let p = DemoireParams {
            percent: 1000,
            cell_x: usize::MAX,
            cell_y: usize::MAX,
        };
        smoke(|i, r| demoire(i, r, &p));
    }

    #[test]
    fn deterministic_and_roi() {
        let img = gradient(20, 15);
        let roi = Rect {
            x: 4,
            y: 3,
            w: 9,
            h: 8,
        };
        let p = DemoireParams {
            percent: 50,
            cell_x: 5,
            cell_y: 5,
        };
        let a = demoire(&img, roi, &p);
        assert_eq!(a, demoire(&img, roi, &p));
        assert_outside_untouched(&img, &a, roi);
    }

    #[test]
    fn box_mean_truncates() {
        // 3x3 mean of 0..8 = 36/9 = 4; of values with sum 40 → 4 (trunc).
        let mut img = Image::new(3, 3, [0; 3]);
        for (i, p) in img.px.iter_mut().enumerate() {
            *p = [i as u8, (i as u8) * 2, if i == 0 { 4 } else { i as u8 }];
        }
        let out = demoire(&img, img.rect(), &DemoireParams::default());
        assert_eq!(out.get(1, 1), [4, 8, 4]); // 40/9 = 4.44 → 4
        // Corner: window clipped to 2x2 = {0,1,3,4} → 8/4 = 2.
        assert_eq!(out.get(0, 0)[0], 2);
    }

    #[test]
    fn trimmed_mean_known_values() {
        let mut h = [0u32; 256];
        for v in [0u8, 10, 20, 30, 250] {
            h[v as usize] += 1;
        }
        // percent 0: mean = 310/5 = 62.
        assert_eq!(trimmed_mean(&h, 5, 0), 62);
        // percent 80: lo = 2, hi = 3 → only the value with rank 3 (20).
        assert_eq!(trimmed_mean(&h, 5, 80), 20);
        // percent 100 on 4 samples: lo = hi = 2 → partial bin rule.
        let mut h = [0u32; 256];
        for v in [1u8, 2, 3, 4] {
            h[v as usize] += 1;
        }
        // The upper median, not 0.
        assert_eq!(trimmed_mean(&h, 4, 100), 3);
        // Kept range inside one bin: lo = 2, hi = 3, rank 3 is in bin 7.
        let mut h = [0u32; 256];
        h[1] = 1;
        h[7] = 4;
        assert_eq!(trimmed_mean(&h, 5, 80), 7);
    }

    #[test]
    fn removes_impulse() {
        let mut img = Image::new(5, 5, [100; 3]);
        img.set(2, 2, [255, 0, 255]);
        let p = DemoireParams {
            percent: 50,
            cell_x: 3,
            cell_y: 3,
        };
        let out = demoire(&img, img.rect(), &p);
        assert_eq!(out.get(2, 2), [100; 3]);
    }
}
