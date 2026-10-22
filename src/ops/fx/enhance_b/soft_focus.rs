//! Effects → Soft focus.
//!
//! A separable first-order recursive (IIR) filter whose strength varies
//! linearly from the center of the selection ("In") to its edges ("Out").
//! Positive strengths smooth, negative strengths sharpen. Effects → Focus
//! is the same machine with one constant strength; see
//! [`crate::ops::fx::enhance_b::focus`].
//!
//! Per output row:
//! 1. left→right pass over the source row: `b[0] = s[0]`,
//!    `b[i] = K(b[i-1], s[i], kh(i))`;
//! 2. right→left pass: `b[x] = K(b[x+1], b[x], kh(w-1-x))` for `x = w-1..1`
//!    (column 0 is not revisited; at `x = w-1` the "previous" value is
//!    `b[w-1]` itself, which is the identity);
//! 3. top→bottom: `o[r] = K(o[r-1], b, kv(r))` for `0 < r < h-1`, `o[0] = b`;
//! 4. on the last row `o[h-1] = b` (no top→bottom step) and then a
//!    bottom→top pass `o[r-1] = K(o[r], o[r-1], kv(r))` for `r = h-1..1`.
//!
//! `K(p, c, k)` is per channel: `k > 0`: `(p·k + 32·c) / (k + 32)`;
//! `k ≤ 0`, `m = -k`: `c + trunc(m · (c − (p + 8c)/9) / 32)`, clamped.
//!
//! The bottom row of the selection keeps its own result (it is not
//! replaced by a copy of the top row's).

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::enhance_b::common::clip_roi;

/// Parameters of Soft focus. Dialog: "In" (center) and "Out" (edges), both
/// -255..255; negative = sharpen, positive = smooth. Default 0.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SoftFocusParams {
    /// Strength at the center of the selection, -255..=255.
    pub inner: i32,
    /// Strength at the selection edges, -255..=255.
    pub outer: i32,
}

/// Valid strength range of both Focus and Soft focus.
pub const STRENGTH_MIN: i32 = -255;
pub const STRENGTH_MAX: i32 = 255;

/// The per-channel recursive kernel (smooth for `k > 0`, sharpen
/// otherwise). `p` is the previous output, `c` the current.
#[inline]
pub(crate) fn kern(p: Rgb, c: Rgb, k: i32) -> Rgb {
    let mut o = c;
    if k > 0 {
        for ch in 0..3 {
            let (p, c) = (p[ch] as i32, c[ch] as i32);
            o[ch] = ((p * k + c * 32) / (k + 32)) as u8;
        }
    } else {
        let m = -k;
        for ch in 0..3 {
            let (p, c) = (p[ch] as i32, c[ch] as i32);
            // (p + 8c) / -9 + c, with C truncating division.
            let t = c - (p + 8 * c) / 9;
            let v = (t * m) / 32 + c;
            o[ch] = v.clamp(0, 255) as u8;
        }
    }
    o
}

/// `inner + trunc(|n/2 − i| · (outer − inner) · 2 / n)`.
#[inline]
fn ramp(inner: i32, outer: i32, n: usize, i: usize) -> i32 {
    let n = n as i64;
    let d = (n / 2 - i as i64).abs();
    (inner as i64 + d * (outer as i64 - inner as i64) * 2 / n) as i32
}

/// Shared engine of Focus and Soft focus.
pub(crate) fn focus_engine(src: &Image, roi: Rect, inner: i32, outer: i32) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let inner = inner.clamp(STRENGTH_MIN, STRENGTH_MAX);
    let outer = outer.clamp(STRENGTH_MIN, STRENGTH_MAX);
    let (w, h) = (roi.w, roi.h);
    let kh: Vec<i32> = (0..w).map(|i| ramp(inner, outer, w, i)).collect();
    let kv: Vec<i32> = (0..h).map(|r| ramp(inner, outer, h, r)).collect();

    // Horizontal passes, then the top→bottom recursion, row by row.
    let mut rows: Vec<Vec<Rgb>> = Vec::with_capacity(h);
    for r in 0..h {
        let s = &src.row(roi.y + r)[roi.x..roi.x + w];
        let mut b = Vec::with_capacity(w);
        b.push(s[0]);
        for i in 1..w {
            let p = b[i - 1];
            b.push(kern(p, s[i], kh[i]));
        }
        for j in 0..w {
            let x = w - 1 - j;
            if x == 0 {
                continue;
            }
            let p = if j == 0 { b[w - 1] } else { b[x + 1] };
            b[x] = kern(p, b[x], kh[j]);
        }
        if r > 0 && r + 1 < h {
            let prev = &rows[r - 1];
            for i in 0..w {
                b[i] = kern(prev[i], b[i], kv[r]);
            }
        }
        rows.push(b);
    }
    // Bottom→top recursion (done when the last row arrives).
    for r in (1..h).rev() {
        let (upper, lower) = rows.split_at_mut(r);
        let cur = &mut upper[r - 1];
        let prev = &lower[0];
        for i in 0..w {
            cur[i] = kern(prev[i], cur[i], kv[r]);
        }
    }
    for (r, row) in rows.iter().enumerate() {
        out.row_mut(roi.y + r)[roi.x..roi.x + w].copy_from_slice(row);
    }
    out
}

