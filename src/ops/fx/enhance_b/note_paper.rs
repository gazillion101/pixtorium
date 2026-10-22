//! Effects → Note Paper.
//!
//! Turns the image into a gray "embossed paper" picture: brightness is
//! posterized into `Levels` light paper tones (127..255), dark line pixels
//! are drawn where the tone steps up horizontally in this row and near the
//! same place in the next row, and then a second, right-to-left pass turns
//! each line pixel into a soft shadow that fades back to the paper tone over
//! a few pixels (`Relief` controls how slowly). `Grain` adds a small random
//! texture and brightens tone steps.
//!
//! See `specs/enhance_b.md` for the pseudocode.

use crate::core::{Image, LcgRand, Rect, Rgb};
use crate::ops::fx::enhance_b::common::clip_roi;

/// Parameters of Note Paper.
#[derive(Clone, Debug, PartialEq)]
pub struct NotePaperParams {
    /// "Levels", 2..=32, default 2: number of paper tones.
    pub levels: u32,
    /// "Relief", 0..=16, default 0: shadow length behind lines
    /// (0 = shadows vanish immediately, 16 = longest fade).
    pub relief: u32,
    /// "Grain", 0..=32, default 0: paper noise on/off (any
    /// non-zero value) and tone-step highlight strength.
    pub grain: u32,
    /// Seed for the linear congruential `rand()` used by the grain
    /// (default 1).
    pub seed: u32,
}

impl Default for NotePaperParams {
    fn default() -> Self {
        // Levels 2 (values < 2 are forced to 2), Relief 0, Grain 0.
        NotePaperParams {
            levels: 2,
            relief: 0,
            grain: 0,
            seed: 1,
        }
    }
}

impl NotePaperParams {
    pub const LEVELS_MIN: u32 = 2;
    pub const LEVELS_MAX: u32 = 32;
    pub const RELIEF_MAX: u32 = 16;
    pub const GRAIN_MAX: u32 = 32;
}

#[inline]
fn bright(c: Rgb) -> i32 {
    (c[0] as i32 + c[1] as i32 + c[2] as i32) / 3
}

/// Posterize brightness `v` into a paper tone. `q = 255 / levels`.
/// `t = ((v + q) / q * q) / 2 + 127`; results above 255 are replaced by
/// `ovf` (255, or 250 at one call site).
#[inline]
fn tone(v: i32, q: i32, ovf: i32) -> i32 {
    let t = (((v + q) / q * q) >> 1) + 127;
    if t > 255 { ovf } else { t }
}

