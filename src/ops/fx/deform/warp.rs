//! Transformation → Deformations → **Warp**.
//!
//! An interactive mesh warp: the selection is divided by `GridsX` vertical and
//! `GridsY` horizontal grid lines into `(GridsX+1) × (GridsY+1)` cells; the user
//! drags the `GridsX × GridsY` *interior* nodes (border nodes are fixed).
//!
//! Algorithm (setup once, then a mapping per row):
//!
//! 1. A 1/16-pixel node table `G[i][j]`, `i = 0..GridsX+3`, `j = 0..GridsY+3`,
//!    holds the regular grid `((i-1)·16W/(GX+1), (j-1)·16H/(GY+1))` (C `/`,
//!    truncating) — one extra ring of nodes outside each border. Interior nodes
//!    `i = 2..GX+1, j = 2..GY+1` get the user's displacement.
//! 2. Every interior **vertical** grid line becomes a curve `x = c_k(y)`: a
//!    piecewise cubic Hermite spline through its `GY+4` nodes with `y` as the
//!    independent variable; the tangent at a node is the mean of the two
//!    adjacent secant slopes. It is tabulated for every
//!    destination row `y·16`. Every interior **horizontal** line likewise
//!    becomes `y = r_k(x)`, tabulated for every column. Tables are then made
//!    strictly increasing across lines (`c_{k+1} ≥ c_k + 1`).
//! 3. Destination pixel `(x, y)`: find the warped vertical lines bracketing
//!    `16x` in row `y` (`L ≤ 16x ≤ R`, borders `0` and `16W`) and the warped
//!    horizontal lines bracketing `16y` in column `x`; map linearly into the
//!    corresponding *regular* source cell, separately in x and y:
//!    `sx = Gx[ix] + (16x − L)·cell_w/(R − L)`, `sy` likewise. So the mesh the
//!    user edits lives in destination space and the source grid is regular.
//! 4. Sample the source at the 1/16-pixel point: nearest (`>> 4`) or, with
//!    *Interpolate*, a 4-tap bilinear with 1/15-step weights. Source points
//!    outside the selection get the deformation background color.
//!
//! Orientation: the work area is bottom-up (row 0 = bottom),
//! so the node table, spline tabulation, truncations, cell searches and the
//! bilinear "next row" all run in bottom-up ROI coordinates internally; the
//! public API (`nodes`, [`default_nodes`], [`warp_map`]) is top-down ROI
//! pixels with `y_td = (h-1) - y_wa`.
//!
//! "Details" (1..16) is only the number of polyline subdivisions used to draw
//! each curved mesh segment on screen; it does not affect the
//! result. "Preview" toggles the on-image mesh/preview.

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::deform::common::clamp_roi;

/// Parameters of Warp, with their defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpParams {
    /// Number of interior vertical grid lines ("GridsX", 1..=16, default 3).
    pub grid_x: u32,
    /// Number of interior horizontal grid lines ("GridsY", 1..=16, default 3).
    pub grid_y: u32,
    /// Bilinear sampling ("Interpolate", default on).
    pub interpolate: bool,
    /// Preview-drawing subdivisions ("Details", 1..=16, default 1). Ignored by
    /// the processing, kept for completeness.
    pub details: u32,
    /// Positions of the `grid_x × grid_y` interior nodes, row-major
    /// (`nodes[j * grid_x + i]`, `i` = column of the node, `j` = row), in
    /// pixels relative to the ROI's top-left corner. If the length is not
    /// `grid_x * grid_y` the undisplaced grid ([`default_nodes`]) is used.
    pub nodes: Vec<(f64, f64)>,
    /// Color for destination pixels whose source falls outside the ROI (the
    /// deformation background color). `None` (the default) leaves those
    /// pixels unchanged.
    pub background: Option<Rgb>,
}

impl Default for WarpParams {
    fn default() -> Self {
        WarpParams {
            grid_x: 3,
            grid_y: 3,
            interpolate: true,
            details: 1,
            nodes: Vec::new(),
            background: None,
        }
    }
}

