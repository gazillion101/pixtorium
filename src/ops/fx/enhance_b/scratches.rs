//! UX-207: Enhance › Scratch removal, a tool for
//! scratches on scanned prints, slides and negatives: thin lines in any
//! direction, lighter or darker than the picture (brightness scratches),
//! or bluish / yellowish ones (color scratches, in the emulsion's dye
//! layers), are found and filled from the clean pixels beside them.
//!
//! How it works:
//! - Color scratches: the blue-yellow difference (as JPEG's Cb, so its
//!   negative for a scan from a negative) is compared with its 7 x 7
//!   median and weighted by the blue; at half size the lines are found by
//!   correlation with eight 7 x 7 line patterns and kept where neither
//!   too few nor too many are around (9 x 9); back at full size the mask
//!   is widened three times (a pixel joins when 3 of its 3 x 3 are in).
//! - Brightness scratches: the grey (inverted for a positive, so a
//!   negative's light lines and a print's dark ones) is correlated with
//!   eight 5 x 5 line patterns; lone pixels are dropped, then what is not
//!   line-like at 9 x 9 to 17 x 17 (fewer than half the window, or more
//!   than twice), lone pixels again, and the mask grows by a pixel.
//! - Repair: each pixel of a scratch takes the nearest clean pixel within
//!   two (not the corners), else the median of the 15 x 15 around it.
//!
//! Detection and repair reach the area's edges (no two-pixel border is
//! left, so a scratch reaching the edge is not copied back in from it),
//! the color mask's outer ring and odd last row and column are treated as
//! the rest, and a correlation of exactly 128 counts.

use crate::core::{Image, Rect};
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

/// The smallest area it works on, each way.
pub const MIN_SIZE: usize = 30;

/// Which scratches to remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Color,
    Brightness,
    Both,
}

/// Rows of a `w` x `h` plane, each worked out by `f(y)`, in parallel
/// where there are threads.
fn rows<T: Send>(h: usize, f: impl Fn(usize) -> Vec<T> + Sync + Send) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    let v: Vec<Vec<T>> = (0..h).into_par_iter().map(f).collect();
    #[cfg(target_arch = "wasm32")]
    let v: Vec<Vec<T>> = (0..h).map(f).collect();
    v.into_iter().flatten().collect()
}

fn clampc(i: i64, n: usize) -> usize {
    i.clamp(0, n as i64 - 1) as usize
}

fn mirror(i: i64, n: usize) -> usize {
    let n = n as i64;
    let mut i = i.abs();
    if i >= n {
        i = 2 * n - i - 2;
    }
    i.clamp(0, n - 1) as usize
}

/// How far each value is above the 24th smallest of its 7 x 7, doubled.
fn med_resid7(p: &[u8], w: usize, h: usize) -> Vec<u8> {
    const NEED: u32 = 24;
    rows(h, |y| {
        let mut hist = [0u32; 256];
        for j in -3..=3 {
            for i in -3..=3 {
                hist[p[clampc(y as i64 + j, h) * w + clampc(i, w)] as usize] += 1;
            }
        }
        // The median and how many lie below it.
        let (mut med, mut below) = (0usize, 0u32);
        let settle = |hist: &[u32; 256], med: &mut usize, below: &mut u32| {
            while *below >= NEED {
                *med -= 1;
                *below -= hist[*med];
            }
            while *below + hist[*med] < NEED {
                *below += hist[*med];
                *med += 1;
            }
        };
        settle(&hist, &mut med, &mut below);
        let mut out = Vec::with_capacity(w);
        for x in 0..w {
            if x > 0 {
                for j in -3..=3 {
                    let row = clampc(y as i64 + j, h) * w;
                    let (old, new) = (
                        p[row + clampc(x as i64 - 4, w)] as usize,
                        p[row + clampc(x as i64 + 3, w)] as usize,
                    );
                    hist[old] -= 1;
                    if old < med {
                        below -= 1;
                    }
                    hist[new] += 1;
                    if new < med {
                        below += 1;
                    }
                }
                settle(&hist, &mut med, &mut below);
            }
            let s = p[y * w + x] as usize;
            out.push(if s > med {
                (2 * (s - med)).min(255) as u8
            } else {
                0
            });
        }
        out
    })
}

