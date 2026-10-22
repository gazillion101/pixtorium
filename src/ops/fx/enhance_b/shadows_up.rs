//! Enhancement → Shadows up.
//!
//! Brightens dark areas and boosts their local contrast. For each pixel the
//! `cell_x × cell_y` box mean `m` (per channel, truncated) is computed; if
//! the mean's brightness `L = m.r + m.g + m.b` is below `3 * shadow`, the
//! pixel is replaced by the local mean color rescaled to a new brightness
//!
//! ```text
//! t = (3*shadow*P + 100*L) / (P + 100)        // pull L toward 3*shadow
//! k = t + (C - L) * P / 50                    // C = r+g+b of the pixel
//! out_c = clamp(m_c * k / L, 0, 255)
//! ```
//!
//! with `P = min(percent, 99)` and all divisions truncating. Pixels whose
//! neighborhood is brighter than the threshold are left unchanged.

use crate::core::{Image, Rect};
use crate::ops::fx::enhance_b::common::clip_roi;

#[derive(Clone, Debug, PartialEq)]
pub struct ShadowsUpParams {
    /// "Percentage": strength, 0..=100 (default 0). The filter caps it at
    /// 99.
    pub percent: u32,
    /// "Shadow": brightness threshold per channel, 0..=255 (default 0).
    pub shadow: u32,
    /// "CellX": window width, default 3; the dialog forces an odd value ≥ 3.
    pub cell_x: usize,
    /// "CellY": window height, default 3; same rules.
    pub cell_y: usize,
}

