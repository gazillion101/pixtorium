//! Edit → Processing effects that take the "Filter size" N×M parameter:
//! Hand drawing, Cleaning background, Mosaic, Faceted glass and Scatter.
//!
//! All five work on a sliding `sx`×`sy` window: window row `k` holds image
//! row `y - sy/2 + k` and window column `b` holds image column
//! `x - sx/2 + b`, both clamped to the image (the edges are replicated).
//!
//! Each per-op row routine works per channel; every op here treats the
//! channels identically, so the channel order does not matter for results.

use crate::core::{Image, LcgRand, Rect, Rgb};
use crate::ops::develop::color::{par_each, par_fill};

/// Filter-size dialog: the size always starts at 3×3.
pub const FILTER_SIZE_INITIAL: (usize, usize) = (3, 3);
/// Minimum of both scroll bars.
pub const FILTER_SIZE_MIN: usize = 2;
/// Maximum for Hand drawing / Cleaning background (and Smoothing etc.).
pub const FILTER_SIZE_MAX: usize = 15;

/// Maximum filter size for Mosaic, Faceted glass and Scatter:
/// `(width/5, height/5)` of the whole image.
pub fn filter_size_max_tiles(img_w: usize, img_h: usize) -> (usize, usize) {
    (img_w / 5, img_h / 5)
}

/// Column/row addressing of the sliding window, with the image edges
/// replicated.
///
/// Columns are clamped to the whole image, `[0, W-1]`, so the last image
/// column is read and results near an area's left edge do not depend on
/// where the area starts.
struct Window {
    w: isize,
    h: isize,
}

impl Window {
    fn new(src: &Image, _roi: Rect, _sx: usize) -> Self {
        Window {
            w: src.w as isize,
            h: src.h as isize,
        }
    }
    #[inline]
    fn col(&self, c: isize) -> usize {
        c.clamp(0, self.w - 1) as usize
    }
    /// Image row for wanted row `r`, clamped to the image.
    #[inline]
    fn row(&self, r: isize) -> usize {
        r.clamp(0, self.h - 1) as usize
    }
}

fn check(src: &Image, roi: Rect, sx: usize, sy: usize) -> bool {
    !(roi.is_empty() || src.w == 0 || src.h == 0 || sx == 0 || sy == 0)
}

/// Hand drawing (per channel).
///
/// For every pixel and channel: `mn`/`mx` = min/max over the `sx`×`sy`
/// window (columns `x - sx/2 ..`, rows `y - sy/2 ..`), `c` = center,
/// `half = mn >> 1`;
/// `out = 255` if `mx == half` (only for an all-zero window), else
/// `min(255, (c - half) * 255 / (mx - half))` (unsigned 16-bit, truncating).
pub fn hand_drawing(src: &Image, roi: Rect, sx: usize, sy: usize) -> Image {
    let mut out = src.clone();
    if !check(src, roi, sx, sy) {
        return out;
    }
    let win = Window::new(src, roi, sx);
    let (hx, hy) = ((sx / 2) as isize, (sy / 2) as isize);
    par_fill(&mut out, roi, |x, y| {
        let (x, y) = (roi.x + x, roi.y + y);
        {
            let (xi, yi) = (x as isize, y as isize);
            let mut mn = [255u16; 3];
            let mut mx = [0u16; 3];
            for k in 0..sy as isize {
                let r = win.row(yi - hy + k);
                for j in 0..sx as isize {
                    let p = src.get(win.col(xi - hx + j), r);
                    for ch in 0..3 {
                        mn[ch] = mn[ch].min(p[ch] as u16);
                        mx[ch] = mx[ch].max(p[ch] as u16);
                    }
                }
            }
            let c = src.get(win.col(xi), win.row(yi));
            let mut o: Rgb = [0; 3];
            for ch in 0..3 {
                let half = mn[ch] >> 1;
                o[ch] = if half == mx[ch] {
                    255
                } else {
                    let v = (c[ch] as u16 - half).wrapping_mul(255) / (mx[ch] - half);
                    v.min(255) as u8
                };
            }
            Some(o)
        }
    });
    out
}