/// 2 x 2 averages (whole blocks).
fn down2(p: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (hw, hh) = (w / 2, h / 2);
    let v = rows(hh, |y| {
        (0..hw)
            .map(|x| {
                let s = p[2 * y * w + 2 * x] as u32
                    + p[2 * y * w + 2 * x + 1] as u32
                    + p[(2 * y + 1) * w + 2 * x] as u32
                    + p[(2 * y + 1) * w + 2 * x + 1] as u32;
                (s / 2 / 2) as u8
            })
            .collect()
    });
    (v, hw, hh)
}

/// The eight line patterns of an n x n window: for each, the column of
/// the line in each row (the horizontal one: the middle row).
fn lines(n: usize) -> Vec<Vec<(usize, usize)>> {
    let c = n / 2;
    let rowcols = |cols: &[usize]| -> Vec<(usize, usize)> {
        cols.iter().enumerate().map(|(r, &x)| (r, x)).collect()
    };
    if n == 7 {
        vec![
            (0..7).map(|x| (3, x)).collect(),
            (0..7).map(|y| (y, 3)).collect(),
            rowcols(&[0, 1, 2, 3, 4, 5, 6]),
            rowcols(&[6, 5, 4, 3, 2, 1, 0]),
            rowcols(&[2, 2, 3, 3, 3, 4, 4]),
            rowcols(&[4, 4, 3, 3, 3, 2, 2]),
            vec![(2, 5), (2, 6), (3, 2), (3, 3), (3, 4), (4, 0), (4, 1)],
            vec![(2, 0), (2, 1), (3, 2), (3, 3), (3, 4), (4, 5), (4, 6)],
        ]
    } else {
        vec![
            (0..5).map(|x| (c, x)).collect(),
            (0..5).map(|y| (y, c)).collect(),
            rowcols(&[0, 1, 2, 3, 4]),
            rowcols(&[4, 3, 2, 1, 0]),
            rowcols(&[1, 2, 2, 2, 3]),
            rowcols(&[3, 2, 2, 2, 1]),
            vec![(1, 4), (2, 1), (2, 2), (2, 3), (3, 0)],
            vec![(1, 0), (2, 1), (2, 2), (2, 3), (3, 4)],
        ]
    }
}

/// How line-like each pixel's n x n neighborhood is (0..255): the best
/// correlation with a line pattern (on the line n - 1, elsewhere -1),
/// edges replicated.
fn line_corr(p: &[u8], w: usize, h: usize, n: usize) -> Vec<u8> {
    let pats = lines(n);
    let r = (n / 2) as i64;
    let nn = (n * n) as i64;
    let norm = if n == 7 { 17.1464282 } else { 10.0 };
    rows(h, |y| {
        let mut out = Vec::with_capacity(w);
        let mut win = vec![0i64; n * n];
        for x in 0..w {
            let (mut s, mut ss) = (0i64, 0i64);
            for j in 0..n {
                for i in 0..n {
                    let v = p[clampc(y as i64 + j as i64 - r, h) * w
                        + clampc(x as i64 + i as i64 - r, w)] as i64;
                    win[j * n + i] = v;
                    s += v;
                    ss += v * v;
                }
            }
            let ssx = ss - s * s / nn;
            if ssx == 0 {
                out.push(0);
                continue;
            }
            let d = (ssx as f64).sqrt() * norm;
            let mut m = 0.0f64;
            for pat in &pats {
                let line: i64 = pat.iter().map(|&(row, col)| win[row * n + col]).sum();
                let k = n as i64 * line - s;
                let c = k as f64 / d;
                if c > m {
                    m = c;
                }
            }
            out.push(((m * 255.0) as i64).clamp(0, 255) as u8);
        }
        out
    })
}

