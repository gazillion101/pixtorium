//! Effects → Posterize.
//!
//! Per channel, with `L` levels: `step = (255 + (L-1)/2) / (L-1)` (integer,
//! rounded), `out = min(255, ((v + step/2) / step) * step)`.

use crate::ops::fx::accidents::{Image, Rect, clip_roi};

/// Dialog limits ("2..64" next to each edit box).
pub const LEVELS_MIN: u32 = 2;
pub const LEVELS_MAX: u32 = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct PosterizeParams {
    /// Number of levels for red, green and blue, 2..=64, default 10.
    pub levels: [u32; 3],
}

impl Default for PosterizeParams {
    fn default() -> Self {
        PosterizeParams { levels: [10; 3] }
    }
}

/// Quantization step for `levels` levels.
pub fn step(levels: u32) -> u32 {
    let n = levels.clamp(LEVELS_MIN, LEVELS_MAX) - 1;
    (n / 2 + 255) / n
}

/// Builds the 256-entry lookup table for one channel.
fn lut(levels: u32) -> [u8; 256] {
    let s = step(levels);
    let mut t = [0u8; 256];
    for (v, o) in t.iter_mut().enumerate() {
        *o = (((v as u32 + s / 2) / s) * s).min(255) as u8;
    }
    t
}

/// Posterize.
pub fn posterize(src: &Image, roi: Rect, p: &PosterizeParams) -> Image {
    let mut out = src.clone();
    let Some(r) = clip_roi(src, roi) else {
        return out;
    };
    let luts = [lut(p.levels[0]), lut(p.levels[1]), lut(p.levels[2])];
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            let c = src.get(x, y);
            out.set(
                x,
                y,
                [
                    luts[0][c[0] as usize],
                    luts[1][c[1] as usize],
                    luts[2][c[2] as usize],
                ],
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::accidents::testutil::*;

    #[test]
    fn steps_match_the_reference() {
        assert_eq!(step(2), 255);
        assert_eq!(step(10), 28); // (255 + 4) / 9
        assert_eq!(step(64), 4); // (255 + 31) / 63
        assert_eq!(step(0), 255); // clamped to 2
        assert_eq!(step(1000), 4); // clamped to 64
    }

    #[test]
    fn known_values() {
        let img = Image::new(1, 1, [255, 13, 14]);
        let out = posterize(&img, img.rect(), &PosterizeParams::default());
        // 255: (255+14)/28 = 9 → 252; 13: 27/28 = 0; 14: 28/28 = 1 → 28.
        assert_eq!(out.get(0, 0), [252, 0, 28]);
        let p = PosterizeParams { levels: [64, 2, 3] };
        let out = posterize(&img, img.rect(), &p);
        // 64 levels: (255+2)/4*4 = 256 → 255; 2 levels: (13+127)/255 = 0;
        // 3 levels: step 128, (14+64)/128 = 0.
        assert_eq!(out.get(0, 0), [255, 0, 0]);
    }

    #[test]
    fn deterministic_roi_and_smoke() {
        let img = gradient(20, 12);
        let roi = Rect {
            x: 3,
            y: 2,
            w: 9,
            h: 6,
        };
        let p = PosterizeParams::default();
        let a = posterize(&img, roi, &p);
        assert_eq!(a, posterize(&img, roi, &p));
        assert_outside_untouched(&img, &a, roi);
        smoke(|i, r| posterize(i, r, &p));
    }

    #[test]
    fn default_reduces_distinct_values() {
        let img = gradient(64, 64);
        let out = posterize(&img, img.rect(), &PosterizeParams::default());
        let mut seen = std::collections::BTreeSet::new();
        for p in &out.px {
            seen.insert(p[0]);
        }
        assert!(seen.len() <= 10, "{seen:?}");
        assert!(seen.len() >= 8);
    }
}
