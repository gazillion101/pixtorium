//! Transformation → Deformations → Distort.
//!
//! The "Distortion parameters" dialog: Style picker (Skew / Perspective /
//! Free distortion), Preview, Interpolate. The user drags the four corners of
//! the selection's bounding rectangle; each corner is kept as a shift in
//! **per-mille of the rectangle size**.
//!
//! **Orientation.** The work area (WA) is stored bottom-up (row 0 = bottom
//! of the screen), and the mapping works in WA coordinates: its corner index
//! 0..3 is, on screen, BL, BR, TR, TL, and a positive y shift moves a corner
//! **up**. The public API is top-down and screen-named: `shifts[k]` for TL,
//! TR, BR, BL with +y = down; internally `wa[i] = (s[3−i].x, −s[3−i].y)`, and
//! all tables, truncations and interpolation fractions are evaluated in the
//! bottom-up WA frame (so e.g. the 1/16-px truncations round toward the
//! bottom of the selection).
//!
//! Three different mappings (one per style), all inverse (dst → src) in
//! 1/16-pixel fixed point:
//!
//! * **Skew**: only vertical corner moves. Per source column `j` a linear
//!   top/bottom (`mul_div`-interpolated between the left and right corners);
//!   the column is stretched linearly:
//!   `sy16 = (r − top[j])·16h / (bottom[j] − top[j])`. Vertical-only 1/15
//!   interpolation.
//! * **Perspective**: only horizontal corner moves; a trapezoid, per row `i`
//!   linear left/right edges and `sx16 = (c − left[i])·16w / (right[i] −
//!   left[i])`. No vertical foreshortening (rows map to the same rows).
//!   Horizontal-only 1/15 interpolation.
//! * **Free**: a vanishing-point construction, *not* a true homography. With
//!   `V1` = intersection of the top and bottom edge lines and `V2` =
//!   intersection of the left and right edge lines, the output point `Q` is
//!   projected from `V1` onto the left edge and from `V2` onto the top edge;
//!   the *linear* position along those edges gives `sy` and `sx`. Pixels whose
//!   projections fall outside the edge segments (±15/16 px) are transparent.
//!   Bilinear 4-bit interpolation with a product-weight table.
//!
//! The result is a new floating fragment over the bounding box of the
//! distorted quad (which may extend beyond the selection and the image);
//! pixels whose source position is outside the selection rectangle are
//! transparent. [`distort_fragment`] / [`distort_rect`] return that; [`distort`]
//! is the ROI-limited variant.

use crate::core::{Image, MAX_PIXELS, Mask, Rect, Rgb};
use crate::ops::fx::deform::common::clamp_roi;
use crate::ops::transform::Fragment;

/// Distortion style ("Style" picker, 1..=3, default 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DistortStyle {
    /// Type 1 "Skew": corners move vertically only.
    Skew,
    /// Type 2 "Perspective": corners move horizontally only.
    Perspective,
    /// Type 3 "Free distortion": corners move freely.
    #[default]
    Free,
}

/// Parameters of [`distort`].
#[derive(Clone, Debug, PartialEq)]
pub struct DistortParams {
    pub style: DistortStyle,
    /// Corner shifts as seen on screen (TL, TR, BR, BL; +x right, +y down)
    /// in per-mille of the ROI width (x) and height (y), default 0. Internally
    /// they are kept bottom-up: index 0..3 = BL, BR, TR, TL with +y up (see
    /// [`to_wa_shifts`]). Clamped to ±[`MAX_SHIFT`]. Components the style does
    /// not use (x for Skew, y for Perspective) are ignored.
    pub shifts: [(i32, i32); 4],
    /// "Interpolate" checkbox (default on).
    pub interpolate: bool,
    /// For [`distort`]: color for ROI pixels not covered by the distorted
    /// fragment. `None` (default) keeps the source pixel, i.e. the
    /// transparent fragment pixels show what is underneath.
    pub background: Option<Rgb>,
}

impl Default for DistortParams {
    fn default() -> Self {
        Self {
            style: DistortStyle::Free,
            shifts: [(0, 0); 4],
            interpolate: true,
            background: None,
        }
    }
}

/// Limit for the per-mille shifts (10× the rectangle size). Interactively
/// the drag is limited by the window.
pub const MAX_SHIFT: i32 = 10_000;

/// `mul_div(a, b, c)`: `a·b/c` rounded half away from zero, −1 when
/// `c == 0` or the result does not fit (here: i64).
pub fn mul_div(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return -1;
    }
    let p = a as i128 * b as i128;
    let c = c as i128;
    let q = (p.abs() + c.abs() / 2) / c.abs();
    let q = if (p < 0) != (c < 0) { -q } else { q };
    q.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// Screen-order top-down shifts (TL, TR, BR, BL; +y down) ↔ WA-order