const MAX_GRID: u32 = 16;

fn grid_dims(p: &WarpParams) -> (usize, usize) {
    (
        p.grid_x.clamp(1, MAX_GRID) as usize,
        p.grid_y.clamp(1, MAX_GRID) as usize,
    )
}

/// Regular (1/16 px) coordinate of node line `i` (0..n+3) of the extended
/// grid: `(i-1)·16·size/(n+1)`, truncated toward zero (C division).
fn g16(i: usize, n: usize, size: usize) -> i64 {
    (i as i64 - 1) * 16 * size as i64 / (n as i64 + 1)
}

/// Undisplaced interior node positions for a `w × h` ROI (row-major, see
/// [`WarpParams::nodes`]). Exactly the regular grid, so passing them back
/// gives the identity warp.
pub fn default_nodes(grid_x: u32, grid_y: u32, w: usize, h: usize) -> Vec<(f64, f64)> {
    let (nx, ny) = (
        grid_x.clamp(1, MAX_GRID) as usize,
        grid_y.clamp(1, MAX_GRID) as usize,
    );
    let mut v = Vec::with_capacity(nx * ny);
    for j in 0..ny {
        for i in 0..nx {
            // Top-down node row j is WA (bottom-up) node row ny-1-j.
            v.push((
                g16(i + 2, nx, w) as f64 / 16.0,
                (h as f64 - 1.0) - g16(ny + 1 - j, ny, h) as f64 / 16.0,
            ));
        }
    }
    v
}

/// Hermite coefficients of one spline segment.
/// Points are (independent, dependent) in 1/16 px; the segment runs from
/// `p1` to `p2`. Returns `(a, b, s1)` with
/// `f(t) = p1.dep + ((a·t + b)·t + s1)·t`, `t = indep − p1.indep`.
fn hermite(p: [(i64, i64); 4]) -> (f64, f64, f64) {
    // Coincident nodes would divide by zero (inf/NaN); guarded here.
    let slope = |a: (i64, i64), b: (i64, i64)| {
        let d = b.0 - a.0;
        if d == 0 {
            0.0
        } else {
            (b.1 - a.1) as f64 / d as f64
        }
    };
    let h = (p[2].0 - p[1].0) as f64;
    let dd = (p[2].1 - p[1].1) as f64;
    let m0 = slope(p[0], p[1]);
    let m1 = slope(p[1], p[2]);
    let m2 = slope(p[2], p[3]);
    let s1 = (m0 + m1) * 0.5;
    let s2 = (m1 + m2) * 0.5;
    if h == 0.0 {
        return (0.0, 0.0, s1);
    }
    let b = (3.0 * m1 - s2 - 2.0 * s1) / h;
    let a = (dd - h * h * b - s1 * h) / (h * h * h);
    (a, b, s1)
}

/// Truncate toward zero (saturating, NaN → 0).
fn ftol(v: f64) -> i64 {
    v.trunc() as i64
}

/// Tabulate a grid line: `pts` are its nodes as (independent, dependent),
/// evaluated at `16·k` for `k in 0..n`.
fn tabulate(pts: &[(i64, i64)], n: usize) -> Vec<i64> {
    let mut out = Vec::with_capacity(n);
    let mut k = 0usize; // segment uses pts[k..k+4], base node k+1
    let seg = |k: usize| hermite([pts[k], pts[k + 1], pts[k + 2], pts[k + 3]]);
    let mut c = seg(k);
    for i in 0..n {
        let v = 16 * i as i64;
        // Advances at most one segment per sample.
        if pts[k + 2].0 < v && k + 4 < pts.len() {
            k += 1;
            c = seg(k);
        }
        let t = (v - pts[k + 1].0) as f64;
        out.push(pts[k + 1].1 + ftol(((c.0 * t + c.1) * t + c.2) * t));
    }
    out
}

