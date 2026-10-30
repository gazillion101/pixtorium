//! Edit → Processing neighborhood filters (Smoothing, Sharpening, Heavy
//! sharpening, Spot removing, Minimum, Maximum, Contour outlining, Emboss)
//! plus the two hidden command IDs 127 and 250 that share their dispatcher.
//!
//! All of them run inside one row-streaming framework. The details that
//! matter for exact results:
//!
//! * For output pixel `(x, y)` the window is the `fx × fy` block of columns
//!   `x - fx/2 ..= x - fx/2 + fx - 1` and rows `y - fy/2 ..= y - fy/2 + fy - 1`
//!   (for even sizes the window extends one more pixel up/left than
//!   down/right).
//! * Borders use edge replication: rows are clamped to `[0, H-1]` and
//!   columns to `[0, W-1]`.
//! * Every op works per channel on the stored bytes; that only matters for
//!   Emboss, whose per-channel offset is the system color.
//! * The integer arithmetic (truncation versus floor) is exact, as
//!   documented for each op.

use crate::core::{Image, Rect, Rgb};
use crate::ops::develop::color::{par_each, par_fill};
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

/// "Filter size" dialog. The dialog always opens at 3×3. Both scroll bars range
/// from 2 to 15, so `FilterSize::MIN` and `FilterSize::MAX` give the UI its
/// limits. (Mosaic, Faceted glass and Scatter use `W/5`, `H/5` as the
/// maximum; those ops live elsewhere.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterSize {
    /// Horizontal size `N` (columns).
    pub w: usize,
    /// Vertical size `M` (rows).
    pub h: usize,
}

impl FilterSize {
    pub const MIN: usize = 2;
    pub const MAX: usize = 15;
    pub const fn new(w: usize, h: usize) -> Self {
        FilterSize { w, h }
    }
}

impl Default for FilterSize {
    /// The size resets to 3×3 every time the dialog opens.
    fn default() -> Self {
        FilterSize { w: 3, h: 3 }
    }
}

/// Default system color used by Emboss when the settings have no color:
/// RED=0, GREEN=0, BLUE=255.
pub const DEFAULT_SYSTEM_COLOR: Rgb = [0, 0, 255];

// ---------------------------------------------------------------------------
// Framework (row loop)
// ---------------------------------------------------------------------------

fn clip_roi(src: &Image, roi: Rect) -> Rect {
    let x = roi.x.min(src.w);
    let y = roi.y.min(src.h);
    Rect {
        x,
        y,
        w: roi.w.min(src.w - x),
        h: roi.h.min(src.h - y),
    }
}

/// Runs `kernel` once per ROI row. The kernel gets `fy` window rows, each a
/// gathered buffer of `roi.w + fx` pixels where buffer index `i` holds
/// source column `clamp(roi.x - fx/2 + i, 0, W-1)`.
/// The kernel writes `roi.w` output pixels. Output pixel `j` corresponds to
/// `x = roi.x + j`, and its window is buffer indices `j .. j+fx`.
fn run_rows<K>(src: &Image, roi: Rect, fx: usize, fy: usize, kernel: K) -> Image
where
    K: Fn(&[Vec<Rgb>], &mut [Rgb]) + Sync,
{
    let mut out = src.clone();
    let roi = clip_roi(src, roi);
    if roi.is_empty() {
        return out;
    }
    let (fx, fy) = (fx.max(1), fy.max(1));
    let half_x = (fx / 2) as isize;
    let half_y = (fy / 2) as isize;
    // Edge replication; the last column is read like any other.
    let xmax = src.w.saturating_sub(1) as isize;
    let ymax = src.h as isize - 1;
    let xs: Vec<usize> = (0..roi.w + fx)
        .map(|i| (roi.x as isize - half_x + i as isize).clamp(0, xmax) as usize)
        .collect();

    // Rows in parallel on the desktop; the browser has one thread.
    #[cfg(not(target_arch = "wasm32"))]
    let rows_iter = (0..roi.h).into_par_iter();
    #[cfg(target_arch = "wasm32")]
    let rows_iter = 0..roi.h;
    let rows: Vec<Vec<Rgb>> = rows_iter
        .map(|dy| {
            let y = (roi.y + dy) as isize;
            let bufs: Vec<Vec<Rgb>> = (0..fy)
                .map(|r| {
                    let sy = (y - half_y + r as isize).clamp(0, ymax) as usize;
                    let row = src.row(sy);
                    xs.iter().map(|&x| row[x]).collect()
                })
                .collect();
            let mut o = vec![[0u8; 3]; roi.w];
            kernel(&bufs, &mut o);
            o
        })
        .collect();

    for (dy, r) in rows.into_iter().enumerate() {
        out.row_mut(roi.y + dy)[roi.x..roi.x + roi.w].copy_from_slice(&r);
    }
    out
}

/// Per-channel sums of the window columns, used by the box-filter style ops.
#[inline]
fn column_sum(rows: &[Vec<Rgb>], i: usize, c: usize) -> i32 {
    rows.iter().map(|r| r[i][c] as i32).sum()
}

