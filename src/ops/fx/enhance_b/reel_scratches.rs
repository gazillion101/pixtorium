//! Enhancement → Remove reel scratches.
//!
//! Finds thin straight lines that run the length of a scanned film frame
//! (horizontal by default) and replaces them by linear interpolation
//! between the nearest clean rows above and below.
//!
//! ```text
//! buf   = roi, inverted (255 − v) for a positive, transposed if vertical
//! for each block of 64 columns (the last one may be narrower):
//!     prof[r] = mean over the block of trunc((R+G+B)/3)
//!     for each 7-row window j (rows j..j+6, center j+3):
//!         corr = Pearson(prof[j..j+7], [-1,-1,-1,6,-1,-1,-1])
//!         var  = population variance of the 7 values
//!         hit[j][blk] = corr >= 0.3 && var >= 0.5
//! keep[j][blk] = hit[j][blk] && (hit[j][blk-1] || hit[j][blk+1])
//!                (a lone block, when there is only one, stands on its own)
//! mark[j-1..=j+1][blk] for every kept hit           (widen one row each way)
//! for each marked (image row y = j+3, block):
//!     a = nearest unmarked row above, b = nearest unmarked row below
//!     p[y] = (p[a]·(b−y) + p[b]·(y−a)) / (b−a)     per channel, truncating
//! ```
//! "Negative" (the default) removes light lines, as dust and scratches on a
//! scanned negative show; off ("positive") removes dark lines. Vertical runs
//! the same on the transposed area. The correlation is computed in this
//! operation order: mean and variance multiply by 1/7, corr =
//! SK / sqrt(SSx · 42).
//!
//! Every block's means are computed afresh (no profile carries over from
//! the previous block).
//!
//! When the width is not a multiple of 64, the last `width % 64` columns
//! are a block of their own, with their own means and their own verdicts,
//! and that tail block is repaired too, so a scratch does not stay visible
//! at the right edge.
//!
//! A detection is kept when the block to its left or right in the same
//! window row also has one. With a single block there is no neighbor and a
//! detection stands on its own.
//!
//! Every detection is widened both ways, and row 3 is interpolated from the
//! clean row 2 like any other row.
//!
//! The filter works on 8-bit RGB and changes only the repaired pixels.

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::enhance_b::common::clip_roi;

/// Block width in columns.
const BLOCK: usize = 64;
/// Window length in rows.
const WIN: usize = 7;
/// A bright one-pixel line.
const TEMPLATE: [f64; WIN] = [-1.0, -1.0, -1.0, 6.0, -1.0, -1.0, -1.0];
/// Σk² of the template.
const TEMPLATE_SS: f64 = 42.0;
const MIN_CORR: f64 = 0.3;
const MIN_VAR: f64 = 0.5;

/// Smallest area, each way, the filter works on.
pub const MIN_SIZE: usize = 64;

/// The working buffer: the roi, inverted for a positive and transposed for
/// vertical lines, so scratches always run along its rows.
struct Buf {
    w: usize,
    h: usize,
    px: Vec<Rgb>,
}

/// Returns the number of blocks and which buffer rows of each block to
/// repair, as `marked[y * nb + blk]`.
fn detect(buf: &Buf) -> (usize, Vec<bool>) {
    let (w, h) = (buf.w, buf.h);
    let nb = w.div_ceil(BLOCK);
    // hit[j * nb + blk] for window j (center row j + 3), j in 0..h-7 (the
    // last window ends at row h-2).
    let windows = h - WIN;
    let mut hit = vec![false; windows * nb];
    let mut prof = vec![0f64; h];
    for blk in 0..nb {
        let x0 = blk * BLOCK;
        let x1 = (x0 + BLOCK).min(w);
        let n = (x1 - x0) as f64;
        for (r, p) in prof.iter_mut().enumerate() {
            let row = &buf.px[r * w + x0..r * w + x1];
            let sum: u32 = row
                .iter()
                .map(|c| (c[0] as u32 + c[1] as u32 + c[2] as u32) / 3)
                .sum();
            *p = sum as f64 / n;
        }
        for j in 0..windows {
            let (mut s, mut ss, mut sk) = (0.0, 0.0, 0.0);
            for (t, k) in TEMPLATE.iter().enumerate() {
                let x = prof[j + t];
                s += x;
                ss += x * x;
                sk += k * x;
            }
            let ssx = ss - s * s * (1.0 / WIN as f64);
            let corr = sk / (ssx * TEMPLATE_SS).sqrt();
            // NaN (flat window) compares false: no hit.
            hit[j * nb + blk] = corr >= MIN_CORR && ssx * (1.0 / WIN as f64) >= MIN_VAR;
        }
    }
    let mut marked = vec![false; h * nb];
    for j in 0..windows {
        for blk in 0..nb {
            let k = j * nb + blk;
            if !hit[k] {
                continue;
            }
            let left = blk > 0 && hit[k - 1];
            let right = blk + 1 < nb && hit[k + 1];
            if nb > 1 && !left && !right {
                continue;
            }
            let y = j + WIN / 2;
            for yy in y - 1..=y + 1 {
                marked[yy * nb + blk] = true;
            }
        }
    }
    (nb, marked)
}