/// Effects → Soft focus.
pub fn soft_focus(src: &Image, roi: Rect, params: &SoftFocusParams) -> Image {
    focus_engine(src, roi, params.inner, params.outer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    #[test]
    fn kernel_known_values() {
        // Smooth: (p*k + 32c)/(k+32): p=200,c=100,k=32 -> 150.
        assert_eq!(kern([200; 3], [100; 3], 32), [150; 3]);
        // k=255: (0*255 + 32*255)/287 = 28.
        assert_eq!(kern([0; 3], [255; 3], 255), [28; 3]);
        // Sharp: p=0,c=90,m=255: t=90-80=10; 10*255/32=79; 169.
        assert_eq!(kern([0; 3], [90; 3], -255), [169; 3]);
        // Sharp negative t truncates toward zero: p=100,c=0,m=32: t=-11 -> -11 -> 0 clamp.
        assert_eq!(kern([100; 3], [0; 3], -32), [0; 3]);
        // p=100,c=50,m=64: (100+400)/9=55, t=-5, -320/32=-10 -> 40.
        assert_eq!(kern([100; 3], [50; 3], -64), [40; 3]);
        // k=0 is the identity.
        assert_eq!(kern([7; 3], [99; 3], 0), [99; 3]);
        // Same input on both sides is a fixed point.
        assert_eq!(kern([77; 3], [77; 3], -200), [77; 3]);
        assert_eq!(kern([77; 3], [77; 3], 200), [77; 3]);
    }

    #[test]
    fn ramp_values() {
        assert_eq!(ramp(10, 10, 9, 3), 10);
        // n=10, center index 5: inner; i=0: inner + 5*(out-in)*2/10 = out.
        assert_eq!(ramp(0, 100, 10, 5), 0);
        assert_eq!(ramp(0, 100, 10, 0), 100);
        assert_eq!(ramp(0, 100, 10, 9), 80);
        assert_eq!(ramp(-50, 50, 3, 0), -50 + 100 * 2 / 3);
    }

    #[test]
    fn zero_is_identity() {
        let img = gradient(13, 9);
        assert_eq!(
            soft_focus(&img, img.rect(), &SoftFocusParams::default()),
            img
        );
    }

    #[test]
    fn horizontal_known_row() {
        // One row: forward pass with k=32 then backward pass.
        let mut img = Image::new(3, 1, [0; 3]);
        img.set(0, 0, [0; 3]);
        img.set(1, 0, [100; 3]);
        img.set(2, 0, [200; 3]);
        let p = SoftFocusParams {
            inner: 32,
            outer: 32,
        };
        let o = soft_focus(&img, img.rect(), &p);
        // forward: b=[0, 50, 125]; backward: x=2 identity, x=1: (125+50)/2=87.
        assert_eq!(o.get(0, 0), [0; 3]);
        assert_eq!(o.get(1, 0), [87; 3]);
        assert_eq!(o.get(2, 0), [125; 3]);
    }

    #[test]
    fn roi_and_determinism() {
        let img = gradient(20, 15);
        let roi = Rect {
            x: 3,
            y: 2,
            w: 10,
            h: 9,
        };
        let p = SoftFocusParams {
            inner: -100,
            outer: 200,
        };
        let a = soft_focus(&img, roi, &p);
        let b = soft_focus(&img, roi, &p);
        assert_eq!(a, b);
        assert_outside_untouched(&img, &a, roi);
        assert_ne!(a, img);
    }

    #[test]
    fn smoothing_reduces_variation() {
        let mut img = Image::new(16, 16, [0; 3]);
        for y in 0..16 {
            for x in 0..16 {
                let v = if (x + y) % 2 == 0 { 255 } else { 0 };
                img.set(x, y, [v; 3]);
            }
        }
        let o = soft_focus(
            &img,
            img.rect(),
            &SoftFocusParams {
                inner: 255,
                outer: 255,
            },
        );
        let tv = |im: &Image| -> i64 {
            let mut s = 0;
            for y in 0..16 {
                for x in 1..16 {
                    s += (im.get(x, y)[0] as i64 - im.get(x - 1, y)[0] as i64).abs();
                }
            }
            s
        };
        assert!(tv(&o) < tv(&img) / 2);
    }

    #[test]
    fn no_panic_and_extremes() {
        for p in [
            SoftFocusParams::default(),
            SoftFocusParams {
                inner: -255,
                outer: 255,
            },
            SoftFocusParams {
                inner: 255,
                outer: -255,
            },
            SoftFocusParams {
                inner: i32::MIN,
                outer: i32::MAX,
            },
        ] {
            smoke(|img, r| soft_focus(img, r, &p));
        }
    }
}