// ---------------------------------------------------------------------------
// Smoothing (107) and hidden 250
// ---------------------------------------------------------------------------

/// UX-173: **Dust & scratches**, as Photoshop's. In `roi`, each channel
/// becomes the median of the (2r+1)² square around it (edges repeat), but
/// only where it differs from that median by more than `threshold`. The
/// median slides along each row with a histogram (Huang), 4r+2 updates a
/// pixel, rows in parallel.
pub fn dust_and_scratches(src: &Image, roi: Rect, radius: usize, threshold: u8) -> Image {
    let (w, h) = (src.w, src.h);
    if w == 0 || h == 0 || roi.w == 0 || roi.h == 0 || radius == 0 {
        return src.clone();
    }
    let r = radius as i64;
    let n = ((2 * r + 1) * (2 * r + 1)) as u32;
    let half = n / 2;
    let at = |x: i64, y: i64, c: usize| -> u8 {
        src.px[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize][c]
    };
    let row = |y: usize| -> Vec<Rgb> {
        let y = y as i64;
        let mut out: Vec<Rgb> =
            src.px[y as usize * w + roi.x..y as usize * w + roi.x + roi.w].to_vec();
        for c in 0..3 {
            let mut hist = [0u32; 256];
            let x0 = roi.x as i64;
            for dy in -r..=r {
                for dx in -r..=r {
                    hist[at(x0 + dx, y + dy, c) as usize] += 1;
                }
            }
            // The median m and how many values lie below it.
            let (mut m, mut below) = (0usize, 0u32);
            while below + hist[m] <= half {
                below += hist[m];
                m += 1;
            }
            for (i, o) in out.iter_mut().enumerate() {
                let x = x0 + i as i64;
                if i > 0 {
                    for dy in -r..=r {
                        let gone = at(x - r - 1, y + dy, c) as usize;
                        let new = at(x + r, y + dy, c) as usize;
                        hist[gone] -= 1;
                        hist[new] += 1;
                        below = below + (new < m) as u32 - (gone < m) as u32;
                    }
                    while below > half {
                        m -= 1;
                        below -= hist[m];
                    }
                    while below + hist[m] <= half {
                        below += hist[m];
                        m += 1;
                    }
                }
                let v = o[c];
                if (v as i32 - m as i32).unsigned_abs() > threshold as u32 {
                    o[c] = m as u8;
                }
            }
        }
        out
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<Rgb>> = (roi.y..roi.y + roi.h).into_par_iter().map(row).collect();
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<Rgb>> = (roi.y..roi.y + roi.h).map(row).collect();
    let mut out = src.clone();
    for (k, r) in rows.into_iter().enumerate() {
        let y = roi.y + k;
        out.px[y * w + roi.x..y * w + roi.x + roi.w].copy_from_slice(&r);
    }
    out
}

/// Runs `f(row index, row)` over the `w`-wide rows of `buf`, in parallel where
/// there are threads.
fn par_rows(buf: &mut [f32], w: usize, f: impl Fn(usize, &mut [f32]) + Sync + Send) {
    #[cfg(not(target_arch = "wasm32"))]
    buf.par_chunks_mut(w.max(1))
        .enumerate()
        .for_each(|(y, row)| f(y, row));
    #[cfg(target_arch = "wasm32")]
    buf.chunks_mut(w.max(1))
        .enumerate()
        .for_each(|(y, row)| f(y, row));
}

/// Gaussian blur with standard deviation `sigma` pixels, inside `roi` (the
/// picture around it is read; edges repeat). An exact separable kernel up
/// to sigma 6; beyond, three box blurs of matched widths (Kovesi 2010),
/// which stay fast at any size.
pub fn gaussian_blur(src: &Image, roi: Rect, sigma: f32) -> Image {
    let sigma = sigma.clamp(0.1, 500.0);
    let (w, h) = (src.w, src.h);
    let mut out = src.clone();
    if w == 0 || h == 0 || roi.w == 0 || roi.h == 0 {
        return out;
    }
    let mut planes: Vec<Vec<f32>> = vec![vec![0f32; w * h]; 3];
    for (c, plane) in planes.iter_mut().enumerate() {
        par_each(plane, |i, v| *v = src.px[i][c] as f32);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let each = planes.par_iter();
    #[cfg(target_arch = "wasm32")]
    let each = planes.iter();
    let blurred: Vec<Vec<f32>> = each
        .map(|p: &Vec<f32>| {
            if sigma <= 6.0 {
                let r = (3.0 * sigma).ceil() as i64;
                let k: Vec<f32> = (-r..=r)
                    .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
                    .collect();
                let sum: f32 = k.iter().sum();
                let k: Vec<f32> = k.iter().map(|v| v / sum).collect();
                // Each output row is worked out alone (in parallel where
                // there are threads); taps are summed in the same order
                // everywhere, so a pixel's value does not depend on the path.
                let pass = |p: &[f32], horizontal: bool| -> Vec<f32> {
                    let mut o = vec![0f32; p.len()];
                    par_rows(&mut o, w, |y, row| {
                        if horizontal {
                            let src = &p[y * w..(y + 1) * w];
                            for (x, out) in row.iter_mut().enumerate() {
                                let mut acc = 0.0;
                                if x as i64 >= r && (x as i64) + r < w as i64 {
                                    let win = &src[x - r as usize..=x + r as usize];
                                    for (kv, v) in k.iter().zip(win) {
                                        acc += kv * v;
                                    }
                                } else {
                                    for (j, kv) in k.iter().enumerate() {
                                        let sx = (x as i64 + j as i64 - r).clamp(0, w as i64 - 1);
                                        acc += kv * src[sx as usize];
                                    }
                                }
                                *out = acc;
                            }
                        } else {
                            for (j, kv) in k.iter().enumerate() {
                                let sy = (y as i64 + j as i64 - r).clamp(0, h as i64 - 1) as usize;
                                let src = &p[sy * w..(sy + 1) * w];
                                for (out, v) in row.iter_mut().zip(src) {
                                    *out += kv * v;
                                }
                            }
                        }
                    });
                    o
                };
                pass(&pass(p, true), false)
            } else {
                // Three boxes whose variances add up to sigma².
                let n = 3.0f32;
                let wl = ((12.0 * sigma * sigma / n + 1.0).sqrt()).floor() as i64;
                let wl = if wl % 2 == 0 { wl - 1 } else { wl };
                let wu = wl + 2;
                let m =
                    ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n)
                        / (-4.0 * wl as f32 - 4.0))
                        .round() as i64;
                let mut q = p.clone();
                for i in 0..3 {
                    let width = if i < m { wl } else { wu };
                    let r = ((width - 1) / 2).max(0) as usize;
                    q = crate::ops::develop::guided::box_mean(&q, w, h, r);
                }
                q
            }
        })
        .collect();
    par_fill(&mut out, roi, |x, y| {
        let i = (roi.y + y) * w + roi.x + x;
        Some(std::array::from_fn(|c| {
            blurred[c][i].round().clamp(0.0, 255.0) as u8
        }))
    });
    out
}