/// Cleaning background (per channel): a sigma
/// filter. Averages the window pixels `v` with `c-40 < v < c+40` (`c` = the
/// center; the center itself always qualifies).
///
/// The sum is divided (truncating) by the count. It is kept wide enough not
/// to overflow for bright areas with large windows (15×15 of 200 stays 200).
pub fn cleaning_background(src: &Image, roi: Rect, sx: usize, sy: usize) -> Image {
    let mut out = src.clone();
    if !check(src, roi, sx, sy) {
        return out;
    }
    let win = Window::new(src, roi, sx);
    let (hx, hy) = ((sx / 2) as isize, (sy / 2) as isize);
    par_fill(&mut out, roi, |x, y| {
        let (x, y) = (roi.x + x, roi.y + y);
        {
            let (xi, yi) = (x as isize, y as isize);
            let c = src.get(win.col(xi), win.row(yi));
            let mut sum = [0i32; 3];
            let mut cnt = [0i32; 3];
            for k in 0..sy as isize {
                let r = win.row(yi - hy + k);
                for j in 0..sx as isize {
                    let p = src.get(win.col(xi - hx + j), r);
                    for ch in 0..3 {
                        let (v, cc) = (p[ch] as i32, c[ch] as i32);
                        if cc - 40 < v && cc + 40 > v {
                            sum[ch] += v;
                            cnt[ch] += 1;
                        }
                    }
                }
            }
            let mut o: Rgb = c;
            for ch in 0..3 {
                if cnt[ch] != 0 {
                    o[ch] = (sum[ch] / cnt[ch]) as u8;
                }
            }
            Some(o)
        }
    });
    out
}

/// Mosaic: every pixel copies one sample of
/// its tile. Tiles are anchored to absolute image coordinates:
/// horizontally `[X - X%sx, +sx)`, vertically tiles start where
/// `(y + sy/2) % sy == 0`; both sampled at `tile + (s-1)/2`, the center
/// (3×3 takes the middle pixel).
pub fn mosaic(src: &Image, roi: Rect, sx: usize, sy: usize) -> Image {
    let mut out = src.clone();
    if !check(src, roi, sx, sy) {
        return out;
    }
    let win = Window::new(src, roi, sx);
    let (sxi, syi) = (sx as isize, sy as isize);
    let hy = syi / 2;
    for y in roi.y..roi.y + roi.h {
        let yi = y as isize;
        // window row k = sy - 1 - (sy/2 + y) % sy
        let k = syi - 1 - (hy + yi) % syi;
        let r = win.row(yi - hy + k);
        for x in roi.x..roi.x + roi.w {
            let xi = x as isize;
            let c = xi - xi % sxi + (sxi - 1) / 2;
            out.set(x, y, src.get(win.col(c), r));
        }
    }
    out
}

/// UX-171: **Crystallize**, as Photoshop's. The picture becomes irregular
/// cells about `cell` pixels across, each the average color of its pixels.
/// Each grid square of side `cell` holds one seed at a hashed (so always the
/// same) place in it; a pixel belongs to the nearest seed of the 3×3 squares
/// around it. Cells are averaged over the whole picture and written in `roi`.
pub fn crystallize(src: &Image, roi: Rect, cell: usize) -> Image {
    let (w, h) = (src.w, src.h);
    let mut out = src.clone();
    if w == 0 || h == 0 || roi.w == 0 || roi.h == 0 {
        return out;
    }
    let c = cell.max(2) as f32;
    let gw = (w as f32 / c).ceil() as i64;
    let gh = (h as f32 / c).ceil() as i64;
    let seed = |i: i64, j: i64| -> (f32, f32) {
        let mut v = (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77);
        v ^= v >> 15;
        v = v.wrapping_mul(0x2C1B_3C6D);
        v ^= v >> 12;
        let (a, b) = ((v & 0xFFFF) as f32 / 65536.0, (v >> 16) as f32 / 65536.0);
        ((i as f32 + a) * c, (j as f32 + b) * c)
    };
    let owner = |x: usize, y: usize| -> usize {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let (ci, cj) = ((px / c) as i64, (py / c) as i64);
        let mut best = (f32::MAX, 0usize);
        for j in (cj - 1).max(0)..=(cj + 1).min(gh - 1) {
            for i in (ci - 1).max(0)..=(ci + 1).min(gw - 1) {
                let (sx, sy) = seed(i, j);
                let d = (sx - px).powi(2) + (sy - py).powi(2);
                if d < best.0 {
                    best = (d, (j * gw + i) as usize);
                }
            }
        }
        best.1
    };
    let mut owners = vec![0usize; w * h];
    par_each(&mut owners, |k, o| *o = owner(k % w, k / w));
    let mut sums = vec![[0u64; 4]; (gw * gh) as usize];
    for (k, &o) in owners.iter().enumerate() {
        let p = src.px[k];
        let s = &mut sums[o];
        s[0] += p[0] as u64;
        s[1] += p[1] as u64;
        s[2] += p[2] as u64;
        s[3] += 1;
    }
    par_fill(&mut out, roi, |x, y| {
        let s = sums[owners[(roi.y + y) * w + roi.x + x]];
        let n = s[3].max(1);
        Some(std::array::from_fn(|k| ((s[k] + n / 2) / n) as u8))
    });
    out
}

