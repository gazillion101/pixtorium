//! Effects → Relief and Effects → Color relief.
//!
//! Both effects compute the same per-pixel "relief" level from a
//! least-squares gradient of the channel sum over a `cell_x` × `cell_y`
//! cross (the center row for the horizontal slope, the center column for
//! the vertical one), and map its magnitude through a logarithmic curve:
//!
//! ```text
//! S(x, y)  = R + G + B                         (0..=765)
//! gx       = Σ_{i=0}^{cx-1} (i - cx/2) · S(x + i - cx/2, y)
//! gy       = Σ_{j=0}^{cy-1} (j - cy/2) · S(x, y + j - cy/2)
//! a        = trunc(16·gx / Σ(i - cx/2)²),  b = trunc(16·gy / Σ(j - cy/2)²)
//! q        = a² + b² + 256
//! f        = (log10(25600/q + 1) - 1 + (contrast - 4)/16) · 128 + 128
//! v        = min(255, |trunc(f)|)
//! ```
//!
//! Relief writes `v` to all three channels (a gray image). Color relief
//! rescales the source color so that its largest channel becomes about
//! `v`: `out_c = min(255, (c·v + (m+1)/2 + v/2) / (m+1))` with
//! `m = max(R, G, B)` (integer division).
//!
//! Note that only the gradient *magnitude* matters, so the result is an
//! edge/texture map (flat areas bright, edges dark), not a directional
//! emboss. See `specs/painterly.md`.

use crate::core::{Image, Rect};
use crate::ops::develop::color::par_fill;

/// Contrast range, 0..=32.
pub const CONTRAST_MAX: i32 = 32;
/// Smallest cell size accepted.
pub const CELL_MIN: usize = 3;
/// Largest cell size accepted (the cost per pixel is `cell_x + cell_y`).
pub const CELL_MAX: usize = 1001;

/// Parameters of Effects → Relief.
#[derive(Clone, Debug, PartialEq)]
pub struct ReliefParams {
    /// "Contrast", 0..=32,
    /// default 16. Shifts the curve by `(contrast - 4)/16 · 128` levels.
    pub contrast: i32,
    /// "CellX": horizontal size of the gradient window, odd, ≥ 3, default 3.
    pub cell_x: usize,
    /// "CellY": vertical size of the gradient window, odd, ≥ 3, default 3.
    pub cell_y: usize,
}