/// Inverse mapping of the whole ROI in top-down ROI coordinates: for every
/// destination pixel of a `w × h` ROI (row-major, row 0 = top) the source
/// point in 1/16 pixel, relative to the ROI's top-left pixel. `x >> 4` /
/// `x & 15` are pixel and fraction; in y the fraction points *upwards* (WA
/// bottom-up), so the source row is `ceil(y/16)` with the fraction `-y & 15`
/// toward the row above. Computed by [`map_wa`].
pub fn warp_map(w: usize, h: usize, params: &WarpParams) -> Vec<(i64, i64)> {
    let wa = map_wa(w, h, params);
    let top = 16 * (h as i64 - 1);
    let mut out = Vec::with_capacity(wa.len());
    for y in 0..h {
        let r = h - 1 - y;
        out.extend(
            wa[r * w..(r + 1) * w]
                .iter()
                .map(|&(sx, sy)| (sx, top - sy)),
        );
    }
    out
}

/// The mapping in WA coordinates (bottom-up: row 0 = bottom of
/// the ROI, `y` grows upwards), indexed `[wa_row * w + x]`; nodes are
/// converted from the top-down `params.nodes` with `y_wa = (h-1) - y`.
fn map_wa(w: usize, h: usize, params: &WarpParams) -> Vec<(i64, i64)> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let (nx, ny) = grid_dims(params);
    let (w16, h16) = (16 * w as i64, 16 * h as i64);

    // Node table t[i][j] = (x16, y16), i = 0..nx+3, j = 0..ny+3.
    let mut t = vec![vec![(0i64, 0i64); ny + 4]; nx + 4];
    for (i, col) in t.iter_mut().enumerate() {
        for (j, n) in col.iter_mut().enumerate() {
            *n = (g16(i, nx, w), g16(j, ny, h));
        }
    }
    if params.nodes.len() == nx * ny {
        // Keep absurd inputs within a few ROI sizes so nothing overflows.
        let (lx, ly) = (4.0 * (w as f64 + 1.0), 4.0 * (h as f64 + 1.0));
        for j in 0..ny {
            for i in 0..nx {
                // Top-down node row j -> WA node row ny-1-j, y flipped.
                let (px, py) = params.nodes[(ny - 1 - j) * nx + i];
                let py = (h as f64 - 1.0) - py;
                let n = &mut t[i + 2][j + 2];
                if px.is_finite() {
                    n.0 = (px.clamp(-lx, lx) * 16.0).round() as i64;
                }
                if py.is_finite() {
                    n.1 = (py.clamp(-ly, ly) * 16.0).round() as i64;
                }
            }
        }
    }

    // Vertical lines s = 0..nx (node column s+2): x as a function of y.
    let mut cols: Vec<Vec<i64>> = (0..nx)
        .map(|s| {
            let pts: Vec<(i64, i64)> = t[s + 2].iter().map(|&(x, y)| (y, x)).collect();
            tabulate(&pts, h)
        })
        .collect();
    // Horizontal lines s = 0..ny (node row s+2): y as a function of x.
    let mut rows: Vec<Vec<i64>> = (0..ny)
        .map(|s| {
            let pts: Vec<(i64, i64)> = (0..nx + 4).map(|i| t[i][s + 2]).collect();
            tabulate(&pts, w)
        })
        .collect();
    // Force strictly increasing lines.
    for y in 0..h {
        for k in 0..nx - 1 {
            if cols[k][y] >= cols[k + 1][y] {
                cols[k + 1][y] = cols[k][y] + 1;
            }
        }
    }
    for x in 0..w {
        for k in 0..ny - 1 {
            if rows[k + 1][x] <= rows[k][x] {
                rows[k + 1][x] = rows[k][x] + 1;
            }
        }
    }

    // Regular source grid lines: gx[k] = left edge of source cell k.
    let gx: Vec<i64> = (0..nx + 2).map(|k| g16(k + 1, nx, w)).collect();
    let gy: Vec<i64> = (0..ny + 2).map(|k| g16(k + 1, ny, h)).collect();
    // Each cell uses the regular cell's own width, which makes the default
    // grid an exact identity. (A uniform ceil(size/(n+1))·16 for every cell
    // would stretch the undisplaced grid slightly when the size is not a
    // multiple of n+1, and the last cell would then read past the selection.)
    let lim = 4 * (nx + ny + 4);

    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let y16 = 16 * y as i64;
        let mut ix = 0usize;
        let mut iy = 0usize; // kept across x within the row
        for x in 0..w {
            let x16 = 16 * x as i64;
            // x search.
            let (mut l, mut r) = (0i64, w16);
            for _ in 0..lim {
                if ix == 0 {
                    if cols[0][y] >= x16 {
                        (l, r) = (0, cols[0][y]);
                        break;
                    }
                    ix = 1;
                } else if ix >= nx {
                    if cols[nx - 1][y] <= x16 {
                        (l, r) = (cols[nx - 1][y], w16);
                        break;
                    }
                    ix = 0;
                } else if cols[ix - 1][y] <= x16 && cols[ix][y] >= x16 {
                    (l, r) = (cols[ix - 1][y], cols[ix][y]);
                    break;
                } else {
                    ix += 1;
                }
            }
            // y search.
            let (mut tp, mut bt) = (0i64, h16);
            for _ in 0..lim {
                if iy == 0 {
                    if rows[0][x] >= y16 {
                        (tp, bt) = (0, rows[0][x]);
                        break;
                    }
                    iy = 1;
                } else if iy >= ny {
                    if rows[ny - 1][x] <= y16 {
                        (tp, bt) = (rows[ny - 1][x], h16);
                        break;
                    }
                    iy = 0;
                } else if rows[iy - 1][x] <= y16 && rows[iy][x] >= y16 {
                    (tp, bt) = (rows[iy - 1][x], rows[iy][x]);
                    break;
                } else {
                    iy += 1;
                }
            }
            // Linear map into the regular cell. R-L / B-T are guarded: they
            // are zero when a border line is dragged onto pixel 0.
            let cw = gx[ix + 1] - gx[ix];
            let ch = gy[iy + 1] - gy[iy];
            let sx = gx[ix] + if r != l { (x16 - l) * cw / (r - l) } else { 0 };
            let sy = gy[iy]
                + if bt != tp {
                    (y16 - tp) * ch / (bt - tp)
                } else {
                    0
                };
            out.push((sx, sy));
        }
    }
    out
}