/// Sums of `v` over each pixel's k x k window, edges mirrored.
fn window_sums(v: &[u32], w: usize, h: usize, k: usize) -> Vec<u32> {
    let r = (k / 2) as i64;
    let xs: Vec<usize> = (-r..w as i64 + r).map(|x| mirror(x, w)).collect();
    let ys: Vec<usize> = (-r..h as i64 + r).map(|y| mirror(y, h)).collect();
    // Each row's sums across k columns.
    let across = rows(h, |y| {
        let row = &v[y * w..(y + 1) * w];
        let mut s: u32 = xs[..k].iter().map(|&x| row[x]).sum();
        let mut out = Vec::with_capacity(w);
        out.push(s);
        for x in 1..w {
            s = s + row[xs[x + k - 1]] - row[xs[x - 1]];
            out.push(s);
        }
        out
    });
    // Then down k rows.
    rows(h, |y| {
        let mut out = vec![0u32; w];
        for &sy in &ys[y..y + k] {
            for (o, a) in out.iter_mut().zip(&across[sy * w..(sy + 1) * w]) {
                *o += a;
            }
        }
        out
    })
}

/// 3 x 3 sums at or above `thr` become 255, the rest 0 (edges mirrored).
fn box3(m: &[u8], w: usize, h: usize, thr: u32) -> Vec<u8> {
    let v: Vec<u32> = m.iter().map(|&x| x as u32).collect();
    window_sums(&v, w, h, 3)
        .into_iter()
        .map(|s| if s >= thr { 255 } else { 0 })
        .collect()
}

/// Drops set pixels with nothing set in the ring around them, or nothing
/// in the ring beyond it (edges mirrored).
fn isolate(m: &[u8], w: usize, h: usize) -> Vec<u8> {
    rows(h, |y| {
        let at = |dx: i64, dy: i64, x: usize| {
            m[mirror(y as i64 + dy, h) * w + mirror(x as i64 + dx, w)] != 0
        };
        (0..w)
            .map(|x| {
                let v = m[y * w + x];
                if v == 0 {
                    return 0;
                }
                let ring = |d: i64| {
                    (-d..=d).any(|i| at(i, -d, x) || at(i, d, x))
                        || (-d + 1..d).any(|j| at(-d, j, x) || at(d, j, x))
                };
                if ring(1) && ring(2) { v } else { 0 }
            })
            .collect()
    })
}

/// Keeps set pixels whose k x k window holds lo..=hi set pixels.
fn countfilt(m: &[u8], w: usize, h: usize, k: usize, lo: u32, hi: u32) -> Vec<u8> {
    let set: Vec<u32> = m.iter().map(|&x| (x != 0) as u32).collect();
    let c = window_sums(&set, w, h, k);
    m.iter()
        .enumerate()
        .map(|(i, &v)| {
            if v != 0 && (lo..=hi).contains(&c[i]) {
                v
            } else {
                0
            }
        })
        .collect()
}

/// Fills the scratch pixels (`mask` non-zero, by how much) of the area.
fn repair(src: &[[u8; 3]], mask: &[u8], w: usize, h: usize) -> Vec<[u8; 3]> {
    rows(h, |y| {
        let mut chan: Vec<Vec<u8>> = (0..3).map(|_| Vec::with_capacity(225)).collect();
        (0..w)
            .map(|x| {
                let m = mask[y * w + x] as u32;
                let s = src[y * w + x];
                if m == 0 {
                    return s;
                }
                let mut best = 8;
                let mut rep = None;
                for dy in -2i64..=2 {
                    for dx in -2i64..=2 {
                        let (xx, yy) = (clampc(x as i64 + dx, w), clampc(y as i64 + dy, h));
                        let d = dx * dx + dy * dy;
                        if mask[yy * w + xx] == 0 && d < best {
                            best = d;
                            rep = Some(src[yy * w + xx]);
                        }
                    }
                }
                let rep = rep.unwrap_or_else(|| {
                    chan.iter_mut().for_each(Vec::clear);
                    for j in -7i64..=7 {
                        for i in -7i64..=7 {
                            let p = src[clampc(y as i64 + j, h) * w + clampc(x as i64 + i, w)];
                            for c in 0..3 {
                                chan[c].push(p[c]);
                            }
                        }
                    }
                    let mut r = [0u8; 3];
                    for c in 0..3 {
                        chan[c].sort_unstable();
                        r[c] = chan[c][112];
                    }
                    r
                });
                let mix = |c: usize| ((s[c] as u32 * (255 - m) + rep[c] as u32 * m) / 255) as u8;
                [mix(0), mix(1), mix(2)]
            })
            .collect()
    })
}