/// Note Paper. Pixels outside `roi` are unchanged. Reads the row below and
/// one/two pixels to the right of the ROI (clamped to the image).
pub fn note_paper(src: &Image, roi: Rect, params: &NotePaperParams) -> Image {
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let levels = params
        .levels
        .clamp(NotePaperParams::LEVELS_MIN, NotePaperParams::LEVELS_MAX) as i32;
    let relief = params.relief.min(NotePaperParams::RELIEF_MAX) as i32;
    let grain2 = 2 * params.grain.min(NotePaperParams::GRAIN_MAX) as i64;
    let grain_on = i32::from(grain2 > 0);
    let q = 255 / levels;
    let mut rng = LcgRand::new(params.seed);
    let w = roi.w;
    let px = |y: usize, x: usize| -> Rgb { src.get_clamped(x as isize, y as isize) };
    let mut line = vec![0i32; w];

    for y in roi.y..roi.y + roi.h {
        if y + 1 >= src.h {
            // No row below (last image row): gray = max(r, g, b).
            for i in 0..w {
                let c = src.get(roi.x + i, y);
                let m = c[0].max(c[1]).max(c[2]);
                out.set(roi.x + i, y, [m, m, m]);
            }
            continue;
        }
        let x0 = roi.x;
        // Both rows are read from roi.x, also for selections not at the
        // left edge. Reads past the right edge are clamped.
        let cur_l = |i: usize| bright(px(y, x0 + i));
        let next_l = |i: usize| bright(px(y + 1, x0 + i));

        // ---- Pass 1: tones and line pixels, left to right ----
        let mut b = tone(next_l(0), q, 255); // next row, pixel i
        let mut n1 = tone(next_l(1), q, 255); // next row, pixel i+1
        let mut a = tone(cur_l(0), q, 255); // current row, pixel i
        // Next row, pixel i-1. For i = 0 we start with `b` (no step).
        let mut prev = b;
        for i in 0..w {
            let n2 = tone(next_l(i + 2), q, 255);
            let mut c = tone(cur_l(i + 1), q, 250);
            // rand() is drawn for every pixel; multiplied by the grain flag.
            let noise = (rng.rand() * grain_on) / -8000;
            c = (c + noise) & 0xff;
            let f1 = b - prev > 8;
            let f2 = n1 - b > 8;
            let f3 = n2 - n1 > 8;
            if c - a > 8 && (f1 || f2 || f3) {
                a = 0;
            }
            line[i] = a;
            prev = b;
            b = n1;
            n1 = n2;
            a = c;
        }

        // ---- Pass 2: shadows and grain highlights, right to left ----
        let mut active = false;
        let mut level: i32 = grain_on;
        let mut count: i32 = grain_on;
        let mut target: i32 = grain_on;
        let mut res = vec![0i32; w];
        for j in (0..w).rev() {
            let v = line[j];
            // Left neighbor from pass 1; at j = 0, the pixel itself.
            let l = if j == 0 { v } else { line[j - 1] };
            if v == 0 {
                active = true;
                count = 5;
                level = 0;
                target = l;
            }
            if v - target > 8 && count != 0 {
                active = false;
            }
            let o = if active && level < 127 {
                count -= 1;
                // target >= level always holds.
                let d = (target - level).max(0) as u32;
                level += (((d * 24) / (relief as u32 + 3)) >> 3) as i32;
                level & 0xff
            } else {
                // A negative result (pixel darker than its left neighbor
                // with grain > 0) also saturates to 255.
                let t = (v - l) as i64 * grain2 + v as i64;
                if !(0..255).contains(&t) {
                    255
                } else {
                    t as i32
                }
            };
            res[j] = o;
        }
        for i in 0..w {
            let g = res[i] as u8;
            out.set(x0 + i, y, [g, g, g]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::enhance_b::common::testutil::{assert_outside_untouched, gradient, smoke};

    #[test]
    fn tone_table() {
        // Levels 2: q = 127.
        assert_eq!(tone(0, 127, 255), 190);
        assert_eq!(tone(126, 127, 255), 190);
        assert_eq!(tone(127, 127, 255), 254);
        assert_eq!(tone(253, 127, 255), 254);
        assert_eq!(tone(254, 127, 255), 255);
        assert_eq!(tone(254, 127, 250), 250);
        // Levels 32: q = 7: v=0 → 7/2+127 = 130.
        assert_eq!(tone(0, 7, 255), 130);
    }

    #[test]
    fn smoke_sizes() {
        smoke(|img, r| note_paper(img, r, &NotePaperParams::default()));
        let big = NotePaperParams {
            levels: u32::MAX,
            relief: u32::MAX,
            grain: u32::MAX,
            seed: 7,
        };
        smoke(|img, r| note_paper(img, r, &big));
        let small = NotePaperParams {
            levels: 0,
            relief: 0,
            grain: 1,
            seed: 0,
        };
        smoke(|img, r| note_paper(img, r, &small));
    }

    #[test]
    fn deterministic_roi_gray() {
        let img = gradient(40, 30);
        let r = Rect {
            x: 5,
            y: 3,
            w: 30,
            h: 20,
        };
        let p = NotePaperParams {
            levels: 6,
            relief: 8,
            grain: 4,
            seed: 1,
        };
        let a = note_paper(&img, r, &p);
        assert_eq!(a, note_paper(&img, r, &p));
        assert_outside_untouched(&img, &a, r);
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let c = a.get(x, y);
                assert!(c[0] == c[1] && c[1] == c[2]);
            }
        }
    }

    #[test]
    fn flat_image_is_paper() {
        // Flat mid gray, levels 2: tone(128) = 254 everywhere; no lines.
        let img = Image::new(8, 4, [128, 128, 128]);
        let out = note_paper(&img, img.rect(), &NotePaperParams::default());
        for y in 0..3 {
            for x in 0..8 {
                assert_eq!(out.get(x, y), [254, 254, 254]);
            }
        }
        // Last image row: max channel.
        assert_eq!(out.get(0, 3), [128, 128, 128]);
    }

    #[test]
    fn step_makes_line_then_shadow() {
        // Dark left half, light right half: tone 190 | 254. The pixel just
        // left of the step in each row becomes a line pixel (0); relief 0
        // makes the shadow jump straight back to the left neighbor tone.
        let mut img = Image::new(8, 3, [0; 3]);
        for y in 0..3 {
            for x in 4..8 {
                img.set(x, y, [200, 200, 200]);
            }
        }
        let p = NotePaperParams::default();
        let out = note_paper(&img, img.rect(), &p);
        assert_eq!(out.get(3, 0), [190, 190, 190]);
        // Relief 16: the line pixel keeps a dark value: 190*24/19>>3 = 30.
        let out = note_paper(
            &img,
            img.rect(),
            &NotePaperParams {
                relief: 16,
                ..p.clone()
            },
        );
        assert_eq!(out.get(3, 0), [30, 30, 30]);
        // Next pixel left continues the fade: 30 + (160*24/19 >> 3) = 55.
        assert_eq!(out.get(2, 0), [55, 55, 55]);
    }
}
