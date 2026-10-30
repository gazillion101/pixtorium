//! UX-206: Enhance › Dust cleaner, a tool for dust on scans: specks darker (or lighter) than what is around them are found and
//! replaced by the median of their neighborhood.
//!
//! The grey plane ((R + G + B) / 3) is halved by 2 x 2
//! averages; a half pixel is dust when it is more than Gap darker (or
//! lighter) than the median of its 7 x 7 neighborhood; dust with more than
//! 25 other dust half pixels within its 29 x 29 neighborhood is not dust
//! (a dark area, not specks); the dust found is brought back to full size,
//! grown by a pixel, and each of its pixels is replaced, channel by
//! channel, by the median of the (2 Strength + 3) square around it.
//!
//! An odd last row or column is looked at too (its block averages what it
//! has), and the growth reaches the area's edge; values are held to their
//! ranges (Gap 1..50, Strength 1..10).

use crate::core::{Image, Rect};
use crate::ops::develop::color::{par_each, par_fill};

/// The smallest area it works on, each way.
pub const MIN_SIZE: usize = 30;

/// Cleans `roi` of `src`: `dark` dust (else light), `gap` how much darker
/// or lighter than around it a speck must be, `strength` the size of the
/// repair (1..10). Pixels outside `roi` are not read or changed.
pub fn dust_cleaner(
    src: &Image,
    roi: Rect,
    dark: bool,
    gap: i32,
    strength: i32,
) -> Result<Image, String> {
    let roi = Rect {
        x: roi.x.min(src.w),
        y: roi.y.min(src.h),
        w: roi.w.min(src.w.saturating_sub(roi.x)),
        h: roi.h.min(src.h.saturating_sub(roi.y)),
    };
    if roi.w < MIN_SIZE || roi.h < MIN_SIZE {
        return Err(crate::i18n::en_args(
            "Dust cleaner needs an area at least {min} pixels each way.",
            &[("min", &MIN_SIZE)],
        ));
    }
    let (gap, strength) = (gap.clamp(1, 50), strength.clamp(1, 10));
    let (w, h) = (roi.w, roi.h);
    let px = |x: usize, y: usize| src.get(roi.x + x, roi.y + y);
    let g: Vec<i32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (y, x)))
        .map(|(y, x)| {
            let p = px(x, y);
            (p[0] as i32 + p[1] as i32 + p[2] as i32) / 3
        })
        .collect();
    // Half size; an odd last block averages what it has.
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let mut half = vec![0i32; hw * hh];
    for y in 0..hh {
        for x in 0..hw {
            let (x2, y2) = ((2 * x + 1).min(w - 1), (2 * y + 1).min(h - 1));
            let cells = [(2 * x, 2 * y), (x2, 2 * y), (2 * x, y2), (x2, y2)];
            let full = x2 == 2 * x + 1 && y2 == 2 * y + 1;
            half[y * hw + x] = if full {
                cells.iter().map(|&(a, b)| g[b * w + a]).sum::<i32>() / 2 / 2
            } else {
                cells.iter().map(|&(a, b)| g[b * w + a]).sum::<i32>() / 4
            };
        }
    }
    // Dust on the half plane: the median of 7 x 7 (the 25th of 49).
    let mut dust = vec![false; hw * hh];
    par_each(&mut dust, |k, slot| {
        let (x, y) = (k % hw, k / hw);
        let mut win = Vec::with_capacity(49);
        {
            for j in -3i64..=3 {
                for i in -3i64..=3 {
                    let sx = (x as i64 + i).clamp(0, hw as i64 - 1) as usize;
                    let sy = (y as i64 + j).clamp(0, hh as i64 - 1) as usize;
                    win.push(half[sy * hw + sx]);
                }
            }
            win.sort_unstable();
            let (v, med) = (half[y * hw + x], win[24]);
            let d = if dark { med - v } else { v - med };
            *slot = d > gap;
        }
    });
    // Crowding: too much dust around is a dark area, not dust.
    let mirror = |i: i64, n: usize| -> usize {
        let n = n as i64;
        let mut i = i.abs();
        if i >= n {
            i = 2 * n - i - 2;
        }
        i.clamp(0, n - 1) as usize
    };
    let mut kept = dust.clone();
    par_each(&mut kept, |k, slot| {
        let (x, y) = (k % hw, k / hw);
        {
            if !dust[y * hw + x] {
                return;
            }
            let mut c = 0;
            for j in -14i64..=14 {
                for i in -14i64..=14 {
                    if dust[mirror(y as i64 + j, hh) * hw + mirror(x as i64 + i, hw)] {
                        c += 1;
                    }
                }
            }
            if c > 25 {
                *slot = false;
            }
        }
    });
    // Full size, grown by a pixel.
    let at = |x: usize, y: usize| kept[(y / 2) * hw + x / 2];
    let mut mask = vec![false; w * h];
    par_each(&mut mask, |k, slot| {
        let (x, y) = (k % w, k / w);
        {
            *slot = (y.saturating_sub(1)..=(y + 1).min(h - 1))
                .any(|b| (x.saturating_sub(1)..=(x + 1).min(w - 1)).any(|a| at(a, b)));
        }
    });
    // Repair: each channel's median of the n x n square.
    let n = (2 * strength + 3) as i64;
    let mut out = src.clone();
    par_fill(&mut out, roi, |x, y| {
        let mut chan: Vec<Vec<u8>> = (0..3)
            .map(|_| Vec::with_capacity((n * n) as usize))
            .collect();
        {
            if !mask[y * w + x] {
                return None;
            }
            chan.iter_mut().for_each(Vec::clear);
            for j in 0..n {
                for i in 0..n {
                    let sx = (x as i64 + i - n / 2).clamp(0, w as i64 - 1) as usize;
                    let sy = (y as i64 + j - n / 2).clamp(0, h as i64 - 1) as usize;
                    let p = px(sx, sy);
                    for c in 0..3 {
                        chan[c].push(p[c]);
                    }
                }
            }
            let mid = (n * n / 2) as usize;
            let m: Vec<u8> = chan
                .iter_mut()
                .map(|v| {
                    v.sort_unstable();
                    v[mid]
                })
                .collect();
            Some([m[0], m[1], m[2]])
        }
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    /// The worked example: a dark 2 x 2 speck on a gentle gradient, as
    /// the Heavy Black Dust macro's first pass (dark, gap 20, strength 5):
    /// the speck takes its neighborhood's values, its rim moves by one,
    /// and light dust leaves it alone.
    #[test]
    fn a_dark_speck_is_cleaned() {
        let mut img = Image::new(32, 32, [0, 0, 0]);
        for y in 0..32 {
            for x in 0..32 {
                let v = (60 + 2 * x + y) as u8;
                img.set(x, y, [v, v, v]);
            }
        }
        for (x, y) in [(10, 10), (11, 10), (10, 11), (11, 11)] {
            img.set(x, y, [20, 20, 20]);
        }
        let out = dust_cleaner(&img, all(&img), true, 20, 5).unwrap();
        let want = [
            ((9, 9), 86),
            ((10, 9), 88),
            ((9, 10), 87),
            ((10, 10), 89),
            ((11, 10), 92),
            ((9, 11), 88),
            ((10, 11), 91),
            ((11, 11), 93),
            ((9, 12), 89),
        ];
        for ((x, y), v) in want {
            assert_eq!(out.get(x, y), [v, v, v], "({x}, {y})");
        }
        let changed = img.px.iter().zip(&out.px).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 9);
        let light = dust_cleaner(&img, all(&img), false, 20, 5).unwrap();
        assert_eq!(light, img, "light dust: nothing");
    }

    /// A single white pixel on color, as the Heavy White Dust macro's
    /// second pass (light, gap 12, strength 2): only it changes, each
    /// channel to its own median.
    #[test]
    fn a_white_speck_takes_each_channels_median() {
        let mut img = Image::new(32, 32, [0, 0, 0]);
        for y in 0..32 {
            for x in 0..32 {
                img.set(x, y, [150, (90 + y) as u8, (40 + 3 * x) as u8]);
            }
        }
        img.set(7, 21, [255, 255, 255]);
        let out = dust_cleaner(&img, all(&img), false, 12, 2).unwrap();
        assert_eq!(out.get(7, 21), [150, 111, 61]);
        let changed = img.px.iter().zip(&out.px).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 1);
    }

    /// Crowding: a big dark square is not dust, and a speck near it is
    /// not taken either (more than 25 dust half pixels around it).
    #[test]
    fn crowded_dust_is_left_alone() {
        let mut img = Image::new(32, 32, [200, 200, 200]);
        for y in 8..20 {
            for x in 8..20 {
                img.set(x, y, [40, 40, 40]);
            }
        }
        for (x, y) in [(26, 26), (27, 26), (26, 27), (27, 27)] {
            img.set(x, y, [0, 0, 0]);
        }
        let out = dust_cleaner(&img, all(&img), true, 17, 4).unwrap();
        assert_eq!(out, img);
    }

    #[test]
    fn a_small_area_is_refused() {
        let img = Image::new(29, 40, [0, 0, 0]);
        assert!(
            dust_cleaner(&img, all(&img), true, 17, 4)
                .unwrap_err()
                .contains("30 pixels")
        );
    }

    /// D1: a speck in an odd last column is cleaned too.
    #[test]
    fn the_odd_last_column_is_cleaned() {
        let mut img = Image::new(33, 32, [128, 128, 128]);
        img.set(32, 10, [0, 0, 0]);
        img.set(32, 11, [0, 0, 0]);
        let out = dust_cleaner(&img, all(&img), true, 17, 4).unwrap();
        assert_eq!(out.get(32, 10), [128, 128, 128]);
    }
}