/// The color scratches' mask (full size, 0 or 255).
fn color_mask(px: &[[u8; 3]], w: usize, h: usize, positive: bool) -> Vec<u8> {
    let mut c = Vec::with_capacity(w * h);
    let mut bp = Vec::with_capacity(w * h);
    for p in px {
        // Channels in R, G, B order.
        let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
        let v = (500 * b - 332 * g - 169 * r) / 1000 + 128;
        if positive {
            c.push(v.clamp(0, 255) as u8);
            bp.push(b as u8);
        } else {
            c.push((255 - v).clamp(0, 255) as u8);
            bp.push((255 - b) as u8);
        }
    }
    let resid = med_resid7(&c, w, h);
    let p: Vec<u8> = c
        .iter()
        .zip(&bp)
        .map(|(&c, &b)| ((c as u32 * b as u32) / 255).min(255) as u8)
        .collect();
    let (ph, hw, hh) = down2(&p, w, h);
    let l: Vec<u8> = line_corr(&ph, hw, hh, 7)
        .into_iter()
        .map(|v| if v < 128 { 0 } else { v })
        .collect();
    let (rh, _, _) = down2(&resid, w, h);
    let q: Vec<u32> = l
        .iter()
        .zip(&rh)
        .map(|(&l, &r)| ((l as u32 * r as u32 * 16) / 255).min(255))
        .collect();
    // Density: neither too little nor too much around (9 x 9).
    let (lo, hi) = (9 * 9 * 5 * 255 / 100, 9 * 9 * 50 * 255 / 100);
    let sums = window_sums(&q, hw, hh, 9);
    let q: Vec<u8> = q
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            if v != 0 && (lo..=hi).contains(&sums[i]) {
                v as u8
            } else {
                0
            }
        })
        .collect();
    // Full size (an odd last row or column as the one before it), binary.
    let mut m: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let v = q[(y / 2).min(hh - 1) * hw + (x / 2).min(hw - 1)];
            if v > 0 { 255 } else { 0 }
        })
        .collect();
    for _ in 0..3 {
        m = box3(&m, w, h, 765);
    }
    m
}

/// The brightness scratches' mask (full size, 0 or 255).
fn brightness_mask(px: &[[u8; 3]], w: usize, h: usize, positive: bool) -> Vec<u8> {
    let g: Vec<u8> = px
        .iter()
        .map(|p| {
            let a = ((p[0] as u32 + p[1] as u32 + p[2] as u32) / 3) as u8;
            if positive { 255 - a } else { a }
        })
        .collect();
    let mut m: Vec<u8> = line_corr(&g, w, h, 5)
        .into_iter()
        .map(|v| if v >= 128 { 255 } else { 0 })
        .collect();
    for _ in 0..5 {
        m = isolate(&m, w, h);
    }
    for k in [9usize, 11, 13, 15, 17] {
        m = countfilt(&m, w, h, k, (k as u32).div_ceil(2), 2 * k as u32);
    }
    for _ in 0..5 {
        m = isolate(&m, w, h);
    }
    box3(&m, w, h, 255)
}