/// bottom-up shifts (index 0..3 = BL, BR, TR, TL; +y up). The conversion is
/// its own inverse.
pub fn to_wa_shifts(s: [(i32, i32); 4]) -> [(i32, i32); 4] {
    let mut o = [(0, 0); 4];
    for i in 0..4 {
        let (x, y) = s[3 - i];
        o[i] = (x, y.saturating_neg());
    }
    o
}

/// Style-zeroed, clamped shifts in WA order/sign.
fn wa_style_shifts(p: &DistortParams) -> [(i64, i64); 4] {
    let mut s = [(0i64, 0i64); 4];
    for (o, &(x, y)) in s.iter_mut().zip(to_wa_shifts(p.shifts).iter()) {
        let x = x.clamp(-MAX_SHIFT, MAX_SHIFT) as i64;
        let y = y.clamp(-MAX_SHIFT, MAX_SHIFT) as i64;
        *o = match p.style {
            DistortStyle::Skew => (0, y),
            DistortStyle::Perspective => (x, 0),
            DistortStyle::Free => (x, y),
        };
    }
    s
}

/// WA-order pixel offsets (`mul_div(shift, size, 1000)`),
/// index 0..3 = BL, BR, TR, TL, +y up.
fn wa_offsets(w: usize, h: usize, params: &DistortParams) -> [(i64, i64); 4] {
    let s = wa_style_shifts(params);
    let mut d = [(0i64, 0i64); 4];
    for i in 0..4 {
        d[i] = (
            mul_div(s[i].0, w as i64, 1000),
            mul_div(s[i].1, h as i64, 1000),
        );
    }
    d
}

/// Corner offsets in pixels (`mul_div(shift, size, 1000)`),
/// TL, TR, BR, BL (top-down, +y down), relative to the corresponding corner
/// of the `w × h` rectangle.
pub fn corner_offsets(w: usize, h: usize, params: &DistortParams) -> [(i64, i64); 4] {
    let d = wa_offsets(w, h, params);
    let mut o = [(0i64, 0i64); 4];
    for k in 0..4 {
        o[k] = (d[3 - k].0, -d[3 - k].1);
    }
    o
}

/// Absolute positions (pixel-edge coordinates) of the distorted quad's corners
/// TL, TR, BR, BL for a selection rectangle `roi` — the handles of the UI.
pub fn corners(roi: Rect, params: &DistortParams) -> [(i64, i64); 4] {
    let d = corner_offsets(roi.w, roi.h, params);
    let (x0, y0) = (roi.x as i64, roi.y as i64);
    let (x1, y1) = (x0 + roi.w as i64, y0 + roi.h as i64);
    [
        (x0 + d[0].0, y0 + d[0].1),
        (x1 + d[1].0, y0 + d[1].1),
        (x1 + d[2].0, y1 + d[2].1),
        (x0 + d[3].0, y1 + d[3].1),
    ]
}

/// Pixel offset → per-mille shift (`mul_div(px, 1000, size)`), as used when a
/// macro sets a corner (the caller's sign convention is kept: pass top-down
/// offsets to get screen shifts).
pub fn shift_from_pixels(w: usize, h: usize, dx: i64, dy: i64) -> (i32, i32) {
    let c = |v: i64, s: usize| {
        mul_div(v, 1000, s.max(1) as i64).clamp(-MAX_SHIFT as i64, MAX_SHIFT as i64) as i32
    };
    (c(dx, w), c(dy, h))
}

/// Change the style as the dialog does:
/// switching to Skew zeroes all x shifts, to Perspective all y shifts.
pub fn set_style(params: &DistortParams, style: DistortStyle) -> DistortParams {
    let mut p = params.clone();
    p.style = style;
    for s in p.shifts.iter_mut() {
        match style {
            DistortStyle::Skew => s.0 = 0,
            DistortStyle::Perspective => s.1 = 0,
            DistortStyle::Free => {}
        }
    }
    p
}

/// Twice the triangle area.
fn area2(a: (i64, i64), b: (i64, i64), c: (i64, i64)) -> i64 {
    (a.0 * (b.1 - c.1) + b.0 * (c.1 - a.1) + c.0 * (a.1 - b.1)).abs()
}