impl Default for ReliefParams {
    fn default() -> Self {
        ReliefParams {
            contrast: 16,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

/// Parameters of Effects → Color relief. Identical to [`ReliefParams`]; the
/// two commands share their settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorReliefParams {
    /// See [`ReliefParams::contrast`]. 0..=32, default 16.
    pub contrast: i32,
    /// See [`ReliefParams::cell_x`]. Odd, ≥ 3, default 3.
    pub cell_x: usize,
    /// See [`ReliefParams::cell_y`]. Odd, ≥ 3, default 3.
    pub cell_y: usize,
}

impl Default for ColorReliefParams {
    fn default() -> Self {
        ColorReliefParams {
            contrast: 16,
            cell_x: 3,
            cell_y: 3,
        }
    }
}

/// Normalization of a cell size: at least 3, then forced odd with
/// `n/2*2 + 1` (so 4 → 5). Values coming from scripts are normalized too
/// (an even size would give an off-center window, 1 a division by zero),
/// and capped at [`CELL_MAX`].
fn norm_cell(n: usize) -> usize {
    let n = n.clamp(CELL_MIN, CELL_MAX);
    n / 2 * 2 + 1
}

struct Kernel {
    contrast: i32,
    cx: usize,
    cy: usize,
    hx: isize,
    hy: isize,
    sx2: i64,
    sy2: i64,
}

impl Kernel {
    fn new(contrast: i32, cell_x: usize, cell_y: usize) -> Self {
        let cx = norm_cell(cell_x);
        let cy = norm_cell(cell_y);
        let hx = (cx / 2) as isize;
        let hy = (cy / 2) as isize;
        let sx2: i64 = (0..cx as isize).map(|i| ((i - hx) * (i - hx)) as i64).sum();
        let sy2: i64 = (0..cy as isize).map(|j| ((j - hy) * (j - hy)) as i64).sum();
        Kernel {
            contrast: contrast.clamp(0, CONTRAST_MAX),
            cx,
            cy,
            hx,
            hy,
            sx2,
            sy2,
        }
    }

    /// Relief level `v` (0..=255) of image pixel (x, y).
    fn level(&self, src: &Image, x: usize, y: usize) -> u8 {
        let (x, y) = (x as isize, y as isize);
        // Channel sum R + G + B (3·gray for a gray picture).
        let s = |xx: isize, yy: isize| -> i64 {
            let p = src.get_clamped(xx, yy);
            p[0] as i64 + p[1] as i64 + p[2] as i64
        };
        let mut gx: i64 = 0;
        for i in 0..self.cx as isize {
            let d = i - self.hx;
            gx += d as i64 * s(x + d, y);
        }
        let mut gy: i64 = 0;
        for j in 0..self.cy as isize {
            let d = j - self.hy;
            gy += d as i64 * s(x, y + d);
        }
        // Integer divisions truncate toward zero.
        let a = gx * 16 / self.sx2;
        let b = gy * 16 / self.sy2;
        // 64-bit, so big cells cannot overflow.
        let q = (a * a + b * b + 256) as f64;
        let f = ((25600.0 / q + 1.0).log10() - 1.0 + (self.contrast - 4) as f64 * 0.0625) * 128.0
            + 128.0;
        // Truncate; then abs and clamp to 255.
        let t = (f.trunc() as i64).abs();
        t.min(255) as u8
    }
}

fn clip_roi(src: &Image, roi: Rect) -> Option<(usize, usize, usize, usize)> {
    if src.w == 0 || src.h == 0 || roi.is_empty() {
        return None;
    }
    let x0 = roi.x.min(src.w);
    let y0 = roi.y.min(src.h);
    let x1 = roi.x.saturating_add(roi.w).min(src.w);
    let y1 = roi.y.saturating_add(roi.h).min(src.h);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    Some((x0, y0, x1, y1))
}

/// Effects → Relief. Gray edge/texture relief of the area.
///
/// Edges: all taps are clamped to the image (reading outside the ROI where
/// available); skipping taps outside the area would, since the weights are
/// signed, fake a strong slope along the image/area border.
pub fn relief(src: &Image, roi: Rect, params: &ReliefParams) -> Image {
    let mut out = src.clone();
    let Some((x0, y0, x1, y1)) = clip_roi(src, roi) else {
        return out;
    };
    let k = Kernel::new(params.contrast, params.cell_x, params.cell_y);
    par_fill(
        &mut out,
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        },
        |x, y| {
            let v = k.level(src, x0 + x, y0 + y);
            Some([v, v, v])
        },
    );
    out
}

/// Effects → Color relief. Like [`relief`], but each pixel keeps its hue:
/// channels are scaled by `v / (max + 1)` with rounding terms
/// `(max+1)/2 + v/2`, clamped to 255. A black pixel becomes `v/2` gray.
pub fn color_relief(src: &Image, roi: Rect, params: &ColorReliefParams) -> Image {
    let mut out = src.clone();
    let Some((x0, y0, x1, y1)) = clip_roi(src, roi) else {
        return out;
    };
    let k = Kernel::new(params.contrast, params.cell_x, params.cell_y);
    par_fill(
        &mut out,
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        },
        |x, y| {
            let (x, y) = (x0 + x, y0 + y);
            let v = k.level(src, x, y) as u32;
            let p = src.get(x, y);
            let d = p.iter().copied().max().unwrap_or(0) as u32 + 1;
            let bias = d / 2 + v / 2;
            let c = |c: u8| ((c as u32 * v + bias) / d).min(255) as u8;
            Some([c(p[0]), c(p[1]), c(p[2])])
        },
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                img.set(
                    x,
                    y,
                    [
                        (x * 255 / w.max(1)) as u8,
                        (y * 255 / h.max(1)) as u8,
                        ((x * 7 + y * 13) % 256) as u8,
                    ],
                );
            }
        }
        img
    }

    fn full(img: &Image) -> Rect {
        img.rect()
    }

    #[test]
    fn defaults() {
        let p = ReliefParams::default();
        assert_eq!((p.contrast, p.cell_x, p.cell_y), (16, 3, 3));
        let p = ColorReliefParams::default();
        assert_eq!((p.contrast, p.cell_x, p.cell_y), (16, 3, 3));
    }

    #[test]
    fn cell_normalization() {
        assert_eq!(norm_cell(0), 3);
        assert_eq!(norm_cell(1), 3);
        assert_eq!(norm_cell(3), 3);
        assert_eq!(norm_cell(4), 5);
        assert_eq!(norm_cell(7), 7);
        assert_eq!(norm_cell(usize::MAX), CELL_MAX);
    }

    #[test]
    fn flat_known_values() {
        // q = 256 → log10(101) - 1 = 0.00432…; f = (0.00432 + (c-4)/16)·128 + 128.
        let img = Image::new(5, 5, [100, 100, 100]);
        let p = |c| ReliefParams {
            contrast: c,
            ..Default::default()
        };
        assert_eq!(relief(&img, full(&img), &p(0)).get(2, 2), [224, 224, 224]);
        assert_eq!(relief(&img, full(&img), &p(3)).get(2, 2), [248, 248, 248]);
        assert_eq!(relief(&img, full(&img), &p(16)).get(2, 2), [255, 255, 255]);
        // Color relief of gray 100 at contrast 0: (100·224 + 50 + 112) / 101 = 223.
        let cp = ColorReliefParams {
            contrast: 0,
            ..Default::default()
        };
        assert_eq!(
            color_relief(&img, full(&img), &cp).get(2, 2),
            [223, 223, 223]
        );
        // Black: (0 + 0 + 112) / 1 = 112.
        let black = Image::new(3, 3, [0, 0, 0]);
        assert_eq!(
            color_relief(&black, full(&black), &cp).get(1, 1),
            [112, 112, 112]
        );
    }

    #[test]
    fn step_edge_known_value() {
        // Vertical step 0 | 255. Left of the edge: gx = 765, a = 6120,
        // q = 6120² + 256; f = (log10(1.000683) - 1 - 0.25)·128 + 128 = -31.96
        // → trunc -31 → |…| = 31.
        let mut img = Image::new(6, 3, [0, 0, 0]);
        for y in 0..3 {
            for x in 3..6 {
                img.set(x, y, [255, 255, 255]);
            }
        }
        let p = ReliefParams {
            contrast: 0,
            ..Default::default()
        };
        let out = relief(&img, full(&img), &p);
        assert_eq!(out.get(2, 1), [31, 31, 31]);
        assert_eq!(out.get(3, 1), [31, 31, 31]);
        assert_eq!(out.get(0, 1), [224, 224, 224]);
    }

    #[test]
    fn deterministic() {
        let img = gradient(17, 11);
        let p = ReliefParams::default();
        assert_eq!(relief(&img, full(&img), &p), relief(&img, full(&img), &p));
        let cp = ColorReliefParams::default();
        assert_eq!(
            color_relief(&img, full(&img), &cp),
            color_relief(&img, full(&img), &cp)
        );
    }

    #[test]
    fn outside_roi_untouched() {
        let img = gradient(20, 15);
        let roi = Rect {
            x: 4,
            y: 3,
            w: 7,
            h: 6,
        };
        let a = relief(&img, roi, &ReliefParams::default());
        let b = color_relief(&img, roi, &ColorReliefParams::default());
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(a.get(x, y), img.get(x, y));
                    assert_eq!(b.get(x, y), img.get(x, y));
                }
            }
        }
    }

    #[test]
    fn tiny_and_edge_rois() {
        for (w, h) in [(1, 1), (1, 7), (7, 1), (2, 2)] {
            let img = gradient(w, h);
            let big = ReliefParams {
                contrast: 1000,
                cell_x: 99,
                cell_y: 4,
            };
            let _ = relief(&img, full(&img), &big);
            let _ = relief(&img, full(&img), &ReliefParams::default());
            let _ = color_relief(&img, full(&img), &ColorReliefParams::default());
        }
        let img = gradient(10, 10);
        let edge = Rect {
            x: 8,
            y: 8,
            w: 50,
            h: 50,
        };
        let _ = relief(&img, edge, &ReliefParams::default());
        let _ = color_relief(&img, edge, &ColorReliefParams::default());
        let empty = Image::new(0, 0, [0, 0, 0]);
        let _ = relief(&empty, edge, &ReliefParams::default());
    }

    #[test]
    fn plausible_on_gradient() {
        // Gentle ramp (1 level per pixel) plus a sharp vertical edge.
        let mut img = Image::new(32, 32, [0, 0, 0]);
        for y in 0..32 {
            for x in 0..32 {
                let v = (x + if x >= 16 { 150 } else { 0 }) as u8;
                img.set(x, y, [v, v / 2, 40]);
            }
        }
        let p = ReliefParams {
            contrast: 4,
            ..Default::default()
        };
        let out = relief(&img, full(&img), &p);
        // Gray output, not constant, flat-ish gradient areas bright.
        assert!(out.px.iter().all(|c| c[0] == c[1] && c[1] == c[2]));
        let min = out.px.iter().map(|c| c[0]).min().unwrap();
        let max = out.px.iter().map(|c| c[0]).max().unwrap();
        assert!(max > min);
        assert!(max >= 200);
        assert!(out.get(15, 10)[0] < 100); // the edge is dark
        let c = color_relief(&img, full(&img), &ColorReliefParams::default());
        assert_ne!(c, img);
    }
}