impl Default for ShadowsUpParams {
    /// The defaults (Percent 0, Shadow 0) make the filter a no-op.
    fn default() -> Self {
        ShadowsUpParams {
            percent: 0,
            shadow: 0,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

/// Per-pixel transfer. `m` is the truncated box mean,
/// `px` the center pixel.
fn transfer(px: [u8; 3], m: [i32; 3], shadow3: i32, p: i32) -> [u8; 3] {
    let l = (m[0] + m[1] + m[2]).max(1);
    let c = (px[0] as i32 + px[1] as i32 + px[2] as i32).max(1);
    if shadow3 <= l {
        return px;
    }
    let t = (shadow3 * p + 100 * l) / (p + 100);
    let k = t + (c - l) * p / 50;
    let mut o = [0u8; 3];
    for ch in 0..3 {
        o[ch] = (m[ch] * k / l).clamp(0, 255) as u8;
    }
    o
}

/// The indices `lo..=hi` clamped to `0..len`, as `(index, count)` pairs.
fn clamped_multiplicity(lo: i64, hi: i64, len: i64) -> Vec<(usize, i64)> {
    let mut v = Vec::new();
    let (a, b) = (lo.max(0), hi.min(len - 1));
    if a > b {
        // Entire range off one side.
        let idx = if hi < 0 { 0 } else { len - 1 };
        return vec![(idx as usize, hi - lo + 1)];
    }
    for i in a..=b {
        let mut m = 1;
        if i == 0 {
            m += (0 - lo).max(0);
        }
        if i == len - 1 {
            m += (hi - (len - 1)).max(0);
        }
        v.push((i as usize, m));
    }
    v
}

/// Shadows up. Window rows are clamped to the image (edge replication);
/// window columns are clamped to the ROI.
pub fn shadows_up(src: &Image, roi: Rect, params: &ShadowsUpParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    // Dialog: n = max(n, 3); n = n/2*2 + 1. The sliding sum below assumes an
    // odd size; force odd (keeping 1 allowed) so even values behave.
    // Sizes are capped at 1_000_001 so the i64 sums cannot overflow.
    let odd = |n: usize| (n.clamp(1, 1_000_001) / 2) * 2 + 1;
    let (cx, cy) = (odd(params.cell_x) as i64, odd(params.cell_y) as i64);
    let (hx, hy) = (cx / 2, cy / 2);
    let n = cx * cy;
    let p = params.percent.min(99) as i32;
    let shadow3 = 3 * params.shadow.min(255) as i32;
    let w = roi.w as i64;
    for y in roi.y..roi.y + roi.h {
        // Window rows y-hy..=y+hy clamped to the image, as (row, multiplicity).
        let rows: Vec<(&[[u8; 3]], i64)> =
            clamped_multiplicity(y as i64 - hy, y as i64 + hy, src.h as i64)
                .into_iter()
                .map(|(r, m)| (src.row(r), m))
                .collect();
        // Columns are clamped to [0, w-1] (ROI-relative), so nothing past
        // the ROI's right edge is read.
        let add = |sum: &mut [i64; 3], c: usize, mult: i64| {
            for &(r, m) in &rows {
                for ch in 0..3 {
                    sum[ch] += mult * m * r[roi.x + c][ch] as i64;
                }
            }
        };
        let mut sum = [0i64; 3];
        for (c, m) in clamped_multiplicity(-hx, hx, w) {
            add(&mut sum, c, m);
        }
        let center = src.row(y);
        let dst = out.row_mut(y);
        for i in 0..w {
            if i > 0 {
                add(&mut sum, (i - hx - 1).clamp(0, w - 1) as usize, -1);
                add(&mut sum, (i + hx).clamp(0, w - 1) as usize, 1);
            }
            let m = [
                (sum[0] / n) as i32,
                (sum[1] / n) as i32,
                (sum[2] / n) as i32,
            ];
            let x = roi.x + i as usize;
            dst[x] = transfer(center[x], m, shadow3, p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    fn strong() -> ShadowsUpParams {
        ShadowsUpParams {
            percent: 60,
            shadow: 128,
            cell_x: 5,
            cell_y: 3,
        }
    }

    #[test]
    fn smoke_sizes() {
        smoke(|i, r| shadows_up(i, r, &ShadowsUpParams::default()));
        smoke(|i, r| shadows_up(i, r, &strong()));
        let p = ShadowsUpParams {
            percent: 1000,
            shadow: 1000,
            cell_x: 0,
            cell_y: usize::MAX,
        };
        smoke(|i, r| shadows_up(i, r, &p));
    }

    #[test]
    fn defaults_are_identity() {
        let img = gradient(12, 9);
        assert_eq!(
            shadows_up(&img, img.rect(), &ShadowsUpParams::default()),
            img
        );
    }

    #[test]
    fn deterministic_and_roi() {
        let img = gradient(20, 14);
        let roi = Rect {
            x: 5,
            y: 2,
            w: 8,
            h: 10,
        };
        let a = shadows_up(&img, roi, &strong());
        assert_eq!(a, shadows_up(&img, roi, &strong()));
        assert_outside_untouched(&img, &a, roi);
    }

    #[test]
    fn brightens_shadows_only() {
        let mut img = Image::new(8, 4, [30, 30, 30]);
        for y in 0..4 {
            for x in 4..8 {
                img.set(x, y, [220, 220, 220]);
            }
        }
        let out = shadows_up(&img, img.rect(), &strong());
        assert!(out.get(1, 1)[0] > 30);
        assert_eq!(out.get(7, 1), [220, 220, 220]);
    }

    #[test]
    fn multiplicity() {
        assert_eq!(clamped_multiplicity(-2, 1, 3), vec![(0, 3), (1, 1)]);
        assert_eq!(clamped_multiplicity(-1, 1, 1), vec![(0, 3)]);
        assert_eq!(clamped_multiplicity(5, 6, 3), vec![(2, 2)]);
        assert_eq!(clamped_multiplicity(1, 4, 3), vec![(1, 1), (2, 3)]);
    }

    #[test]
    fn transfer_known_values() {
        // Flat gray 30: L = 90, C = 90, shadow 128 → 3*128 = 384,
        // P = 60: t = (384*60 + 9000)/160 = 200, k = 200,
        // out = 30*200/90 = 66.
        assert_eq!(transfer([30; 3], [30; 3], 384, 60), [66; 3]);
        // P = 0 replaces shadow pixels by the local mean (blur).
        assert_eq!(transfer([40, 10, 10], [20, 20, 20], 384, 0), [20, 20, 20]);
        // Detail term: C - L = 30, P = 50 → +30.
        // t = (384*50 + 100*60)/150 = 168, k = 198, out = 20*198/60 = 66.
        assert_eq!(transfer([30, 30, 30], [20, 20, 20], 384, 50), [66; 3]);
        // Above threshold: unchanged.
        assert_eq!(transfer([200, 1, 2], [200, 200, 200], 384, 99), [200, 1, 2]);
    }
}