/// Bilinear fetch with the 1/15-step weights.
/// `(ix, iy)` is an image pixel (top-down); the second row is the WA row
/// `y0 + 1`, i.e. the image row *above* (`iy - 1`). Neighbors are clamped.
fn bilinear15(src: &Image, ix: isize, iy: isize, fx: u32, fy: u32) -> Rgb {
    // At the last column/row the clamped neighbor has the same effect as
    // x1 = x0, fx = 0 (same for y).
    let p00 = src.get_clamped(ix, iy);
    let p10 = src.get_clamped(ix + 1, iy);
    let p01 = src.get_clamped(ix, iy - 1);
    let p11 = src.get_clamped(ix + 1, iy - 1);
    // Weights from the table T[a][b] = a·b·256/225, sum >> 8. T[15][15] = 256
    // (not clamped to a byte, which would make full weight 255/256 and turn
    // white into 254 even for the identity warp); all other entries are < 255
    // anyway; the result is clamped.
    let t = |a: u32, b: u32| a * b * 256 / 225;
    let w00 = t(15 - fx, 15 - fy);
    let w10 = t(fx, 15 - fy);
    let w11 = t(fx, fy);
    let w01 = t(15 - fx, fy);
    let mut o = [0u8; 3];
    for c in 0..3 {
        let s =
            w00 * p00[c] as u32 + w10 * p10[c] as u32 + w01 * p01[c] as u32 + w11 * p11[c] as u32;
        o[c] = (s >> 8).min(255) as u8;
    }
    o
}