/// Removes scratches from `roi` of `src`. `positive`: scanned from a
/// print or slide (else a negative). Pixels outside `roi` are not read or
/// changed.
pub fn remove_scratches(
    src: &Image,
    roi: Rect,
    positive: bool,
    kind: Kind,
) -> Result<Image, String> {
    let roi = Rect {
        x: roi.x.min(src.w),
        y: roi.y.min(src.h),
        w: roi.w.min(src.w.saturating_sub(roi.x)),
        h: roi.h.min(src.h.saturating_sub(roi.y)),
    };
    if roi.w < MIN_SIZE || roi.h < MIN_SIZE {
        return Err(crate::i18n::en_args(
            "Scratch removal needs an area at least {min} pixels each way.",
            &[("min", &MIN_SIZE)],
        ));
    }
    let (w, h) = (roi.w, roi.h);
    let mut px: Vec<[u8; 3]> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| src.get(roi.x + x, roi.y + y))
        .collect();
    if kind != Kind::Brightness {
        let m = color_mask(&px, w, h, positive);
        px = repair(&px, &m, w, h);
    }
    if kind != Kind::Color {
        let m = brightness_mask(&px, w, h, positive);
        px = repair(&px, &m, w, h);
    }
    let mut out = src.clone();
    for y in 0..h {
        for x in 0..w {
            out.set(roi.x + x, roi.y + y, px[y * w + x]);
        }
    }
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

    #[test]
    fn the_building_blocks_match_the_reference() {
        // A light column through 5 x 5: a perfect line.
        let mut p = vec![10u8; 25];
        for y in 0..5 {
            p[y * 5 + 2] = 60;
        }
        assert_eq!(line_corr(&p, 5, 5, 5)[12], 255);
        let mut p = vec![10u8; 25];
        p[12] = 60;
        assert_eq!(line_corr(&p, 5, 5, 5)[12], 104);
        assert_eq!(line_corr(&[77u8; 25], 5, 5, 5)[12], 0, "flat");
        let ramp: Vec<u8> = (0..25)
            .map(|i| ((7 * (i % 5) + 3 * (i / 5)) % 50) as u8)
            .collect();
        assert_eq!(line_corr(&ramp, 5, 5, 5)[12], 0);
        // The 24th of 49, not the 25th.
        let mut z = vec![0u8; 49];
        z[24] = 200;
        assert_eq!(med_resid7(&z, 7, 7)[24], 255);
        let ramp: Vec<u8> = (0..49).collect();
        assert_eq!(med_resid7(&ramp, 7, 7)[24], 2);
    }

    /// The worked example: a light vertical scratch on a grey gradient,
    /// from a negative: filled from beside it, all the way to the edges
    /// (the outer rows included); from a positive, nothing.
    #[test]
    fn a_light_scratch_from_a_negative_is_filled() {
        let mut img = Image::new(32, 32, [0, 0, 0]);
        for y in 0..32 {
            for x in 0..32 {
                let v = if x == 15 { 230 } else { (60 + 2 * x + y) as u8 };
                img.set(x, y, [v, v, v]);
            }
        }
        let out = remove_scratches(&img, all(&img), false, Kind::Brightness).unwrap();
        let row: Vec<u8> = (12..19).map(|x| out.get(x, 16)[0]).collect();
        assert_eq!(row, [100, 102, 102, 102, 110, 110, 112]);
        for y in 0..32 {
            assert!(out.get(15, y)[0] < 200, "row {y}: {:?}", out.get(15, y));
        }
        let pos = remove_scratches(&img, all(&img), true, Kind::Brightness).unwrap();
        assert_eq!(pos, img, "a positive's scratches are dark");
    }

    /// The worked example: a bluish line on grey, a positive, color only:
    /// all grey again.
    #[test]
    fn a_blue_scratch_is_removed_by_color() {
        let mut img = Image::new(32, 32, [100, 100, 100]);
        for y in 0..32 {
            img.set(15, y, [100, 100, 200]);
        }
        let out = remove_scratches(&img, all(&img), true, Kind::Color).unwrap();
        assert!(
            out.px.iter().all(|p| *p == [100, 100, 100]),
            "{:?}",
            out.get(15, 0)
        );
    }

    /// The worked example: a dark horizontal scratch on color, a positive:
    /// each pixel takes its nearest clean neighbor, up to the edge.
    #[test]
    fn a_dark_scratch_on_a_print_is_filled() {
        let mut img = Image::new(32, 32, [0, 0, 0]);
        for y in 0..32 {
            for x in 0..32 {
                let (b, g, r) = (
                    (40 + 3 * x + y) % 256,
                    (90 + x) % 256,
                    (150 - y as i32).rem_euclid(256) as usize,
                );
                let mut p = [r as u8, g as u8, b as u8];
                if y == 12 {
                    p = p.map(|v| v / 3);
                }
                img.set(x, y, p);
            }
        }
        let out = remove_scratches(&img, all(&img), true, Kind::Brightness).unwrap();
        assert_eq!(out.get(2, 12), [140, 92, 56]);
        assert_eq!(out.get(16, 12), [140, 106, 98]);
        assert!(
            out.get(1, 12)[0] > 100,
            "not the scratch copied back: {:?}",
            out.get(1, 12)
        );
    }

    #[test]
    fn a_small_area_is_refused() {
        let img = Image::new(40, 20, [0, 0, 0]);
        assert!(
            remove_scratches(&img, all(&img), false, Kind::Both)
                .unwrap_err()
                .contains("30 pixels")
        );
    }
}
