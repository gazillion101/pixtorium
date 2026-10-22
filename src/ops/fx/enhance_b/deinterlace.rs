//! Enhancement → De-interlace.
//!
//! Removes the horizontal shift between the two fields of an interlaced
//! (TV / video capture) frame. For every row that is to be corrected the
//! filter searches, per column, the horizontal displacement `d` in
//! `-shift..=shift` that best aligns the row with its upper and lower
//! neighbors (minimum mean squared RGB difference over a `size`-pixel
//! window), and then resamples the row by that displacement.
//!
//! The cost is the squared difference `k*k` per channel, `k` in
//! `-255..=255`.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_b::common::clip_roi;

/// Which rows are moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeinterlaceRows {
    /// "Shift even": even image rows are re-aligned to the odd rows.
    Even,
    /// "Shift odd": odd image rows are re-aligned to the even rows.
    Odd,
    /// "Shift both": every row is moved by half of its estimated
    /// displacement, so both fields meet in the middle.
    Both,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeinterlaceParams {
    /// "Size": width in pixels of the matching window (default 8,
    /// minimum 1, no upper limit).
    pub size: usize,
    /// "Shift": largest horizontal displacement searched, in pixels
    /// (default 4, minimum 0, no upper limit).
    pub shift: usize,
    /// Rows to move (default even rows).
    pub rows: DeinterlaceRows,
}

impl Default for DeinterlaceParams {
    fn default() -> Self {
        DeinterlaceParams {
            size: 8,
            shift: 4,
            rows: DeinterlaceRows::Even,
        }
    }
}

/// Squared color distance (sum over the three channels).
#[inline]
fn sqdiff(a: [u8; 3], b: [u8; 3]) -> i64 {
    (0..3)
        .map(|c| {
            let d = a[c] as i64 - b[c] as i64;
            d * d
        })
        .sum()
}

/// For each ROI column `x` returns the `d`
/// minimizing `avg_{p in win} |a[p+d] - b[p]|^2` where
/// `win = [max(x-half, 0, -d), min(x+half2, W, W-d))`. Ties keep the first
/// (most negative) `d`; the average is a truncating integer division.
fn best_shifts(
    a: &[[u8; 3]],
    b: &[[u8; 3]],
    x0: usize,
    xw: usize,
    size: usize,
    shift: i64,
) -> Vec<i64> {
    let w = a.len() as i64;
    let half = (size / 2) as i64;
    let half2 = size.div_ceil(2) as i64;
    let mut best_cost = vec![i64::MAX; xw];
    let mut best = vec![0i64; xw];
    // prefix[p] = sum of cost for positions < p (only the valid range is used).
    let mut prefix = vec![0i64; a.len() + 1];
    for d in -shift..=shift {
        // Valid p: 0 <= p < W and 0 <= p+d < W.
        let lo = 0.max(-d);
        let hi = w.min(w - d);
        if lo >= hi {
            continue;
        }
        prefix[lo as usize] = 0;
        for p in lo..hi {
            let e = sqdiff(a[(p + d) as usize], b[p as usize]);
            prefix[p as usize + 1] = prefix[p as usize] + e;
        }
        for (i, x) in (x0 as i64..(x0 + xw) as i64).enumerate() {
            // Columns whose own displaced pixel is out of range are skipped
            // (start = max(x0, -d), stop = min(x0+w, W-d)).
            if x < lo || x >= hi {
                continue;
            }
            let l = (x - half).max(lo);
            let r = (x + half2).min(hi);
            if r <= l {
                continue;
            }
            let avg = (prefix[r as usize] - prefix[l as usize]) / (r - l);
            if avg < best_cost[i] {
                best_cost[i] = avg;
                best[i] = d;
            }
        }
    }
    best
}