/// Corner drag with the style's constraint: move screen corner `idx` (0 TL,
/// 1 TR, 2 BR, 3 BL) to the screen per-mille shift `shift` (+y down).
/// Evaluated in the WA frame (WA index `3 − idx`, y negated).
///
/// * Skew: x is forced to 0; y is limited so a corner stays at least 1 ‰
///   short of passing the other corner of its column (e.g. TL: screen
///   `sy ≤ s_BL.y + 999`).
/// * Perspective: y is forced to 0; x limited the same way against the other
///   corner of the same row (TL `sx ≤ s_TR.x + 999`, TR `sx ≥ s_TL.x − 999`,
///   BL `sx ≤ s_BR.x + 999`, BR `sx ≥ s_BL.x − 999`).
/// * Free: the move is applied and rejected (old value kept) unless the quad
///   stays strictly convex (each of the four corner triangles smaller than the
///   sum of the other two) and correctly oriented.
pub fn move_corner(params: &DistortParams, idx: usize, shift: (i32, i32)) -> DistortParams {
    let mut p = params.clone();
    if idx > 3 {
        return p;
    }
    // WA frame: index 0..3 = BL, BR, TR, TL, +y up.
    let idx = 3 - idx;
    let (mut nx, mut ny) = (
        shift.0.clamp(-MAX_SHIFT, MAX_SHIFT),
        -shift.1.clamp(-MAX_SHIFT, MAX_SHIFT),
    );
    let s = to_wa_shifts(p.shifts);
    match p.style {
        DistortStyle::Skew => {
            nx = 0;
            match idx {
                0 if s[3].1 + 1000 <= ny => ny = s[3].1 + 999,
                1 if s[2].1 + 1000 <= ny => ny = s[2].1 + 999,
                2 if ny + 1000 <= s[1].1 => ny = s[1].1 - 999,
                3 if ny + 1000 <= s[0].1 => ny = s[0].1 - 999,
                _ => {}
            }
        }
        DistortStyle::Perspective => {
            ny = 0;
            match idx {
                0 if s[1].0 + 1000 <= nx => nx = s[1].0 + 999,
                1 if nx + 1000 <= s[0].0 => nx = s[0].0 - 999,
                2 if nx + 1000 <= s[3].0 => nx = s[3].0 - 999,
                3 if s[2].0 + 1000 <= nx => nx = s[2].0 + 999,
                _ => {}
            }
        }
        DistortStyle::Free => {
            let mut t = s;
            t[idx] = (nx, ny);
            let q = |i: usize| (t[i].0 as i64, t[i].1 as i64);
            let (x0, y0) = q(0);
            let (x1, y1) = (q(1).0 + 1000, q(1).1);
            let (x2, y2) = (q(2).0 + 1000, q(2).1 + 1000);
            let (x3, y3) = (q(3).0, q(3).1 + 1000);
            let (p0, p1, p2, p3) = ((x0, y0), (x1, y1), (x2, y2), (x3, y3));
            let t012 = area2(p0, p1, p2);
            let t013 = area2(p0, p1, p3);
            let t023 = area2(p0, p2, p3);
            let t123 = area2(p1, p2, p3);
            let ok = t012 < t013 + t123
                && t013 < t012 + t023
                && t023 < t013 + t123
                && t123 < t012 + t023
                && (x1 > x0 || x2 > x0)
                && (y2 > y0 || y3 > y0)
                && (x1 > x0 || x3 < x1)
                && (y2 > y1 || y3 > y1)
                && (x2 > x0 || x3 < x2)
                && (y2 > y0 || y2 > y1)
                && (x3 < x1 || x3 < x2)
                && (y3 > y0 || y3 > y1);
            if !ok {
                return p;
            }
        }
    }
    let mut wa = s;
    wa[idx] = (nx, ny);
    p.shifts = to_wa_shifts(wa);
    p
}

/// Bounding box of the distorted quad: `(x, y, w, h)` in image coordinates
/// (may be negative / extend past the image). This is the output fragment
/// rectangle. `w`/`h` are 0 for a degenerate quad.
pub fn output_bounds(roi: Rect, params: &DistortParams) -> (i64, i64, usize, usize) {
    let d = corner_offsets(roi.w, roi.h, params);
    let minx = d[3].0.min(d[0].0);
    let maxx = d[1].0.max(d[2].0);
    let miny = d[0].1.min(d[1].1);
    let maxy = d[2].1.max(d[3].1);
    let w = (roi.w as i64 + maxx - minx).max(0) as usize;
    let h = (roi.h as i64 + maxy - miny).max(0) as usize;
    (roi.x as i64 + minx, roi.y as i64 + miny, w, h)
}

// ---------------------------------------------------------------------------
// Mapping

#[derive(Clone, Copy, Debug, PartialEq)]
struct P2 {
    x: f64,
    y: f64,
}

/// `+1e100` / `-1e100`.
const FAR: f64 = 1e100;

/// Intersection of lines AB and CD. For parallel lines a
/// far point (1e100) along AB in the negative direction is returned.
fn intersect(a: P2, b: P2, c: P2, d: P2) -> P2 {
    let a1 = a.y - b.y;
    let b1 = b.x - a.x;
    let c1 = b.y * a.x - b.x * a.y;
    let a2 = c.y - d.y;
    let b2 = d.x - c.x;
    let c2 = c.x * d.y - d.x * c.y;
    let det = b2 * a1 - a2 * b1;
    if det != 0.0 {
        return P2 {
            x: (c2 * b1 - b2 * c1) / det,
            y: (a2 * c1 - c2 * a1) / det,
        };
    }
    let k = if b.x != a.x { a1 / (a.x - b.x) } else { FAR };
    let i = a.y - a.x * k;
    if (-1.0..=1.0).contains(&k) {
        P2 {
            x: -FAR,
            y: k * -FAR + i,
        }
    } else {
        P2 {
            x: (-FAR - i) / k,
            y: -FAR,
        }
    }
}