/// Warp the ROI of `src` by the mesh in `params` (see module docs).
/// Returns a full-size copy; only pixels inside `roi` change.
pub fn warp(src: &Image, roi: Rect, params: &WarpParams) -> Image {
    let mut out = src.clone();
    let Some(r) = clamp_roi(roi, src.w, src.h) else {
        return out;
    };
    // All geometry and sampling run in WA (bottom-up) ROI coordinates.
    let map = map_wa(r.w, r.h, params);
    let flip = |wa_row: i64| r.y as i64 + (r.h as i64 - 1 - wa_row);
    for wy in 0..r.h {
        let y = r.h - 1 - wy; // top-down destination row
        for x in 0..r.w {
            let (sx, sy) = map[wy * r.w + x];
            let (px, py) = (sx >> 4, sy >> 4);
            // The source must lie in the selection rectangle.
            if px < 0 || py < 0 || px >= r.w as i64 || py >= r.h as i64 {
                if let Some(bg) = params.background {
                    out.set(r.x + x, r.y + y, bg);
                }
                continue;
            }
            let (ax, ay) = ((r.x as i64 + px) as isize, flip(py) as isize);
            let c = if params.interpolate {
                bilinear15(src, ax, ay, (sx & 15) as u32, (sy & 15) as u32)
            } else {
                src.get(ax as usize, ay as usize)
            };
            out.set(r.x + x, r.y + y, c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::deform::common::{gradient, outside_unchanged};

    fn bent(w: usize, h: usize) -> WarpParams {
        let mut p = WarpParams {
            nodes: default_nodes(3, 3, w, h),
            ..Default::default()
        };
        p.nodes[4].0 += 3.0; // center node
        p.nodes[4].1 -= 2.0;
        p
    }

    #[test]
    fn identity_at_default_grid() {
        for (w, h) in [(10, 7), (33, 20), (1, 1), (1, 9), (9, 1)] {
            let img = gradient(w, h);
            let roi = img.rect();
            for p in [
                WarpParams::default(),
                WarpParams {
                    grid_x: 16,
                    grid_y: 5,
                    ..Default::default()
                },
                WarpParams {
                    nodes: default_nodes(3, 3, w, h),
                    ..Default::default()
                },
                WarpParams {
                    interpolate: false,
                    ..Default::default()
                },
            ] {
                assert_eq!(warp(&img, roi, &p), img, "{w}x{h} {p:?}");
            }
            let m = warp_map(w, h, &WarpParams::default());
            for y in 0..h {
                for x in 0..w {
                    assert_eq!(m[y * w + x], (16 * x as i64, 16 * y as i64));
                }
            }
        }
    }

    #[test]
    fn known_mapping() {
        // 3 lines on a 40x40 ROI: cells of 10 px. The center node sits at
        // WA (20, 20) = top-down (20, 19) (WA is bottom-up: y_td = 39 - y_wa).
        // Move it right by 4 px: on that row the middle vertical line is at
        // x = 24, so dst x = 24 maps to src x = 20.
        let mut p = WarpParams {
            nodes: default_nodes(3, 3, 40, 40),
            ..Default::default()
        };
        assert_eq!(p.nodes[4], (20.0, 19.0));
        p.nodes[4].0 = 24.0;
        let m = warp_map(40, 40, &p);
        // (the spline lands on 383.99.. -> truncated to 383, hence 320 or 321)
        let c = m[19 * 40 + 24];
        assert!((320..=321).contains(&c.0) && c.1 == 16 * 19, "{c:?}");
        // cell 1 spans dst [16*10, 16*24] -> src [160, 320]
        assert_eq!(m[19 * 40 + 17].0, 160 + (17 * 16 - 160) * 160 / (384 - 160));
        assert_eq!(m[19 * 40 + 17].0, 240);
        // The bottom row (WA row 0, the frame) is not affected.
        assert_eq!(m[39 * 40 + 24], (16 * 24, 16 * 39));
    }

    #[test]
    fn orientation_bottom_up() {
        // Truncations follow the bottom-up WA grid: for H = 30, 3 lines, the
        // WA node rows are 7.5, 15, 22.5 -> top-down 21.5, 14, 6.5.
        let n = default_nodes(3, 3, 40, 30);
        assert_eq!(n[0], (10.0, 6.5));
        assert_eq!(n[3], (10.0, 14.0));
        assert_eq!(n[6], (10.0, 21.5));
        // Lifting the top-left node (top-down y decreases) pulls content up:
        // the destination pixel at the old node position samples from below.
        let mut p = WarpParams {
            nodes: n,
            ..Default::default()
        };
        p.nodes[0].1 -= 3.0;
        let m = warp_map(40, 30, &p);
        let (_, sy) = m[3 * 40 + 10];
        assert!(sy > 16 * 3, "{sy}");
    }

    #[test]
    fn hermite_reproduces_line() {
        let (a, b, s) = hermite([(0, 0), (16, 32), (32, 64), (48, 96)]);
        assert!(a.abs() < 1e-12 && b.abs() < 1e-12 && (s - 2.0).abs() < 1e-12);
        // Through the end point of the segment.
        let (a, b, s) = hermite([(0, 0), (10, 5), (30, 40), (35, 41)]);
        let t = 20.0;
        assert!((((a * t + b) * t + s) * t - 35.0).abs() < 1e-9);
    }

    #[test]
    fn changes_and_outside_untouched() {
        let img = gradient(40, 30);
        let roi = Rect {
            x: 5,
            y: 4,
            w: 30,
            h: 22,
        };
        let p = bent(30, 22);
        let a = warp(&img, roi, &p);
        assert_ne!(a, img);
        assert!(outside_unchanged(&a, &img, roi));
        assert_eq!(a, warp(&img, roi, &p));
        let b = warp(
            &img,
            roi,
            &WarpParams {
                interpolate: false,
                ..p.clone()
            },
        );
        assert!(outside_unchanged(&b, &img, roi));
        let c = warp(
            &img,
            roi,
            &WarpParams {
                background: Some([1, 2, 3]),
                ..p
            },
        );
        assert!(outside_unchanged(&c, &img, roi));
    }

    #[test]
    fn degenerate_no_panic() {
        let extreme = |w: usize, h: usize| {
            let mut v = vec![];
            for k in 0..16 * 16 {
                let f = [-1e12, 0.0, 1e12, f64::NAN, 0.5][k % 5];
                v.push((f, -f));
            }
            let _ = (w, h);
            WarpParams {
                grid_x: 16,
                grid_y: 16,
                nodes: v,
                ..Default::default()
            }
        };
        for (w, h) in [(1, 1), (1, 7), (7, 1), (3, 3), (17, 5)] {
            let img = gradient(w, h);
            for roi in [
                img.rect(),
                Rect {
                    x: w - 1,
                    y: h - 1,
                    w: 5,
                    h: 5,
                },
                Rect {
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 0,
                },
                Rect {
                    x: w + 3,
                    y: 0,
                    w: 2,
                    h: 2,
                },
            ] {
                for p in [
                    WarpParams::default(),
                    extreme(w, h),
                    WarpParams {
                        grid_x: 0,
                        grid_y: 1000,
                        ..Default::default()
                    },
                    WarpParams {
                        nodes: vec![(0.0, 0.0); 9],
                        ..Default::default()
                    },
                    WarpParams {
                        nodes: vec![(1e9, 1e9); 9],
                        interpolate: false,
                        ..Default::default()
                    },
                ] {
                    let o = warp(&img, roi, &p);
                    assert!(outside_unchanged(&o, &img, roi));
                }
            }
        }
    }
}