/// De-interlace. Only rows inside `roi` are written; the matching window and
/// the neighboring rows may lie outside the ROI (they are read from the
/// whole image).
pub fn deinterlace(src: &Image, roi: Rect, params: &DeinterlaceParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let size = params.size.max(1);
    // Displacements with |d| >= W have no valid column, so this clamp is exact.
    let shift = params.shift.min(src.w.saturating_sub(1)) as i64;
    let both = params.rows == DeinterlaceRows::Both;
    for y in roi.y..roi.y + roi.h {
        let process = match params.rows {
            DeinterlaceRows::Even => y % 2 == 0,
            DeinterlaceRows::Odd => y % 2 == 1,
            DeinterlaceRows::Both => true,
        };
        if !process {
            continue;
        }
        let row = src.row(y);
        let mut acc = vec![0i64; roi.w];
        let mut n = 0;
        if y > 0 {
            acc = best_shifts(row, src.row(y - 1), roi.x, roi.w, size, shift);
            n += 1;
        }
        if y + 1 < src.h {
            let s = best_shifts(row, src.row(y + 1), roi.x, roi.w, size, shift);
            for (a, s) in acc.iter_mut().zip(s) {
                *a += s;
            }
            n += 1;
        }
        if n == 0 {
            continue; // single-row image: pixels stay unchanged
        }
        let dst = out.row_mut(y);
        for (i, &s) in acc.iter().enumerate() {
            // Rounding is `(s+1)>>1` / `(s+2)>>2` for s > 0 and
            // an arithmetic (floor) shift for s <= 0.
            let s = match (n, both) {
                (1, false) => s,
                (1, true) | (2, false) => {
                    if s > 0 {
                        (s + 1) >> 1
                    } else {
                        s >> 1
                    }
                }
                _ => {
                    if s > 0 {
                        (s + 2) >> 2
                    } else {
                        s >> 2
                    }
                }
            };
            let x = roi.x as i64 + i as i64;
            // Always in range (averages of valid shifts); clamp defensively.
            let sx = (x + s).clamp(0, src.w as i64 - 1) as usize;
            dst[roi.x + i] = row[sx];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    /// A frame with vertical stripes whose odd rows are displaced by `off`.
    fn interlaced(w: usize, h: usize, off: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let sx = if y % 2 == 1 { x + off } else { x };
                let v = ((sx * 37) % 251) as u8;
                img.set(x, y, [v, v / 2, 255 - v]);
            }
        }
        img
    }

    #[test]
    fn smoke_sizes() {
        smoke(|i, r| deinterlace(i, r, &DeinterlaceParams::default()));
        for rows in [DeinterlaceRows::Odd, DeinterlaceRows::Both] {
            let p = DeinterlaceParams {
                size: 1,
                shift: 1000,
                rows,
            };
            smoke(|i, r| deinterlace(i, r, &p));
        }
    }

    #[test]
    fn deterministic_and_roi() {
        let img = gradient(23, 17);
        let roi = Rect {
            x: 3,
            y: 2,
            w: 10,
            h: 9,
        };
        let p = DeinterlaceParams::default();
        let a = deinterlace(&img, roi, &p);
        assert_eq!(a, deinterlace(&img, roi, &p));
        assert_outside_untouched(&img, &a, roi);
    }

    #[test]
    fn realigns_shifted_field() {
        // Odd rows are the even rows moved left by 2 (row_odd[x] = even[x+2]).
        let img = interlaced(40, 8, 2);
        let p = DeinterlaceParams {
            size: 8,
            shift: 4,
            rows: DeinterlaceRows::Odd,
        };
        let out = deinterlace(&img, img.rect(), &p);
        // Away from the borders the odd rows now match the even rows:
        // out_odd[x] = src_odd[x+d] with d = -2.
        for y in (1..7).step_by(2) {
            for x in 6..34 {
                assert_eq!(out.get(x, y), img.get(x, y - 1), "({x},{y})");
            }
        }
        // Even rows untouched in "odd" mode.
        for y in (0..8).step_by(2) {
            assert_eq!(out.row(y), img.row(y));
        }
    }

    #[test]
    fn both_moves_half() {
        let img = interlaced(40, 8, 2);
        let p = DeinterlaceParams {
            size: 8,
            shift: 4,
            rows: DeinterlaceRows::Both,
        };
        let out = deinterlace(&img, img.rect(), &p);
        // Odd row y=3: both neighbors give d=-2, sum -4, (-4)>>2 = -1.
        for x in 6..34 {
            assert_eq!(out.get(x, 3), img.get(x - 1, 3));
        }
        // Even row y=2: d=+2 from both, (4+2)>>2 = 1.
        for x in 6..34 {
            assert_eq!(out.get(x, 2), img.get(x + 1, 2));
        }
    }

    #[test]
    fn flat_image_unchanged() {
        let img = Image::new(9, 6, [10, 20, 30]);
        let out = deinterlace(&img, img.rect(), &DeinterlaceParams::default());
        assert_eq!(out, img);
    }

    #[test]
    fn tie_prefers_most_negative_shift() {
        // All costs equal → d = -shift where valid.
        let a = vec![[5u8; 3]; 10];
        let b = vec![[5u8; 3]; 10];
        let s = best_shifts(&a, &b, 0, 10, 3, 2);
        assert_eq!(s, vec![0, -1, -2, -2, -2, -2, -2, -2, -2, -2]);
    }
}