/// Faceted glass: same tile grid as
/// [`mosaic`], but each tile shows its neighborhood minified 2×: for tile
/// offsets `(tx, ty)` the source is `(tile_x + 2*tx - sx/2,
/// tile_y + 2*ty - sy/2)` (i.e. `X + X%sx - sx/2`, `y + (y+sy/2)%sy - sy/2`).
pub fn faceted_glass(src: &Image, roi: Rect, sx: usize, sy: usize) -> Image {
    let mut out = src.clone();
    if !check(src, roi, sx, sy) {
        return out;
    }
    let win = Window::new(src, roi, sx);
    let (sxi, syi) = (sx as isize, sy as isize);
    let (hx, hy) = (sxi / 2, syi / 2);
    for y in roi.y..roi.y + roi.h {
        let yi = y as isize;
        let k = (hy + yi) % syi;
        let r = win.row(yi - hy + k);
        for x in roi.x..roi.x + roi.w {
            let xi = x as isize;
            let c = xi - hx + xi % sxi;
            out.set(x, y, src.get(win.col(c), r));
        }
    }
    out
}

/// Scatter: each pixel takes a random pixel of
/// its `sx`×`sy` window: column `x - sx/2 + rand()%sx`, row
/// `y - sy/2 + rand()%sy`.
///
/// Randomness: before each channel of each image row `y`, `srand(y)`, so
/// all three channels pick the same pixel. Per pixel, left to right,
/// `rand()` is called 5 times: calls 1–3 are discarded, call 4 gives the
/// column and call 5 the row. `rng` is reseeded by this function (its final
/// state is the one after the last processed row).
pub fn scatter(src: &Image, roi: Rect, sx: usize, sy: usize, rng: &mut LcgRand) -> Image {
    let mut out = src.clone();
    if !check(src, roi, sx, sy) {
        return out;
    }
    let win = Window::new(src, roi, sx);
    let (sxi, syi) = (sx as i32, sy as i32);
    let (hx, hy) = ((sx / 2) as isize, (sy / 2) as isize);
    for y in roi.y..roi.y + roi.h {
        let yi = y as isize;
        let mut picks = Vec::with_capacity(roi.w);
        // The loop runs three times (once per channel), each preceded by
        // srand(y); the sequence is identical each time.
        for _ch in 0..3 {
            rng.srand(y as u16 as u32);
            picks.clear();
            for _ in 0..roi.w {
                rng.rand(); // t1 (compared with the limit, always below it)
                rng.rand(); // t2 (checked for < 0)
                rng.rand(); // t3 (compared with the limit again)
                let dx = rng.rand() % sxi; // t4
                let dy = rng.rand() % syi; // t5
                picks.push((dx as isize, dy as isize));
            }
        }
        for (i, x) in (roi.x..roi.x + roi.w).enumerate() {
            let (dx, dy) = picks[i];
            let p = src.get(win.col(x as isize - hx + dx), win.row(yi - hy + dy));
            out.set(x, y, p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                im.set(x, y, [(x * 7 + y) as u8, (y * 5) as u8, (x ^ y) as u8]);
            }
        }
        im
    }

    /// UX-171: crystallize gives flat cells of about the size asked (far
    /// fewer colors than pixels), the same every time, flat stays flat, and
    /// nothing outside the roi changes.
    #[test]
    fn crystallize_makes_flat_repeatable_cells() {
        let im = gradient(120, 90);
        let out = crystallize(&im, im.rect(), 15);
        let colors: std::collections::HashSet<[u8; 3]> = out.px.iter().copied().collect();
        // 8 x 6 seeds of 15 px: about 48 cells.
        assert!((30..=70).contains(&colors.len()), "{} cells", colors.len());
        assert_eq!(out, crystallize(&im, im.rect(), 15), "repeatable");
        let flat = Image::new(50, 40, [7, 80, 200]);
        assert_eq!(crystallize(&flat, flat.rect(), 10), flat);
        let roi = Rect {
            x: 0,
            y: 0,
            w: 60,
            h: 90,
        };
        let half = crystallize(&im, roi, 15);
        assert_eq!(half.get(100, 50), im.get(100, 50), "outside the roi kept");
        assert_eq!(
            half.get(10, 50),
            out.get(10, 50),
            "cells use the whole picture"
        );
    }

    #[test]
    fn mosaic_tiles_are_flat_and_anchored() {
        let im = gradient(40, 30);
        let out = mosaic(&im, im.rect(), 4, 4);
        // Horizontal tiles start at multiples of 4, vertical tiles at y ≡ 2 (mod 4).
        for y in 2..6 {
            for x in 4..8 {
                assert_eq!(out.get(x, y), im.get(5, 3)); // tile centers: 4+(4-1)/2, 2+4-2-1
            }
        }
        assert_ne!(out.get(8, 2), out.get(7, 2));
        assert_ne!(out.get(4, 6), out.get(4, 5));
    }

    #[test]
    fn faceted_glass_minifies() {
        let im = gradient(40, 30);
        let out = faceted_glass(&im, im.rect(), 4, 4);
        // x = 9: X%4 = 1 -> col 9 + 1 - 2 = 8; y = 7: (7+2)%4 = 1 -> row 7 - 2 + 1 = 6
        assert_eq!(out.get(9, 7), im.get(8, 6));
    }

    #[test]
    fn scatter_is_deterministic_and_local() {
        let im = gradient(20, 20);
        let mut r1 = LcgRand::default();
        let mut r2 = LcgRand::new(12345);
        let a = scatter(&im, im.rect(), 3, 3, &mut r1);
        let b = scatter(&im, im.rect(), 3, 3, &mut r2);
        assert_eq!(a, b); // reseeded per row: initial state is irrelevant
        // Row 5, pixel 0: srand(5), 5 calls.
        let mut r = LcgRand::new(5);
        for _ in 0..3 {
            r.rand();
        }
        let dx = (r.rand() % 3) as usize;
        let dy = (r.rand() % 3) as usize;
        let want = im.get((dx as isize - 1).max(0) as usize, 5 - 1 + dy);
        assert_eq!(a.get(0, 5), want);
    }

    #[test]
    fn hand_drawing_flat_is_white() {
        let im = Image::new(8, 8, [0, 100, 255]);
        let out = hand_drawing(&im, im.rect(), 3, 3);
        assert_eq!(out.get(4, 4), [255, 255, 255]);
        // Step edge: center 100 next to 200 -> (100-50)*255/(200-50) = 85
        let mut im = Image::new(8, 1, [100; 3]);
        for x in 4..8 {
            im.set(x, 0, [200; 3]);
        }
        let out = hand_drawing(&im, im.rect(), 3, 3);
        assert_eq!(out.get(3, 0), [85; 3]);
    }

    #[test]
    fn cleaning_background_sigma_and_overflow() {
        let mut im = Image::new(9, 1, [100; 3]);
        im.set(4, 0, [130; 3]);
        im.set(5, 0, [250; 3]);
        let out = cleaning_background(&im, im.rect(), 3, 1);
        assert_eq!(out.get(4, 0), [115; 3]); // (100+130)/2, 250 rejected
        // No 16-bit overflow (a wrapping sum would give 165 here).
        let im = Image::new(20, 20, [200; 3]);
        let out = cleaning_background(&im, im.rect(), 15, 15);
        assert_eq!(out.get(10, 10), [200; 3]);
    }

    #[test]
    fn right_column_is_read() {
        let mut im = Image::new(6, 1, [0; 3]);
        im.set(5, 0, [255; 3]);
        let out = cleaning_background(&im, im.rect(), 3, 3);
        assert_eq!(out.get(5, 0), [255; 3]);
        // Interior ROI that does not reach the border sees the true pixel.
        let mut im = Image::new(20, 1, [0; 3]);
        im.set(5, 0, [255; 3]);
        let out = cleaning_background(
            &im,
            Rect {
                x: 2,
                y: 0,
                w: 4,
                h: 1,
            },
            3,
            1,
        );
        assert_eq!(out.get(5, 0), [255; 3]);
    }

    #[test]
    fn roi_only() {
        let im = gradient(16, 16);
        let roi = Rect {
            x: 4,
            y: 4,
            w: 4,
            h: 4,
        };
        let out = mosaic(&im, roi, 3, 3);
        assert_eq!(out.get(0, 0), im.get(0, 0));
        assert_eq!(out.get(12, 12), im.get(12, 12));
    }
}