/// UX-170: **Motion blur**, as Photoshop's. Every pixel of `roi` becomes the
/// average of the picture along a line `distance` pixels long through it,
/// at `angle` degrees counter-clockwise from horizontal (edges repeat).
/// The line is a box of `a` samples convolved with a comb of `m` copies
/// spaced `a` samples apart (a·m samples, spacing distance/(a·m)), so a
/// pixel costs about 2√distance bilinear samples at any length.
pub fn motion_blur(src: &Image, roi: Rect, angle: f32, distance: u32) -> Image {
    let (w, h) = (src.w, src.h);
    if distance <= 1 || w == 0 || h == 0 || roi.w == 0 || roi.h == 0 {
        return src.clone();
    }
    let d = distance as f32;
    let a = (d.sqrt().round() as usize).max(1);
    let m = (d / a as f32).ceil() as usize;
    let t = d / (a * m) as f32;
    let (s, c) = angle.to_radians().sin_cos();
    let dir = (c, -s);
    let mut planes: Vec<[f32; 3]> = src
        .px
        .iter()
        .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
        .collect();
    // Two passes: `n` samples spaced `step` pixels, centered on the pixel.
    for (n, step) in [(a, t), (m, a as f32 * t)] {
        if n <= 1 {
            continue;
        }
        let from = &planes;
        let sample = |x: f32, y: f32| -> [f32; 3] {
            let x = x.clamp(0.0, (w - 1) as f32);
            let y = y.clamp(0.0, (h - 1) as f32);
            let (x0, y0) = (x.floor() as usize, y.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let at = |xx: usize, yy: usize| from[yy * w + xx];
            let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
            std::array::from_fn(|k| {
                let top = p00[k] + (p10[k] - p00[k]) * fx;
                let bottom = p01[k] + (p11[k] - p01[k]) * fx;
                top + (bottom - top) * fy
            })
        };
        let half = (n - 1) as f32 / 2.0;
        let row = |y: usize| -> Vec<[f32; 3]> {
            (0..w)
                .map(|x| {
                    let mut acc = [0f32; 3];
                    for i in 0..n {
                        let o = (i as f32 - half) * step;
                        let p = sample(x as f32 + o * dir.0, y as f32 + o * dir.1);
                        for k in 0..3 {
                            acc[k] += p[k];
                        }
                    }
                    acc.map(|v| v / n as f32)
                })
                .collect()
        };
        #[cfg(not(target_arch = "wasm32"))]
        let rows: Vec<Vec<[f32; 3]>> = (0..h).into_par_iter().map(row).collect();
        #[cfg(target_arch = "wasm32")]
        let rows: Vec<Vec<[f32; 3]>> = (0..h).map(row).collect();
        planes = rows.into_iter().flatten().collect();
    }
    let mut out = src.clone();
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let i = y * w + x;
            out.px[i] = planes[i].map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

/// **Smoothing** (command 107). Box mean over an `N×M` window with edge
/// replication, computed as `sum / (N*M)` with truncating integer division,
/// from running column sums (which cannot overflow 16 bits for sizes up to
/// 15). Shows the Filter size dialog (default 3×3, range 2..=15).
pub fn smoothing(src: &Image, roi: Rect, size: FilterSize) -> Image {
    let (fx, fy) = (size.w.max(1), size.h.max(1));
    let area = (fx * fy) as i32;
    run_rows(src, roi, fx, fy, |rows, out| {
        let colsum: Vec<[i32; 3]> = (0..rows[0].len())
            .map(|i| [0, 1, 2].map(|c| column_sum(rows, i, c)))
            .collect();
        // Running window sum across the row.
        let mut acc = [0i32; 3];
        for i in 0..fx {
            for c in 0..3 {
                acc[c] += colsum[i][c];
            }
        }
        for (j, o) in out.iter_mut().enumerate() {
            if j > 0 {
                for c in 0..3 {
                    acc[c] += colsum[j + fx - 1][c] - colsum[j - 1][c];
                }
            }
            *o = [0, 1, 2].map(|c| (acc[c] / area) as u8);
        }
    })
}

/// **Hidden command 250** (no menu entry). Smoothing with the fixed default
/// size 3×3; no dialog is shown.
pub fn smoothing_3x3(src: &Image, roi: Rect) -> Image {
    smoothing(src, roi, FilterSize::new(3, 3))
}

// ---------------------------------------------------------------------------
// Sharpening (122) / Heavy sharpening (123)
// ---------------------------------------------------------------------------

/// **Sharpening** (command 122). Fixed 3×3, with no dialog.
/// With `S` the 3×3 sum (center included) and `c` the center:
/// `out = clamp((17*c - S) / 8, 0, 255)`, with 32-bit division truncating
/// toward zero. A strong negative overshoot (the dark side of an edge) is
/// clamped to 0, so it stays dark.
pub fn sharpening(src: &Image, roi: Rect) -> Image {
    run_rows(src, roi, 3, 3, |rows, out| {
        for (j, o) in out.iter_mut().enumerate() {
            *o = [0, 1, 2].map(|c| {
                let s: i32 = (j..j + 3).map(|i| column_sum(rows, i, c)).sum();
                let ctr = rows[1][j + 1][c] as i32;
                ((17 * ctr - s) / 8).clamp(0, 255) as u8
            });
        }
    })
}

/// **Heavy sharpening** (command 123). Fixed 3×3, with no dialog.
/// `out = clamp((35*c - 3*S) >> 3, 0, 255)`, where the shift is an
/// arithmetic 32-bit shift (floor). As with Sharpening, negative results
/// are clamped to 0.
pub fn heavy_sharpening(src: &Image, roi: Rect) -> Image {
    run_rows(src, roi, 3, 3, |rows, out| {
        for (j, o) in out.iter_mut().enumerate() {
            *o = [0, 1, 2].map(|c| {
                let s: i32 = (j..j + 3).map(|i| column_sum(rows, i, c)).sum();
                let ctr = rows[1][j + 1][c] as i32;
                ((35 * ctr - 3 * s) >> 3).clamp(0, 255) as u8
            });
        }
    })
}

// ---------------------------------------------------------------------------
// Spot removing (124), Minimum (125), Maximum (126)
// ---------------------------------------------------------------------------

/// **Spot removing** (command 124). Median over the `N×M`
/// window, per channel, with a sliding 256-bin histogram: the smallest `v`
/// with `count(<= v) >= (N*M+1)/2` (the lower median for even counts).
/// Shows the Filter size dialog. For odd sizes this is the true median
/// (the 5th of 9 for 3×3).
///
/// The dialog never allows a 1×1 window, but the function accepts one; the
/// pixel is then returned unchanged.
pub fn spot_removing(src: &Image, roi: Rect, size: FilterSize) -> Image {
    let (fx, fy) = (size.w.max(1), size.h.max(1));
    let half = (fx * fy).div_ceil(2);
    if half == 0 {
        return src.clone();
    }
    run_rows(src, roi, fx, fy, |rows, out| {
        for c in 0..3 {
            let mut hist = [0u16; 256];
            for r in rows {
                for px in &r[0..fx] {
                    hist[px[c] as usize] += 1;
                }
            }
            for (j, o) in out.iter_mut().enumerate() {
                if j > 0 {
                    for r in rows {
                        hist[r[j - 1][c] as usize] -= 1;
                        hist[r[j + fx - 1][c] as usize] += 1;
                    }
                }
                let mut cum = 0usize;
                let mut v = 0usize;
                while v < 256 {
                    cum += hist[v] as usize;
                    if cum >= half {
                        break;
                    }
                    v += 1;
                }
                o[c] = v.min(255) as u8;
            }
        }
    })
}

/// Separable min/max over the window. This is equivalent to a brute-force
/// double loop over the window.
fn rank_extreme(src: &Image, roi: Rect, size: FilterSize, take_max: bool) -> Image {
    let (fx, fy) = (size.w.max(1), size.h.max(1));
    run_rows(src, roi, fx, fy, move |rows, out| {
        let n = rows[0].len();
        let mut col = vec![[if take_max { 0u8 } else { 255u8 }; 3]; n];
        for r in rows {
            for (acc, px) in col.iter_mut().zip(r) {
                for c in 0..3 {
                    acc[c] = if take_max {
                        acc[c].max(px[c])
                    } else {
                        acc[c].min(px[c])
                    };
                }
            }
        }
        for (j, o) in out.iter_mut().enumerate() {
            *o = col[j..j + fx]
                .iter()
                .fold([if take_max { 0u8 } else { 255u8 }; 3], |a, p| {
                    [0, 1, 2].map(|c| {
                        if take_max {
                            a[c].max(p[c])
                        } else {
                            a[c].min(p[c])
                        }
                    })
                });
        }
    })
}

/// **Minimum** (command 125). Per-channel minimum over the
/// `N×M` window. Shows the Filter size dialog.
pub fn minimum(src: &Image, roi: Rect, size: FilterSize) -> Image {
    rank_extreme(src, roi, size, false)
}

/// **Maximum** (command 126). Per-channel maximum over the
/// `N×M` window. Shows the Filter size dialog.
pub fn maximum(src: &Image, roi: Rect, size: FilterSize) -> Image {
    rank_extreme(src, roi, size, true)
}

// ---------------------------------------------------------------------------
// Contour outlining (130), Emboss (131)
// ---------------------------------------------------------------------------

/// **Contour outlining** (command 130). Fixed 3×3, with no
/// dialog. `out = clamp(2*c - min3x3, 0, 255)`, per channel, where `min3x3`
/// includes the center.
pub fn contour_outlining(src: &Image, roi: Rect) -> Image {
    run_rows(src, roi, 3, 3, |rows, out| {
        for (j, o) in out.iter_mut().enumerate() {
            *o = [0, 1, 2].map(|c| {
                let m = rows
                    .iter()
                    .flat_map(|r| r[j..j + 3].iter().map(move |p| p[c]))
                    .min()
                    .unwrap_or(255) as i32;
                let ctr = rows[1][j + 1][c] as i32;
                (2 * ctr - m).clamp(0, 255) as u8
            });
        }
    })
}

/// **Emboss** (command 131). Fixed 3×3 framework, with no dialog. It uses
/// only the center row: the centered difference `p(x+1) - p(x-1) + color`,
/// clamped to 0..=255, per channel, edges replicated, where `color` is the
/// current system color added channel by channel. The relief is centered on
/// the pixel and the same at the area's left edge as anywhere else.
pub fn emboss(src: &Image, roi: Rect, color: Rgb) -> Image {
    run_rows(src, roi, 3, 3, move |rows, out| {
        let row = &rows[1];
        for (j, o) in out.iter_mut().enumerate() {
            let a = row[j];
            let b = row[j + 2];
            *o = [0, 1, 2]
                .map(|c| (b[c] as i32 - a[c] as i32 + color[c] as i32).clamp(0, 255) as u8);
        }
    })
}

// ---------------------------------------------------------------------------
// Hidden 127
// ---------------------------------------------------------------------------

/// **Hidden command 127** (no menu entry). Shows the Filter size dialog;
/// each output pixel is the window's top-left one, so the visible effect
/// is a copy of the image shifted right by `N/2` and down by `M/2` inside
/// the ROI, with edge replication.
pub fn hidden_127(src: &Image, roi: Rect, size: FilterSize) -> Image {
    let (fx, fy) = (size.w.max(1), size.h.max(1));
    run_rows(src, roi, fx, fy, |rows, out| {
        out.copy_from_slice(&rows[0][..out.len()]);
    })
}

/// UX-174: where the 8 × 8 block grid of a JPEG lies, as the column and
/// row offsets (0..8) where steps between neighbors are strongest; None
/// when no offset stands out (no blocks). Luma only.
pub fn jpeg_grid(src: &Image) -> Option<(usize, usize)> {
    let (w, h) = (src.w, src.h);
    if w < 16 || h < 16 {
        return None;
    }
    let luma = |x: usize, y: usize| {
        let p = src.get(x, y);
        (p[0] as i32 * 299 + p[1] as i32 * 587 + p[2] as i32 * 114) / 1000
    };
    let mut cols = [0i64; 8];
    let mut rows = [0i64; 8];
    for y in 0..h {
        for x in 1..w {
            cols[x % 8] += (luma(x, y) - luma(x - 1, y)).abs() as i64;
        }
    }
    for y in 1..h {
        for x in 0..w {
            rows[y % 8] += (luma(x, y) - luma(x, y - 1)).abs() as i64;
        }
    }
    // The strongest offset must clearly beat the typical one.
    let pick = |s: &[i64; 8]| -> Option<usize> {
        let (k, &best) = s.iter().enumerate().max_by_key(|(_, v)| **v)?;
        let mut rest: Vec<i64> = s
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != k)
            .map(|(_, v)| *v)
            .collect();
        rest.sort();
        let typical = rest[rest.len() / 2].max(1);
        (best * 10 > typical * 13).then_some(k)
    };
    Some((pick(&cols)?, pick(&rows)?))
}

/// UX-174: **Remove JPEG artifacts**. Across each edge of the block grid
/// at `grid` (see [`jpeg_grid`]), a step smaller than the threshold set by
/// `strength` (0..100; up to 40 levels) is spread over three pixels each
/// side; larger steps are real edges and stay. Only `roi` changes.
pub fn jpeg_deblock(src: &Image, roi: Rect, grid: (usize, usize), strength: u32) -> Image {
    let (w, h) = (src.w, src.h);
    let limit = strength.min(100) as f32 * 0.4;
    let mut f: Vec<[f32; 3]> = src.px.iter().map(|p| p.map(|v| v as f32)).collect();
    // One pass along lines crossing the edges: `at(i, k)` is the index of
    // the k-th pixel along line i, `len` its length, `edge` the offset.
    let mut pass = |lines: usize, len: usize, edge: usize, at: &dyn Fn(usize, usize) -> usize| {
        for i in 0..lines {
            let mut e = if edge == 0 { 8 } else { edge };
            while e + 3 <= len {
                if e < 3 {
                    e += 8;
                    continue;
                }
                let (p0, q0) = (f[at(i, e - 1)], f[at(i, e)]);
                for c in 0..3 {
                    let d = q0[c] - p0[c];
                    if d.abs() >= limit || d == 0.0 {
                        continue;
                    }
                    // Each side moves toward the middle, less with distance.
                    for (k, wgt) in [(1usize, 0.5f32), (2, 0.25), (3, 0.125)] {
                        f[at(i, e - k)][c] += d * wgt * 0.5;
                        f[at(i, e + k - 1)][c] -= d * wgt * 0.5;
                    }
                }
                e += 8;
            }
        }
    };
    pass(h, w, grid.0, &|y, x| y * w + x);
    pass(w, h, grid.1, &|x, y| y * w + x);
    let mut out = src.clone();
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let i = y * w + x;
            out.px[i] = f[i].map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A smooth picture whose 8 × 8 blocks (starting at `off`) are flattened
    /// to their means, as heavy JPEG compression does.
    fn blocky(w: usize, h: usize, off: (usize, usize)) -> Image {
        let smooth = |x: usize, y: usize| (60 + x * 2 + y) as f32;
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let (bx, by) = (
                    (x + 8 - off.0) / 8 * 8 + off.0,
                    (y + 8 - off.1) / 8 * 8 + off.1,
                );
                let (bx, by) = (bx.saturating_sub(8), by.saturating_sub(8));
                let mut s = 0.0;
                let mut n = 0.0;
                for yy in by..(by + 8).min(h) {
                    for xx in bx..(bx + 8).min(w) {
                        s += smooth(xx, yy);
                        n += 1.0;
                    }
                }
                let v = (s / n).round().min(255.0) as u8;
                im.set(x, y, [v, v, v]);
            }
        }
        im
    }

    /// The mean step across block edges minus the mean step inside blocks.
    fn blockiness(im: &Image, off: usize) -> f32 {
        let (mut edge, mut ne, mut inner, mut ni) = (0f32, 0f32, 0f32, 0f32);
        for y in 0..im.h {
            for x in 1..im.w {
                let d = (im.get(x, y)[0] as f32 - im.get(x - 1, y)[0] as f32).abs();
                if x % 8 == off {
                    edge += d;
                    ne += 1.0;
                } else {
                    inner += d;
                    ni += 1.0;
                }
            }
        }
        edge / ne - inner / ni
    }

    /// UX-174: the grid is found, also shifted (a cropped JPEG); blocks
    /// fade; a real edge stays; a smooth picture has no grid.
    #[test]
    fn jpeg_deblock_finds_the_grid_and_smooths_blocks_only() {
        let near = blocky(64, 48, (1, 2));
        assert_eq!(jpeg_grid(&near), Some((1, 2)));
        let out = jpeg_deblock(&near, near.rect(), (1, 2), 50);
        assert!(
            blockiness(&out, 1) < blockiness(&near, 1) * 0.5,
            "a grid near the border"
        );
        let im = blocky(64, 48, (3, 5));
        assert_eq!(jpeg_grid(&im), Some((3, 5)));
        let out = jpeg_deblock(&im, im.rect(), (3, 5), 50);
        assert!(
            blockiness(&out, 3) < blockiness(&im, 3) * 0.5,
            "{} -> {}",
            blockiness(&im, 3),
            blockiness(&out, 3)
        );
        let mut edge = Image::new(32, 32, [20; 3]);
        for y in 0..32 {
            for x in 16..32 {
                edge.set(x, y, [220; 3]);
            }
        }
        assert_eq!(
            jpeg_deblock(&edge, edge.rect(), (0, 0), 100),
            edge,
            "a real edge stays"
        );
        let smooth = gray(64, 48, |x, y| (x * 3 + y) as u8);
        assert_eq!(jpeg_grid(&smooth), None);
    }

    fn gray(w: usize, h: usize, f: impl Fn(usize, usize) -> u8) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let v = f(x, y);
                im.set(x, y, [v, v, v]);
            }
        }
        im
    }

    /// UX-170: a dot becomes an even line of the distance, along the angle
    /// only; a flat picture stays flat; distance 1 changes nothing.
    #[test]
    fn motion_blur_draws_a_dot_into_a_line() {
        let dot = gray(41, 41, |x, y| if (x, y) == (20, 20) { 255 } else { 0 });
        let all = Rect {
            x: 0,
            y: 0,
            w: 41,
            h: 41,
        };
        let out = motion_blur(&dot, all, 0.0, 9);
        let lit: Vec<usize> = (0..41).filter(|&x| out.get(x, 20)[0] > 0).collect();
        assert!((9..=11).contains(&lit.len()), "about 9 px long: {lit:?}");
        let (l, r) = (out.get(20 - 3, 20)[0] as i32, out.get(20 + 3, 20)[0] as i32);
        assert!((l - r).abs() <= 2 && l > 15, "even and symmetric: {l} {r}");
        assert!(
            (0..41).all(|y| y == 20 || out.get(20, y)[0] == 0),
            "nothing off the line"
        );
        let out = motion_blur(&dot, all, 90.0, 9);
        assert!(
            out.get(20, 17)[0] > 15 && out.get(17, 20)[0] == 0,
            "vertical at 90"
        );
        let out = motion_blur(&dot, all, 45.0, 9);
        assert!(
            out.get(22, 18)[0] > 0 && out.get(18, 18)[0] == 0,
            "up-right at 45"
        );
        let flat = Image::new(20, 10, [90, 120, 150]);
        assert_eq!(
            motion_blur(
                &flat,
                Rect {
                    x: 0,
                    y: 0,
                    w: 20,
                    h: 10
                },
                30.0,
                25
            ),
            flat
        );
        assert_eq!(motion_blur(&dot, all, 0.0, 1), dot);
        // A long line costs the same few samples; only the roi changes.
        let roi = Rect {
            x: 0,
            y: 0,
            w: 20,
            h: 41,
        };
        let out = motion_blur(&dot, roi, 0.0, 999);
        assert_eq!(out.get(20, 20), [255; 3], "outside the roi kept");
    }

    #[test]
    fn flat_image_is_fixed_point() {
        let im = Image::new(8, 6, [10, 120, 250]);
        let r = im.rect();
        assert_eq!(smoothing(&im, r, FilterSize::new(5, 3)), im);
        assert_eq!(sharpening(&im, r), im);
        assert_eq!(heavy_sharpening(&im, r), im);
        assert_eq!(spot_removing(&im, r, FilterSize::default()), im);
        assert_eq!(minimum(&im, r, FilterSize::default()), im);
        assert_eq!(maximum(&im, r, FilterSize::default()), im);
        assert_eq!(contour_outlining(&im, r), im);
        // Emboss of a flat image is just the system color.
        let e = emboss(&im, r, [1, 2, 3]);
        assert!(e.px.iter().all(|p| *p == [1, 2, 3]));
    }

    #[test]
    fn smoothing_truncates() {
        // A single 255 in a 3x3 window: 255/9 = 28.33 -> 28.
        let im = gray(5, 5, |x, y| if x == 2 && y == 2 { 255 } else { 0 });
        let s = smoothing(&im, im.rect(), FilterSize::default());
        assert_eq!(s.get(2, 2)[0], 28);
        assert_eq!(s.get(1, 1)[0], 28);
        assert_eq!(s.get(0, 0)[0], 0);
    }

    #[test]
    fn sharpening_clamps_negative() {
        // A dark center pixel surrounded by 255: (17*0 - 8*255)/8 = -255 -> 0.
        let im = gray(5, 5, |x, y| if x == 2 && y == 2 { 0 } else { 255 });
        assert_eq!(sharpening(&im, im.rect()).get(2, 2)[0], 0);
        // Bright center on black: (3400 - 200)/8 = 400 -> 255; a neighbor:
        // (0 - 200)/8 = -25 -> 0 (clamped, not mirrored to 25).
        let im = gray(5, 5, |x, y| if x == 2 && y == 2 { 200 } else { 0 });
        let s = sharpening(&im, im.rect());
        assert_eq!(s.get(2, 2)[0], 255);
        assert_eq!(s.get(1, 2)[0], 0);
        assert_eq!(heavy_sharpening(&im, im.rect()).get(1, 2)[0], 0);
    }

    #[test]
    fn spot_removing_is_true_median() {
        // 3x3 window values 1..=9 -> median 5.
        let mut big = Image::new(6, 6, [0; 3]);
        for y in 0..3 {
            for x in 0..3 {
                big.set(x + 1, y + 1, [(y * 3 + x + 1) as u8; 3]);
            }
        }
        let r = spot_removing(&big, big.rect(), FilterSize::default());
        assert_eq!(r.get(2, 2)[0], 5);
        // A single bright spot disappears.
        let im = gray(5, 5, |x, y| if x == 2 && y == 2 { 255 } else { 40 });
        assert_eq!(
            spot_removing(&im, im.rect(), FilterSize::default()).get(2, 2)[0],
            40
        );
    }

    #[test]
    fn last_column_is_read() {
        // Column W-1 = 255, others 0: the maximum reaches its neighbor.
        let im = gray(6, 3, |x, _| if x == 5 { 255 } else { 0 });
        let m = maximum(&im, im.rect(), FilterSize::default());
        assert_eq!(m.get(5, 1)[0], 255);
        assert_eq!(m.get(4, 1)[0], 255);
        assert_eq!(m.get(3, 1)[0], 0);
    }

    #[test]
    fn hidden_127_shifts() {
        let im = gray(8, 8, |x, y| (x * 10 + y) as u8);
        let r = hidden_127(&im, im.rect(), FilterSize::new(3, 5));
        // shift right by 1, down by 2
        assert_eq!(r.get(4, 4)[0], im.get(3, 2)[0]);
        assert_eq!(r.get(0, 0)[0], im.get(0, 0)[0]);
    }

    #[test]
    fn emboss_is_centered() {
        let im = gray(8, 1, |x, _| (x * 10) as u8);
        let roi = Rect {
            x: 3,
            y: 0,
            w: 3,
            h: 1,
        };
        let e = emboss(&im, roi, [0, 0, 0]);
        assert_eq!(e.get(3, 0)[0], 20); // p(4) - p(2)
        assert_eq!(e.get(4, 0)[0], 20); // p(5) - p(3)
        assert_eq!(e.get(2, 0)[0], 20); // outside ROI: untouched
        // Edges replicate: at x = 7, p(7) - p(6).
        let e = emboss(&im, im.rect(), [0, 0, 0]);
        assert_eq!(e.get(7, 0)[0], 10);
    }

    #[test]
    fn roi_only() {
        let im = gray(6, 6, |x, y| ((x + y) * 20) as u8);
        let roi = Rect {
            x: 1,
            y: 1,
            w: 2,
            h: 2,
        };
        let s = minimum(&im, roi, FilterSize::default());
        assert_eq!(s.get(0, 0), im.get(0, 0));
        assert_eq!(s.get(4, 4), im.get(4, 4));
        assert_eq!(s.get(1, 1)[0], 0);
    }

    /// UX-173: a speck and a thin scratch on a smooth field go; with a
    /// threshold above their contrast they stay; the sliding median equals
    /// a brute-force one; nothing outside the roi changes.
    #[test]
    fn dust_and_scratches_removes_specks_and_keeps_texture() {
        let mut im = gray(40, 30, |x, y| (100 + (x + y) % 7) as u8);
        im.set(10, 10, [250; 3]);
        for y in 0..30 {
            im.set(25, y, [20, 20, 20]);
        }
        let all = im.rect();
        let out = dust_and_scratches(&im, all, 2, 20);
        assert!(out.get(10, 10)[0] < 110, "speck gone");
        assert!((95..115).contains(&out.get(25, 15)[0]), "scratch gone");
        assert_eq!(
            out.get(5, 5),
            im.get(5, 5),
            "texture under the threshold kept"
        );
        let kept = dust_and_scratches(&im, all, 2, 200);
        assert_eq!(kept, im, "a threshold above the contrast keeps everything");
        // The sliding median matches sorting each window.
        let any = gray(17, 13, |x, y| ((x * 37 + y * 91) % 251) as u8);
        let fast = dust_and_scratches(&any, any.rect(), 3, 0);
        for y in 0..13i64 {
            for x in 0..17i64 {
                let mut v: Vec<u8> = (-3..=3)
                    .flat_map(|dy| (-3..=3).map(move |dx| (x + dx, y + dy)))
                    .map(|(xx, yy)| any.get(xx.clamp(0, 16) as usize, yy.clamp(0, 12) as usize)[0])
                    .collect();
                v.sort();
                assert_eq!(
                    fast.get(x as usize, y as usize)[0],
                    v[v.len() / 2],
                    "at {x},{y}"
                );
            }
        }
        let roi = Rect {
            x: 0,
            y: 0,
            w: 20,
            h: 30,
        };
        assert_eq!(
            dust_and_scratches(&im, roi, 2, 20).get(25, 15),
            im.get(25, 15)
        );
    }
}
