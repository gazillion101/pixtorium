//! Effects → Wind Out.
//!
//! Each selection row is scanned left to right. Wherever the brightness
//! jumps by more than a phase-dependent threshold, the pixel's color is
//! "blown" leftwards over a run whose length grows with the jump. The last
//! pixel of every row is replaced by the background color, which is blown
//! in from the right edge; above phase 80 that run grows by
//! `(phase − 80)·width/20`, so at phase 100 the whole row turns into the
//! background color (the image has been blown out).
//!
//! Per row of width `w` with source pixels `s[i]` (`s[w-1]` := color):
//! ```text
//! thr   = (100 − phase)·10 / 99                     (C int division)
//! L(c)  = (c.r + c.g + c.b + 2) / 3
//! prevL = L(color)
//! for i in 0..w:
//!     d = |L(s[i]) − prevL| · phase / 99
//!     if d <= thr and i != w-1:  o[i] = s[i]
//!     else:
//!         if i != w-1: d -= thr
//!         elif phase > 80: d += (phase − 80)·w / 20
//!         o[j] = s[i] for j in max(0, i−d) .. i      (j < i)
//!     prevL = L(s[i])
//! ```
//! In the `else` branch `o[i]` itself is also set to `s[i]`, so every
//! output pixel, including the last column, is written.

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::enhance_b::common::clip_roi;

/// Parameters of Wind Out.
#[derive(Clone, Debug, PartialEq)]
pub struct WindOutParams {
    /// Background color blown in from the right ("Color" button / pipette;
    /// default black).
    pub color: Rgb,
    /// "Phase:" 0..=100, default 50.
    pub phase: i32,
}

impl Default for WindOutParams {
    fn default() -> Self {
        WindOutParams {
            color: [0, 0, 0],
            phase: 50,
        }
    }
}

#[inline]
fn lum(c: Rgb) -> i64 {
    (c[0] as i64 + c[1] as i64 + c[2] as i64 + 2) / 3
}

/// Effects → Wind Out.
pub fn wind_out(src: &Image, roi: Rect, params: &WindOutParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let phase = params.phase.clamp(0, 100) as i64;
    let thr = (100 - phase) * 10 / 99;
    let w = roi.w;
    let mut s: Vec<Rgb> = Vec::with_capacity(w);
    for r in 0..roi.h {
        let y = roi.y + r;
        s.clear();
        s.extend_from_slice(&src.row(y)[roi.x..roi.x + w]);
        s[w - 1] = params.color;
        let o = &mut out.row_mut(y)[roi.x..roi.x + w];
        let mut prev_l = lum(params.color);
        for i in 0..w {
            let l = lum(s[i]);
            let mut d = (l - prev_l).abs() * phase / 99;
            let last = i == w - 1;
            if d <= thr && !last {
                o[i] = s[i];
            } else {
                if !last {
                    d -= thr;
                } else if phase > 80 {
                    d += (phase - 80) * w as i64 / 20;
                }
                let start = (i as i64 - d).max(0) as usize;
                for v in &mut o[start..i] {
                    *v = s[i];
                }
                // o[i] itself is written on this branch too.
                o[i] = s[i];
            }
            prev_l = l;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    #[test]
    fn phase_zero_only_paints_last_column() {
        let img = gradient(10, 4);
        let p = WindOutParams {
            color: [1, 2, 3],
            phase: 0,
        };
        let o = wind_out(&img, img.rect(), &p);
        for y in 0..4 {
            for x in 0..9 {
                assert_eq!(o.get(x, y), img.get(x, y));
            }
            assert_eq!(o.get(9, y), [1, 2, 3]);
        }
    }

    #[test]
    fn phase_100_blows_everything_out() {
        let img = gradient(16, 5);
        let p = WindOutParams {
            color: [9, 8, 7],
            phase: 100,
        };
        let o = wind_out(&img, img.rect(), &p);
        assert!(o.px.iter().all(|&c| c == [9, 8, 7]));
    }

    #[test]
    fn known_edge_run() {
        // Row: 0,0,0,0,0,255,255,255 ; color 255 (white); phase 50.
        // thr = 50*10/99 = 5. prevL starts at 255.
        // i=0: d=255*50/99=128 > 5 -> run 123, writes j<0: none; o[0]=0.
        // i=1..4: d=0. i=5: d=128-5=123 -> o[0..5]=255. i=6: d=0.
        // i=7 (last, color 255): d=0, phase<=80 -> o[7]=255.
        let mut img = Image::new(8, 1, [0; 3]);
        for x in 5..8 {
            img.set(x, 0, [255; 3]);
        }
        let o = wind_out(
            &img,
            img.rect(),
            &WindOutParams {
                color: [255; 3],
                phase: 50,
            },
        );
        assert!(o.px.iter().all(|&c| c == [255; 3]));
        // Short jump: 0 -> 30 at x=12; d = 30*50/99 = 15 > thr -> run 10:
        // o[2..12] = 30, o[0..2] stay 0. Color 30 keeps the last pixel.
        let mut img = Image::new(16, 1, [0; 3]);
        for x in 12..16 {
            img.set(x, 0, [30; 3]);
        }
        let o = wind_out(
            &img,
            img.rect(),
            &WindOutParams {
                color: [30; 3],
                phase: 50,
            },
        );
        let mut want = vec![30u8; 16];
        want[0] = 0;
        want[1] = 0;
        assert_eq!(o.px.iter().map(|c| c[0]).collect::<Vec<_>>(), want);
    }

    #[test]
    fn roi_and_determinism() {
        let img = gradient(20, 12);
        let roi = Rect {
            x: 4,
            y: 3,
            w: 9,
            h: 6,
        };
        let p = WindOutParams::default();
        let a = wind_out(&img, roi, &p);
        assert_eq!(a, wind_out(&img, roi, &p));
        assert_outside_untouched(&img, &a, roi);
    }

    #[test]
    fn no_panic() {
        for ph in [-5, 0, 50, 81, 100, 1000, i32::MIN, i32::MAX] {
            smoke(|img, r| {
                wind_out(
                    img,
                    r,
                    &WindOutParams {
                        color: [200, 10, 50],
                        phase: ph,
                    },
                )
            });
        }
    }
}