/// Truncation of a value that is meant to be an exact integer; values within
/// 1e-6 of an integer are snapped so that f64 rounding cannot turn `16·y`
/// into `16·y − 1`.
fn ftol(v: f64) -> Option<i64> {
    if !v.is_finite() || v.abs() > 9.0e15 {
        return None;
    }
    let r = v.round();
    Some(if (v - r).abs() < 1e-6 {
        r as i64
    } else {
        v.trunc() as i64
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sampler {
    Nearest,
    Horizontal,
    Vertical,
    Bilinear,
}

struct FreeGeom {
    p0: P2,
    p1: P2,
    p3: P2,
    v1: P2,
    v2: P2,
    /// (dx, dy) of P0−P3 with the smaller-magnitude one zeroed.
    e03: (i64, i64),
    /// (dx, dy) of P0−P1.
    e01: (i64, i64),
}

/// Precomputed inverse mapping for one `w × h` source rectangle.
struct Mapper {
    style: DistortStyle,
    w: i64,
    h: i64,
    /// Output bbox offset relative to the source rectangle origin.
    ox: i64,
    oy: i64,
    ow: i64,
    oh: i64,
    /// Skew: per column (top, height); Perspective: per row (left, width).
    table: Vec<(i64, i64)>,
    free: Option<FreeGeom>,
}

impl Mapper {
    fn new(w: usize, h: usize, params: &DistortParams) -> Self {
        let d = wa_offsets(w, h, params);
        let (wi, hi) = (w as i64, h as i64);
        let ox = d[3].0.min(d[0].0);
        let oy = d[0].1.min(d[1].1);
        let ow = wi + d[1].0.max(d[2].0) - ox;
        let oh = hi + d[2].1.max(d[3].1) - oy;
        let mut m = Mapper {
            style: params.style,
            w: wi,
            h: hi,
            ox,
            oy,
            ow,
            oh,
            table: Vec::new(),
            free: None,
        };
        match params.style {
            DistortStyle::Skew => {
                // Skew: dy relative to min(d0y, d1y); table j = 0..=w.
                let e: Vec<i64> = d.iter().map(|v| v.1 - oy).collect();
                m.table = (0..=wi)
                    .map(|j| {
                        let top = e[1] + mul_div(e[0] - e[1], wi - j, wi);
                        let bot = hi + mul_div(e[3] - e[2], wi - j, wi) + e[2];
                        (top, if bot == top { 1 } else { bot - top })
                    })
                    .collect();
            }
            DistortStyle::Perspective => {
                // Perspective: dx relative to min(d3x, d0x); table i = 0..=h.
                let e: Vec<i64> = d.iter().map(|v| v.0 - ox).collect();
                m.table = (0..=hi)
                    .map(|i| {
                        let left = e[3] + mul_div(e[0] - e[3], hi - i, hi);
                        let right = wi + mul_div(e[1] - e[2], hi - i, hi) + e[2];
                        (left, if right == left { 1 } else { right - left })
                    })
                    .collect();
            }
            DistortStyle::Free => {
                // Free: corners in 1/16 px relative to the source origin.
                let p = |x: i64, y: i64| P2 {
                    x: (x * 16) as f64,
                    y: (y * 16) as f64,
                };
                let p0 = p(d[0].0, d[0].1);
                let p1 = p(d[1].0 + wi, d[1].1);
                let p2 = p(d[2].0 + wi, d[2].1 + hi);
                let p3 = p(d[3].0, d[3].1 + hi);
                let v1 = intersect(p0, p1, p2, p3);
                let v2 = intersect(p0, p3, p2, p1);
                let mut e03 = ((p0.x - p3.x) as i64, (p0.y - p3.y) as i64);
                if e03.1.abs() < e03.0.abs() {
                    e03.1 = 0;
                } else {
                    e03.0 = 0;
                }
                let mut e01 = ((p0.x - p1.x) as i64, (p0.y - p1.y) as i64);
                if e01.0.abs() > e01.1.abs() {
                    e01.1 = 0;
                } else {
                    e01.0 = 0;
                }
                m.free = Some(FreeGeom {
                    p0,
                    p1,
                    p3,
                    v1,
                    v2,
                    e03,
                    e01,
                });
            }
        }
        m
    }

    fn sampler(&self, interpolate: bool) -> Sampler {
        match (interpolate, self.style) {
            (false, _) => Sampler::Nearest,
            (true, DistortStyle::Skew) => Sampler::Vertical,
            (true, DistortStyle::Perspective) => Sampler::Horizontal,
            (true, DistortStyle::Free) => Sampler::Bilinear,
        }
    }

    /// Output pixel `(x, v)` relative to the source rectangle's WA origin
    /// (bottom-left pixel, `v` counted upwards) → source position in 1/16 px
    /// in the same frame, or `None` for a transparent pixel.
    fn map(&self, x: i64, y: i64) -> Option<(i64, i64)> {
        match self.style {
            DistortStyle::Skew => {
                // Skew: column x = source column, r = row in the bbox.
                let r = y - self.oy;
                if !(0..self.w).contains(&x) || !(0..self.oh).contains(&r) {
                    return None;
                }
                let (top, ht) = self.table[x as usize];
                let sy = (r - top) as i128 * (self.h * 16) as i128 / ht as i128;
                Some((x * 16, sy.clamp(i64::MIN as i128, i64::MAX as i128) as i64))
            }
            DistortStyle::Perspective => {
                // Perspective: row r = source row, c = column in the bbox.
                let c = x - self.ox;
                if !(0..self.h).contains(&y) || !(0..self.ow).contains(&c) {
                    return None;
                }
                let (left, wd) = self.table[y as usize];
                let sx = (c - left) as i128 * (self.w * 16) as i128 / wd as i128;
                Some((sx.clamp(i64::MIN as i128, i64::MAX as i128) as i64, y * 16))
            }
            DistortStyle::Free => {
                let g = self.free.as_ref()?;
                let q = P2 {
                    x: (x * 16) as f64,
                    y: (y * 16) as f64,
                };
                let inside = |i: P2, a: P2, b: P2| {
                    a.x.min(b.x) - 15.0 <= i.x
                        && i.x <= a.x.max(b.x) + 15.0
                        && a.y.min(b.y) - 15.0 <= i.y
                        && i.y <= a.y.max(b.y) + 15.0
                };
                // Through V1 onto the left edge P0–P3 → source y.
                let i1 = intersect(q, g.v1, g.p0, g.p3);
                if !inside(i1, g.p0, g.p3) {
                    return None;
                }
                let h16 = (self.h * 16) as f64;
                let sy = if g.e03.0 != 0 {
                    (g.p0.x - i1.x) * h16 / g.e03.0 as f64
                } else {
                    (g.p0.y - i1.y) * h16 / g.e03.1 as f64
                };
                let sy = ftol(sy)?;
                // Through V2 onto the top edge P0–P1 → source x.
                let i2 = intersect(q, g.v2, g.p0, g.p1);
                if !inside(i2, g.p0, g.p1) {
                    return None;
                }
                let w16 = (self.w * 16) as f64;
                let sx = if g.e01.0 != 0 {
                    (g.p0.x - i2.x) * w16 / g.e01.0 as f64
                } else {
                    (g.p0.y - i2.y) * w16 / g.e01.1 as f64
                };
                Some((ftol(sx)?, sy))
            }
        }
    }
}

/// Inverse mapping of the distortion for a `w × h` selection: output pixel
/// `(x, y)` (top-down, relative to the selection's top-left pixel, may be
/// negative) → source position in **1/16 pixel**, or `None` for a
/// transparent pixel (outside the quad for Free, outside the bounding box /
/// table range for Skew and Perspective).
///
/// The mapping works bottom-up: it computes `sv16` = rows counted upward
/// from the bottom row and samples row `sv16 >> 4`, interpolating toward
/// the row *above*. The returned y is that position flipped to top-down,
/// `sy16 = 16·(h − 1) − sv16`, so the sampled row is `h − 1 − (sv16 >> 4)`
/// (not `sy16 >> 4` when the fraction is nonzero). x is returned unchanged.
/// Positions outside `0..w × 0..h` sample nothing (transparent).
pub fn distort_map(
    w: usize,
    h: usize,
    params: &DistortParams,
    x: i64,
    y: i64,
) -> Option<(i64, i64)> {
    if w == 0 || h == 0 {
        return None;
    }
    let hi = h as i64;
    let (sx, sv) = Mapper::new(w, h, params).map(x, hi - 1 - y)?;
    Some((sx, 16 * (hi - 1) - sv))
}

/// Bilinear weight table: `T[i][j] = 256·i·j / 225`, `i, j` = 0..15.
fn weight(i: i64, j: i64) -> u32 {
    // T[15][15] = 256, not clamped to a byte (255): an unshifted sample is an
    // exact copy rather than (p·255)>>8, one level darker.
    (256 * i * j / 225) as u32
}

/// Source sampling (nearest, horizontal, vertical or bilinear). `sx`, `sy`
/// in 1/16 px in the WA frame (origin = bottom-left pixel of the ROI, y up). Integer
/// part must lie inside the ROI, else transparent. The neighbor past the
/// last column (right) / last WA row (top on screen) is replaced by the last
/// one with fraction 0.
fn sample(src: &Image, roi: Rect, sx: i64, sy: i64, s: Sampler) -> Option<Rgb> {
    let (w, h) = (roi.w as i64, roi.h as i64);
    let (x0, y0) = (sx >> 4, sy >> 4);
    if !(0..w).contains(&x0) || !(0..h).contains(&y0) {
        return None;
    }
    let (mut fx, mut fy) = (sx & 15, sy & 15);
    let x1 = if x0 >= w - 1 {
        fx = 0;
        x0
    } else {
        x0 + 1
    };
    let y1 = if y0 >= h - 1 {
        fy = 0;
        y0
    } else {
        y0 + 1
    };
    // WA row y (0 = bottom) → top-down image row.
    let px = |x: i64, y: i64| src.get(roi.x + x as usize, roi.y + (h - 1 - y) as usize);
    let lerp15 = |a: Rgb, b: Rgb, f: i64| -> Rgb {
        let mut o = [0u8; 3];
        for c in 0..3 {
            o[c] = ((a[c] as i64 * (15 - f) + b[c] as i64 * f) / 15) as u8;
        }
        o
    };
    Some(match s {
        Sampler::Nearest => px(x0, y0),
        Sampler::Horizontal => lerp15(px(x0, y0), px(x1, y0), fx),
        Sampler::Vertical => lerp15(px(x0, y0), px(x0, y1), fy),
        Sampler::Bilinear => {
            let w00 = weight(15 - fx, 15 - fy);
            let w10 = weight(fx, 15 - fy);
            let w11 = weight(fx, fy);
            let w01 = weight(15 - fx, fy);
            let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x1, y1), px(x0, y1));
            // `(Σ p·w) >> 8`, clamped to 255 (see `weight`).
            let mut o = [0u8; 3];
            for k in 0..3 {
                let v =
                    a[k] as u32 * w00 + b[k] as u32 * w10 + c[k] as u32 * w11 + d[k] as u32 * w01;
                o[k] = (v >> 8).min(255) as u8;
            }
            o
        }
    })
}

/// Distort over a caller-given output rectangle `(out_x, out_y, out_w,
/// out_h)` in image coordinates (may be negative / exceed the image). Returns
/// a [`Fragment`] whose alpha is 255 where the distortion produces a pixel and 0
/// where it is transparent. `None` for an empty ROI or output, or an output
/// over `MAX_PIXELS`.
pub fn distort_rect(
    src: &Image,
    roi: Rect,
    params: &DistortParams,
    out_x: i64,
    out_y: i64,
    out_w: usize,
    out_h: usize,
) -> Option<Fragment> {
    let roi = clamp_roi(roi, src.w, src.h)?;
    if out_w == 0 || out_h == 0 || out_w.checked_mul(out_h)? > MAX_PIXELS {
        return None;
    }
    let m = Mapper::new(roi.w, roi.h, params);
    let smp = m.sampler(params.interpolate);
    let mut img = Image::new(out_w, out_h, [0; 3]);
    let mut alpha = Mask::empty(out_w, out_h);
    for j in 0..out_h {
        // Top-down output row → WA row relative to the ROI's bottom row.
        let y = roi.y as i64 + roi.h as i64 - 1 - (out_y + j as i64);
        for i in 0..out_w {
            let x = out_x + i as i64 - roi.x as i64;
            if let Some(c) = m
                .map(x, y)
                .and_then(|(sx, sy)| sample(src, roi, sx, sy, smp))
            {
                img.set(i, j, c);
                alpha.set(i, j, 255);
            }
        }
    }
    Some(Fragment {
        x: out_x,
        y: out_y,
        img,
        alpha,
    })
}

/// The full result: the distorted selection as a floating fragment over
/// the bounding box of the new quad ([`output_bounds`]).
pub fn distort_fragment(src: &Image, roi: Rect, params: &DistortParams) -> Option<Fragment> {
    let roi = clamp_roi(roi, src.w, src.h)?;
    let (x, y, w, h) = output_bounds(roi, params);
    distort_rect(src, roi, params, x, y, w, h)
}

/// Transformation → Deformations → Distort, ROI-limited: returns a copy of
/// `src` where every ROI pixel is replaced by the distorted fragment's pixel;
/// ROI pixels the fragment does not cover keep the source pixel (or get
/// `params.background`). Parts of the fragment outside the ROI are dropped —
/// use [`distort_fragment`] for the full result.
pub fn distort(src: &Image, roi: Rect, params: &DistortParams) -> Image {
    let mut out = src.clone();
    let Some(r) = clamp_roi(roi, src.w, src.h) else {
        return out;
    };
    let Some(f) = distort_rect(src, r, params, r.x as i64, r.y as i64, r.w, r.h) else {
        return out;
    };
    for j in 0..r.h {
        for i in 0..r.w {
            if f.alpha.get(i, j) != 0 {
                out.set(r.x + i, r.y + j, f.img.get(i, j));
            } else if let Some(bg) = params.background {
                out.set(r.x + i, r.y + j, bg);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::deform::common::{gradient, outside_unchanged};

    fn rect(x: usize, y: usize, w: usize, h: usize) -> Rect {
        Rect { x, y, w, h }
    }

    fn all_styles() -> [DistortStyle; 3] {
        [
            DistortStyle::Skew,
            DistortStyle::Perspective,
            DistortStyle::Free,
        ]
    }

    fn sample_params(style: DistortStyle, interpolate: bool) -> DistortParams {
        DistortParams {
            style,
            shifts: [(100, -80), (-150, 120), (90, 60), (-70, -100)],
            interpolate,
            background: None,
        }
    }

    #[test]
    fn mul_div_rounds_half_away() {
        assert_eq!(mul_div(5, 1, 10), 1);
        assert_eq!(mul_div(4, 1, 10), 0);
        assert_eq!(mul_div(-5, 1, 10), -1);
        assert_eq!(mul_div(150, 7, 1000), 1);
        assert_eq!(mul_div(1, 1, 0), -1);
    }

    #[test]
    fn weight_table_values() {
        assert_eq!(weight(15, 15), 256);
        assert_eq!(weight(1, 1), 1);
        assert_eq!(weight(8, 8), 72);
        assert_eq!(weight(0, 15), 0);
    }

    #[test]
    fn identity_at_zero_shift() {
        let src = gradient(23, 17);
        let roi = rect(2, 3, 15, 11);
        for style in all_styles() {
            for interp in [false, true] {
                let p = DistortParams {
                    style,
                    interpolate: interp,
                    ..Default::default()
                };
                assert_eq!(distort(&src, roi, &p).px, src.px, "{style:?} {interp}");
                let f = distort_fragment(&src, roi, &p).unwrap();
                assert_eq!((f.x, f.y, f.img.w, f.img.h), (2, 3, 15, 11));
            }
        }
    }

    #[test]
    fn deterministic_and_outside_unchanged() {
        let src = gradient(40, 30);
        let roi = rect(5, 4, 25, 20);
        for style in all_styles() {
            for interp in [false, true] {
                let p = sample_params(style, interp);
                let a = distort(&src, roi, &p);
                let b = distort(&src, roi, &p);
                assert_eq!(a.px, b.px);
                assert!(outside_unchanged(&src, &a, roi));
                assert_ne!(a.px, src.px, "{style:?} {interp} changed nothing");
            }
        }
    }

    #[test]
    fn tiny_and_edge_no_panic() {
        for (w, h) in [(1, 1), (1, 7), (7, 1), (2, 2)] {
            let src = gradient(w, h);
            for style in all_styles() {
                for interp in [false, true] {
                    let mut p = sample_params(style, interp);
                    let _ = distort(&src, rect(0, 0, w, h), &p);
                    let _ = distort(&src, rect(w - 1, h - 1, 5, 5), &p);
                    let _ = distort(&src, rect(w, h, 3, 3), &p);
                    let _ = distort(&src, rect(0, 0, 0, 0), &p);
                    let _ = distort_fragment(&src, rect(0, 0, w, h), &p);
                    p.shifts = [(i32::MAX, i32::MIN); 4];
                    let _ = distort(&src, rect(0, 0, w, h), &p);
                    p.shifts = [(i32::MIN, i32::MAX), (i32::MAX, 0), (0, i32::MIN), (5, 5)];
                    let _ = distort(&src, rect(0, 0, w, h), &p);
                    let _ = distort_fragment(&src, rect(0, 0, w, h), &p);
                }
            }
        }
    }

    #[test]
    fn perspective_known_values() {
        // TL moved right by 20 % on a 100×100 rect: row 0 runs 20..100.
        let p = DistortParams {
            style: DistortStyle::Perspective,
            shifts: [(200, 0), (0, 0), (0, 0), (0, 0)],
            ..Default::default()
        };
        assert_eq!(distort_map(100, 100, &p, 20, 0), Some((0, 0)));
        assert_eq!(distort_map(100, 100, &p, 60, 0), Some((800, 0)));
        assert_eq!(distort_map(100, 100, &p, 19, 0), Some((-20, 0)));
        // Row 50: left = mul_div(20, 50, 100) = 10, width 90.
        assert_eq!(distort_map(100, 100, &p, 10, 50), Some((0, 800)));
        assert_eq!(
            distort_map(100, 100, &p, 55, 50),
            Some((45 * 1600 / 90, 800))
        );
    }

    #[test]
    fn skew_known_values() {
        // TR moved up by 10 % on 100×50: bbox starts 5 px above.
        let p = DistortParams {
            style: DistortStyle::Skew,
            shifts: [(0, 0), (0, -100), (0, 0), (0, 0)],
            ..Default::default()
        };
        assert_eq!(output_bounds(rect(10, 10, 100, 50), &p), (10, 5, 100, 55));
        // Column 0: top = 5 (relative to bbox), height 50 → row y=0 maps to 0.
        assert_eq!(distort_map(100, 50, &p, 0, 0), Some((0, 0)));
        assert_eq!(distort_map(100, 50, &p, 0, -1), Some((0, -16)));
        // Bottom-up: column 99 has WA top 0, height 50+5+mul_div(-5,1,100)=55;
        // screen row −5 is WA row r = 54 → sv16 = 54·800/55 = 785 (trunc),
        // i.e. 1/16 px above the top row → top-down −1.
        assert_eq!(distort_map(100, 50, &p, 99, -5), Some((99 * 16, -1)));
    }

    #[test]
    fn free_scale_known_values() {
        // Quad scaled ×2 (TR, BR, BL pushed out): pure scaling.
        let p = DistortParams {
            shifts: [(0, 0), (1000, 0), (1000, 1000), (0, 1000)],
            ..Default::default()
        };
        // Scaling is about the WA (bottom-left) origin: screen row 2 is WA
        // row 17 of the 20-row bbox → sv16 = 136 (8.5 rows) → top-down 144−136.
        assert_eq!(distort_map(10, 10, &p, 2, 2), Some((16, 8)));
        assert_eq!(distort_map(10, 10, &p, 3, 5), Some((24, 32)));
        assert_eq!(distort_map(10, 10, &p, -2, 0), None);
        assert_eq!(output_bounds(rect(0, 0, 10, 10), &p), (0, 0, 20, 20));
    }

    #[test]
    fn wa_orientation_of_shifts() {
        // Screen TL is WA index 3, +y down on screen = −(WA y shift).
        let s = [(1, 2), (3, 4), (5, 6), (7, 8)];
        assert_eq!(to_wa_shifts(s), [(7, -8), (5, -6), (3, -4), (1, -2)]);
        assert_eq!(to_wa_shifts(to_wa_shifts(s)), s);
        let p = DistortParams {
            shifts: [(0, 100), (0, 0), (0, 0), (0, 0)],
            ..Default::default()
        };
        // TL moved down by 10 % → screen corner offset +1 px on a 10×10 rect.
        assert_eq!(corner_offsets(10, 10, &p)[0], (0, 1));
        assert_eq!(corners(rect(0, 0, 10, 10), &p)[0], (0, 1));
        // Nearest sampling of a 1-px-wide vertical stripe image: rows map in order.
        let mut src = Image::new(1, 4, [0; 3]);
        for y in 0..4 {
            src.set(0, y, [y as u8 * 10, 0, 0]);
        }
        let id = DistortParams {
            interpolate: false,
            ..Default::default()
        };
        assert_eq!(distort(&src, rect(0, 0, 1, 4), &id).px, src.px);
    }

    #[test]
    fn free_vanishing_point_is_not_homography() {
        // Top edge shrunk symmetrically: the left-edge parameter is linear.
        let p = DistortParams {
            shifts: [(250, 0), (-250, 0), (0, 0), (0, 0)],
            ..Default::default()
        };
        // Midpoint of the left edge (x = 25+... ) maps to source row h/2.
        let (w, h) = (100usize, 100usize);
        // Left edge from (25,0) to (0,100); at y = 50 it is at x = 12.5.
        let r = distort_map(w, h, &p, 13, 50).unwrap();
        assert_eq!(r.1, 800);
        // Center column maps to the center column.
        assert_eq!(distort_map(w, h, &p, 50, 50).unwrap().0, 800);
    }

    #[test]
    fn move_corner_constraints() {
        let p = DistortParams {
            style: DistortStyle::Skew,
            ..Default::default()
        };
        let q = move_corner(&p, 0, (300, 1500));
        assert_eq!(q.shifts[0], (0, 999));
        let q = move_corner(&p, 2, (5, -1200));
        assert_eq!(q.shifts[2], (0, -999));
        let p = set_style(&p, DistortStyle::Perspective);
        let q = move_corner(&p, 1, (-1500, 40));
        assert_eq!(q.shifts[1], (-999, 0));
        let q = move_corner(&p, 3, (1000, 0));
        assert_eq!(q.shifts[3], (999, 0));
        // Free: folding TL past BR is rejected, a modest move accepted.
        let p = DistortParams::default();
        assert_eq!(move_corner(&p, 0, (1500, 1500)).shifts[0], (0, 0));
        assert_eq!(move_corner(&p, 0, (100, 50)).shifts[0], (100, 50));
        assert_eq!(set_style(&q, DistortStyle::Skew).shifts[3], (0, 0));
    }

    #[test]
    fn fragment_extends_beyond_roi() {
        let src = gradient(30, 30);
        let p = DistortParams {
            shifts: [(-200, -200), (200, -200), (200, 200), (-200, 200)],
            ..Default::default()
        };
        let f = distort_fragment(&src, rect(10, 10, 10, 10), &p).unwrap();
        assert_eq!((f.x, f.y, f.img.w, f.img.h), (8, 8, 14, 14));
        assert_eq!(f.alpha.get(0, 0), 255);
        assert_eq!(shift_from_pixels(10, 10, -2, 3), (-200, 300));
    }
}