/// Interpolates every marked row of every block from the nearest unmarked
/// rows above and below. Rows 0..=1 and h-3.. are never marked, so both
/// anchors always exist; they are unmarked, so working in place is exact.
fn repair(buf: &mut Buf, nb: usize, marked: &[bool]) {
    let (w, h) = (buf.w, buf.h);
    for blk in 0..nb {
        let x0 = blk * BLOCK;
        let x1 = (x0 + BLOCK).min(w);
        let is = |y: usize| marked[y * nb + blk];
        for y in 0..h {
            if !is(y) {
                continue;
            }
            let a = (0..y).rev().find(|&a| !is(a)).expect("clean row above");
            let b = (y + 1..h).find(|&b| !is(b)).expect("clean row below");
            let (up, down) = ((b - y) as u32, (y - a) as u32);
            for x in x0..x1 {
                let pa = buf.px[a * w + x];
                let pb = buf.px[b * w + x];
                let mut q = [0u8; 3];
                for c in 0..3 {
                    q[c] = ((pa[c] as u32 * up + pb[c] as u32 * down) / (up + down)) as u8;
                }
                buf.px[y * w + x] = q;
            }
        }
    }
}

/// Remove reel scratches inside `roi`. `negative`: the picture was scanned
/// from a negative, so the scratches are light (off: dark scratches on a
/// print or positive). `vertical`: the scratches run top to bottom.
/// Pixels outside `roi` are not read or changed.
pub fn reel_scratches(
    src: &Image,
    roi: Rect,
    negative: bool,
    vertical: bool,
) -> Result<Image, String> {
    let roi = clip_roi(src, roi);
    if roi.w < MIN_SIZE || roi.h < MIN_SIZE {
        return Err(crate::i18n::en_args(
            "Remove reel scratches needs an area at least {n} pixels each way.",
            &[("n", &MIN_SIZE)],
        ));
    }
    let inv = |c: Rgb| -> Rgb {
        if negative {
            c
        } else {
            [255 - c[0], 255 - c[1], 255 - c[2]]
        }
    };
    let (bw, bh) = if vertical {
        (roi.h, roi.w)
    } else {
        (roi.w, roi.h)
    };
    // Buffer (u, v) ↔ picture (roi.x + x, roi.y + y).
    let to_pic = |u: usize, v: usize| -> (usize, usize) {
        if vertical {
            (roi.x + v, roi.y + u)
        } else {
            (roi.x + u, roi.y + v)
        }
    };
    let mut px = Vec::with_capacity(bw * bh);
    for v in 0..bh {
        for u in 0..bw {
            let (x, y) = to_pic(u, v);
            px.push(inv(src.get(x, y)));
        }
    }
    let mut buf = Buf { w: bw, h: bh, px };
    let (nb, marked) = detect(&buf);
    repair(&mut buf, nb, &marked);

    let mut out = src.clone();
    for v in 0..bh {
        for blk in 0..nb {
            if !marked[v * nb + blk] {
                continue;
            }
            for u in blk * BLOCK..((blk + 1) * BLOCK).min(bw) {
                let (x, y) = to_pic(u, v);
                out.set(x, y, inv(buf.px[v * bw + u]));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic xorshift noise in `-amp..=amp`.
    struct Noise(u32);
    impl Noise {
        fn next(&mut self, amp: i32) -> i32 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.0 = x;
            (x % (2 * amp as u32 + 1)) as i32 - amp
        }
    }

    /// A photo-like picture: smooth gradients that rise steadily downward
    /// and rightward, with mild noise.
    fn photo(w: usize, h: usize) -> Image {
        let mut n = Noise(0x1234_5678);
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let (xf, yf) = (x as f64, y as f64);
                let base = [
                    40.0 + 0.5 * xf + 0.5 * yf,
                    60.0 + 0.8 * yf + 0.1 * xf,
                    30.0 + 0.4 * (xf + yf),
                ];
                let mut c = [0u8; 3];
                for i in 0..3 {
                    c[i] = (base[i] as i32 + n.next(2)).clamp(0, 255) as u8;
                }
                img.set(x, y, c);
            }
        }
        img
    }

    /// Draws horizontal lines `delta` levels off the picture on `rows`.
    fn draw_lines(img: &Image, rows: &[usize], delta: i32) -> Image {
        let mut out = img.clone();
        for &y in rows {
            for x in 0..img.w {
                let c = img.get(x, y);
                out.set(x, y, c.map(|v| (v as i32 + delta).clamp(0, 255) as u8));
            }
        }
        out
    }

    fn transpose(img: &Image) -> Image {
        let mut out = Image::new(img.h, img.w, [0; 3]);
        for y in 0..img.h {
            for x in 0..img.w {
                out.set(y, x, img.get(x, y));
            }
        }
        out
    }

    /// Mean absolute difference of row `y` between two pictures.
    fn row_diff(a: &Image, b: &Image, y: usize) -> f64 {
        let mut s = 0u64;
        for x in 0..a.w {
            for c in 0..3 {
                s += (a.get(x, y)[c] as i32 - b.get(x, y)[c] as i32).unsigned_abs() as u64;
            }
        }
        s as f64 / (3 * a.w) as f64
    }

    // 160 columns: two full blocks and a 32-column tail block.
    const W: usize = 160;
    const H: usize = 128;
    const LINES: [usize; 3] = [30, 70, 71];
    const LINES2: [usize; 1] = [100];

    fn lined(delta: i32) -> (Image, Image) {
        let clean = photo(W, H);
        let rows: Vec<usize> = LINES.iter().chain(&LINES2).copied().collect();
        (clean.clone(), draw_lines(&clean, &rows, delta))
    }

    fn near_line(y: usize) -> bool {
        LINES.iter().chain(&LINES2).any(|&l| y.abs_diff(l) <= 3)
    }

    fn check_repaired(clean: &Image, scratched: &Image, out: &Image) {
        for &y in LINES.iter().chain(&LINES2) {
            assert!(row_diff(scratched, clean, y) > 30.0, "line {y} was drawn");
            let d = row_diff(out, clean, y);
            assert!(d < 3.0, "row {y} is {d} levels off the clean picture");
        }
        for y in 0..out.h {
            if !near_line(y) {
                assert_eq!(out.row(y), scratched.row(y), "row {y} changed");
            }
        }
    }

    #[test]
    fn light_lines_on_a_negative_are_removed() {
        let (clean, scratched) = lined(70);
        let out = reel_scratches(&scratched, scratched.rect(), true, false).unwrap();
        check_repaired(&clean, &scratched, &out);
        // The tail block (columns 128..160) is repaired too.
        for x in 128..W {
            let (o, c) = (out.get(x, 30), clean.get(x, 30));
            assert!((0..3).all(|i| o[i].abs_diff(c[i]) < 10), "x {x}");
        }
    }

    #[test]
    fn dark_lines_on_a_positive_are_removed() {
        let (clean, scratched) = lined(-60);
        let out = reel_scratches(&scratched, scratched.rect(), false, false).unwrap();
        check_repaired(&clean, &scratched, &out);
        // A negative setting looks for light lines and leaves dark ones.
        let kept = reel_scratches(&scratched, scratched.rect(), true, false).unwrap();
        for &y in &LINES2 {
            assert!(row_diff(&kept, &clean, y) > 30.0);
        }
    }

    #[test]
    fn vertical_works_on_the_transpose() {
        let (_, scratched) = lined(70);
        let ts = transpose(&scratched);
        let out = reel_scratches(&ts, ts.rect(), true, true).unwrap();
        let horiz = reel_scratches(&scratched, scratched.rect(), true, false).unwrap();
        assert_eq!(out, transpose(&horiz));
        assert_ne!(out, ts);
    }

    #[test]
    fn a_clean_picture_is_unchanged() {
        let clean = photo(W, H);
        for negative in [true, false] {
            for vertical in [false, true] {
                let out = reel_scratches(&clean, clean.rect(), negative, vertical).unwrap();
                assert_eq!(out, clean, "negative {negative} vertical {vertical}");
            }
        }
    }

    #[test]
    fn an_area_under_64_pixels_is_refused() {
        let img = photo(W, H);
        for roi in [
            Rect {
                x: 0,
                y: 0,
                w: 63,
                h: 100,
            },
            Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 63,
            },
            Rect {
                x: 120,
                y: 0,
                w: 100,
                h: 100,
            }, // clipped to 40 wide
        ] {
            let e = reel_scratches(&img, roi, true, false).unwrap_err();
            assert_eq!(
                e,
                "Remove reel scratches needs an area at least 64 pixels each way."
            );
        }
        // Exactly 64 each way (a single block) works.
        let r = Rect {
            x: 0,
            y: 0,
            w: 64,
            h: 64,
        };
        assert!(reel_scratches(&img, r, true, false).is_ok());
    }

    #[test]
    fn a_single_block_detection_stands_alone() {
        let clean = photo(64, 80);
        let scratched = draw_lines(&clean, &[40], 70);
        let out = reel_scratches(&scratched, scratched.rect(), true, false).unwrap();
        assert!(row_diff(&out, &clean, 40) < 3.0);
    }

    #[test]
    fn nothing_outside_the_roi_changes() {
        let (clean, scratched) = lined(70);
        let roi = Rect {
            x: 20,
            y: 10,
            w: 100,
            h: 100,
        };
        let out = reel_scratches(&scratched, roi, true, false).unwrap();
        for y in 0..H {
            for x in 0..W {
                let inside = (20..120).contains(&x) && (10..110).contains(&y);
                if !inside {
                    assert_eq!(out.get(x, y), scratched.get(x, y), "({x}, {y})");
                }
            }
        }
        // Inside, the lines are gone (the roi's tail block is 36 columns).
        for &y in &[30usize, 70, 71, 100] {
            for x in 20..120 {
                let (o, c) = (out.get(x, y), clean.get(x, y));
                assert!((0..3).all(|i| o[i].abs_diff(c[i]) < 10), "({x}, {y})");
            }
        }
    }
}
