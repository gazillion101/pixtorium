//! Transformation → Deformations → Rubber.
//!
//! Interactive "rubber sheet" drag: the user Shift+drags a point inside the
//! selection from `from` to `to`; the selection boundary stays fixed and the
//! inside stretches like rubber. The dialog ("Rubber deformations":
//! *Preview*, *View grid*, *Interpolate*) keeps the grabbed point and the
//! drag in per-mille of the selection width/height, plus `Interpolate`
//! (default on).
//!
//! Inverse mapping (dst → src, 1/16-pixel fixed point, ROI-relative):
//!
//! ```text
//! c  = clamp(from, 1, w-1) + D             (D = to − from, clamped, see below)
//! X[i] = mul_div(4096, a², (c−i)² + a²),   a = i if i <= c else i − w,  X[0] = 0
//! sx16 = x16 + mul_div(mul_div(−16·Dx, X[x], 4096), Y[y], 4096)
//! sy16 = y16 + mul_div(mul_div(−16·Dy, Y[y], 4096), X[x], 4096)
//! ```
//!
//! Coordinates: the work area is bottom-up (row 0 = bottom of the picture),
//! so all tables, rounding and the 1/16 mapping run in bottom-up ROI-relative
//! coordinates (`y_wa = roi.y + roi.h − 1 − y`): the exactly fixed edges are
//! the ROI's left and **bottom**.
//! The public API (`from`, `to`, `map_pixel`) is top-down image pixels.
//!
//! For an elliptic selection the position is first stretched from the ellipse
//! chord to the full width/height and the displacement is scaled by
//! `chord_w(y)·chord_h(x) / (w·h)` (see [`RubberMap`]).

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::deform::common::clamp_roi;

/// Shape of the selection the rubber acts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RubberShape {
    /// Rectangle / whole image / any non-elliptic area.
    #[default]
    Rectangle,
    /// Elliptic selection inscribed in the ROI: uses the ellipse-stretched
    /// mapping. Pixels of the ROI outside the ellipse are left unchanged.
    Ellipse,
}

/// Parameters of Rubber. `from`/`to` are image pixel coordinates
/// (top-down, same space as the `Image`); they are rounded to integers.
#[derive(Clone, Debug, PartialEq)]
pub struct RubberParams {
    /// Grabbed point. Default (0, 0).
    pub from: (f64, f64),
    /// Point it is dragged to (from + drag). Default (0, 0) = no drag.
    pub to: (f64, f64),
    /// Selection shape.
    pub shape: RubberShape,
    /// "Interpolate" checkbox (default on): 4-tap bilinear with the 1/15
    /// weight table; off = nearest (floor of the 1/16 coordinate).
    pub interpolate: bool,
}

impl Default for RubberParams {
    fn default() -> Self {
        Self {
            from: (0.0, 0.0),
            to: (0.0, 0.0),
            shape: RubberShape::Rectangle,
            interpolate: true,
        }
    }
}

impl RubberParams {
    /// Build parameters from the per-mille representation (grabbed point
    /// `init` and drag `d`, as stored in settings and macros):
    /// `from = roi.xy + mul_div(roi.wh, init, 1000)`, `D = mul_div(roi.wh, d, 1000)`.
    pub fn from_permille(
        roi: Rect,
        init: (i64, i64),
        d: (i64, i64),
        shape: RubberShape,
        interpolate: bool,
    ) -> Self {
        let (w, h) = (roi.w as i64, roi.h as i64);
        let fx = roi.x as i64 + mul_div(w, init.0.clamp(-1_000_000, 1_000_000), 1000);
        let fy = roi.y as i64 + mul_div(h, init.1.clamp(-1_000_000, 1_000_000), 1000);
        let dx = mul_div(w, d.0.clamp(-1_000_000, 1_000_000), 1000);
        let dy = mul_div(h, d.1.clamp(-1_000_000, 1_000_000), 1000);
        Self {
            from: (fx as f64, fy as f64),
            to: ((fx + dx) as f64, (fy + dy) as f64),
            shape,
            interpolate,
        }
    }
}

/// `a·b/c` with a 64-bit intermediate, rounded half away from zero; `-1`
/// when `c == 0`.
fn mul_div(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return -1;
    }
    let p = a as i128 * b as i128;
    let neg = (p < 0) != (c < 0);
    let (pa, ca) = (p.unsigned_abs(), (c as i128).unsigned_abs());
    let q = ((pa + ca / 2) / ca) as i128;
    let q = if neg { -q } else { q };
    q.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// f64 pixel coordinate → integer, NaN-safe and bounded.
fn to_int(v: f64) -> i64 {
    if v.is_nan() {
        0
    } else {
        v.round().clamp(-(1i64 << 40) as f64, (1i64 << 40) as f64) as i64
    }
}

/// Drag limit (applied in per-mille units on every mouse move and when a
/// macro sets the parameters): `f` is clamped to `[0, n]`, a positive shift
/// to `min(D, f, (n−f)/2)`, a negative one to `max(D, f−n, −f/2)`. It keeps
/// the mapping monotonic (no fold-over).
fn clamp_drag(f: i64, d: i64, n: i64) -> (i64, i64) {
    let f = f.clamp(0, n);
    let d = if d > 0 {
        d.min(f).min((n - f) / 2)
    } else if d < 0 {
        d.max(f - n).max(-(f / 2))
    } else {
        0
    };
    (f, d)
}

/// The rubber inverse mapping for one ROI (precomputed tables).
#[derive(Clone, Debug)]
pub struct RubberMap {
    roi: Rect,
    w: i64,
    h: i64,
    /// X[i], i in 0..w: influence 0..4096.
    xt: Vec<i64>,
    /// Y[j], j in 0..=h.
    yt: Vec<i64>,
    /// Ellipse: width of the ellipse at row j (0..=h).
    row_w: Vec<i64>,
    /// Ellipse: height of the ellipse at column i (0..w).
    col_h: Vec<i64>,
    /// −16·D.
    mx: i64,
    my: i64,
    shape: RubberShape,
    /// Target point c (ROI-relative) after clamping, for tests/inspection.
    pub target: (i64, i64),
}

impl RubberMap {
    /// Build the tables. `roi` must be non-empty (callers clamp it first).
    pub fn new(roi: Rect, p: &RubberParams) -> Self {
        let (w, h) = (roi.w as i64, roi.h as i64);
        // All maths in bottom-up work-area coordinates, ROI-relative: row 0 = ROI bottom.
        // y_wa_rel = (roi.y + h - 1) - y_image.
        let ybot = roi.y as i64 + h - 1;
        let (fx, fy) = (to_int(p.from.0) - roi.x as i64, ybot - to_int(p.from.1));
        let (tx, ty) = (to_int(p.to.0) - roi.x as i64, ybot - to_int(p.to.1));
        let (fx, dx) = clamp_drag(fx, tx - fx, w);
        let (fy, dy) = clamp_drag(fy, ty - fy, h);
        // Grabbed point clamped to [1, n-1] (then to n-1 if n-1 < 1).
        let cl = |f: i64, n: i64| if n > f.max(1) { f.max(1) } else { n - 1 };
        let cx = cl(fx, w) + dx;
        let cy = cl(fy, h) + dy;
        let infl = |i: i64, c: i64, n: i64| -> i64 {
            let a = if c >= i { i } else { i - n };
            let a2 = a * a;
            mul_div(0x1000, a2, (c - i) * (c - i) + a2)
        };
        // sqrt(max(0, 1 + 4·(n/2 − t)(t − n/2)/n²))·scale, truncated.
        let chord = |t: i64, n: i64, scale: i64| -> i64 {
            let half = n / 2;
            let v = ((half - t) * (t - half)) as f64 / ((n as f64) * (n as f64)) * 4.0 + 1.0;
            (v.max(0.0).sqrt() * scale as f64).trunc() as i64
        };
        let ell = p.shape == RubberShape::Ellipse;
        let mut xt = vec![0i64; w as usize + 1];
        let mut col_h = vec![0i64; w as usize + 1];
        for i in 1..w {
            xt[i as usize] = infl(i, cx, w);
            if ell {
                col_h[i as usize] = chord(i, w, h);
            }
        }
        let mut yt = vec![0i64; h as usize + 1];
        let mut row_w = vec![0i64; h as usize + 1];
        for j in 1..=h {
            yt[j as usize] = infl(j, cy, h);
            if ell {
                row_w[j as usize] = chord(j, h, w);
            }
        }
        Self {
            roi,
            w,
            h,
            xt,
            yt,
            row_w,
            col_h,
            mx: -dx * 16,
            my: -dy * 16,
            shape: p.shape,
            target: (cx, cy),
        }
    }

    /// Inverse mapping in ROI-relative 1/16-pixel coordinates (rectangle or
    /// ellipse). Returns `None` for an ellipse-mode position outside the
    /// ellipse (the pixel is left as it is).
    pub fn map16(&self, x16: i64, y16: i64) -> Option<(i64, i64)> {
        let (w, h) = (self.w, self.h);
        if x16 < 0 || x16 >= w * 16 || y16 < 0 || y16 >= h * 16 {
            return Some((x16, y16));
        }
        let (xi, yi) = ((x16 >> 4) as usize, (y16 >> 4) as usize);
        match self.shape {
            RubberShape::Rectangle => {
                let (xv, yv) = (self.xt[xi], self.yt[yi]);
                let sx = x16 + mul_div(mul_div(self.mx, xv, 4096), yv, 4096);
                let sy = y16 + mul_div(mul_div(self.my, yv, 4096), xv, 4096);
                Some((sx, sy))
            }
            RubberShape::Ellipse => {
                let ew = self.row_w[yi];
                let eh = self.col_h[xi];
                // (ew − w)/2: C division (truncation toward zero).
                let u = if ew != 0 {
                    mul_div((x16 >> 4) + (ew - w) / 2, w, ew)
                } else {
                    0
                };
                let v = if eh != 0 {
                    mul_div((y16 >> 4) + (eh - h) / 2, h, eh)
                } else {
                    0
                };
                if u < 0 || u >= w || v < 0 || v >= h {
                    return None;
                }
                let (xv, yv) = (self.xt[u as usize], self.yt[v as usize]);
                let (k, d) = (ew * eh, w * h);
                let sx = x16 + mul_div(mul_div(mul_div(self.mx, xv, 4096), yv, 4096), k, d);
                let sy = y16 + mul_div(mul_div(mul_div(self.my, yv, 4096), xv, 4096), k, d);
                Some((sx, sy))
            }
        }
    }

    /// Inverse mapping for destination pixel `(x, y)` in image coordinates:
    /// source position in image pixels (1/16 resolution). `None` = pixel not
    /// processed (outside the ROI or outside the ellipse).
    pub fn map_pixel(&self, x: i64, y: i64) -> Option<(f64, f64)> {
        let (rx, ry) = (x - self.roi.x as i64, y - self.roi.y as i64);
        if rx < 0 || ry < 0 || rx >= self.w || ry >= self.h {
            return None;
        }
        let jr = self.h - 1 - ry; // WA (bottom-up) ROI-relative row
        let (sx, sy) = self.map16(rx * 16, jr * 16)?;
        Some((
            self.roi.x as f64 + sx as f64 / 16.0,
            self.roi.y as f64 + (self.h - 1) as f64 - sy as f64 / 16.0,
        ))
    }
}

/// Inverse mapping dst → src for one pixel (builds the tables; use
/// [`RubberMap`] for many pixels). Image coordinates in and out.
pub fn rubber_inverse_map(
    src_w: usize,
    src_h: usize,
    roi: Rect,
    params: &RubberParams,
    x: i64,
    y: i64,
) -> Option<(f64, f64)> {
    let roi = clamp_roi(roi, src_w, src_h)?;
    RubberMap::new(roi, params).map_pixel(x, y)
}

/// Bilinear weight table: `T[a][b] = a·b·256/225` (a, b in 0..16).
fn weight(a: u32, b: u32) -> u32 {
    // T[15][15] = 256, not clamped to a byte: 255 would darken every
    // exactly-aligned sample by one level (255·v >> 8).
    a * b * 256 / 225
}

/// Rubber (Transformation → Deformations → Rubber). Returns a full-size
/// copy of `src`; only ROI pixels change. Source positions (1/16 px) whose
/// integer part falls outside the ROI leave the pixel unchanged.
pub fn rubber(src: &Image, roi: Rect, params: &RubberParams) -> Image {
    let mut out = src.clone();
    let Some(roi) = clamp_roi(roi, src.w, src.h) else {
        return out;
    };
    let map = RubberMap::new(roi, params);
    let (w, h) = (roi.w as i64, roi.h as i64);
    let (iw, ih) = (src.w as i64, src.h as i64);
    // Work-area (bottom-up) absolute row of the ROI's bottom row.
    let wa_y0 = ih - (roi.y as i64 + h);
    for y in 0..h {
        for x in 0..w {
            let Some((sx, sy)) = map.map16(x * 16, y * 16) else {
                continue;
            };
            let (x0, y0) = (sx >> 4, sy >> 4);
            // The source must lie in the selection's bounding rectangle (the ROI).
            if x0 < 0 || y0 < 0 || x0 >= w || y0 >= h {
                continue;
            }
            let (ax, ay) = (roi.x as i64 + x0, wa_y0 + y0);
            let px = if params.interpolate {
                bilinear(src, ax, ay, (sx & 15) as u32, (sy & 15) as u32, iw, ih)
            } else {
                src.get(ax.min(iw - 1) as usize, (ih - 1 - ay.min(ih - 1)) as usize)
            };
            let dy = wa_y0 + y; // WA row of the destination
            out.set((roi.x as i64 + x) as usize, (ih - 1 - dy) as usize, px);
        }
    }
    out
}

/// 4-tap bilinear with the 1/15 table; at the last image
/// column/row the fraction is zeroed and the neighbor is the pixel itself.
/// `ax`, `ay` are work-area coordinates (bottom-up): the `y+1` neighbor is the
/// image row above; the clamp is at the top image row (work-area row H-1).
fn bilinear(src: &Image, ax: i64, ay: i64, fx: u32, fy: u32, iw: i64, ih: i64) -> Rgb {
    let get = |x: i64, y: i64| src.get(x as usize, (ih - 1 - y) as usize);
    let (x0, x1, fx) = if ax >= iw - 1 {
        (iw - 1, iw - 1, 0)
    } else {
        (ax, ax + 1, fx)
    };
    let (y0, y1, fy) = if ay >= ih - 1 {
        (ih - 1, ih - 1, 0)
    } else {
        (ay, ay + 1, fy)
    };
    let w00 = weight(15 - fx, 15 - fy);
    let w10 = weight(fx, 15 - fy);
    let w11 = weight(fx, fy);
    let w01 = weight(15 - fx, fy);
    let p00 = get(x0, y0);
    let p10 = get(x1, y0);
    let p11 = get(x1, y1);
    let p01 = get(x0, y1);
    let mut o = [0u8; 3];
    for c in 0..3 {
        let s =
            w00 * p00[c] as u32 + w10 * p10[c] as u32 + w11 * p11[c] as u32 + w01 * p01[c] as u32;
        o[c] = (s >> 8).min(255) as u8;
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::deform::common::{gradient, outside_unchanged};

    fn r(x: usize, y: usize, w: usize, h: usize) -> Rect {
        Rect { x, y, w, h }
    }

    fn drag(from: (f64, f64), to: (f64, f64)) -> RubberParams {
        RubberParams {
            from,
            to,
            ..Default::default()
        }
    }

    #[test]
    fn muldiv_rounding() {
        assert_eq!(mul_div(3, 1, 2), 2);
        assert_eq!(mul_div(-3, 1, 2), -2);
        assert_eq!(mul_div(5, 5, 0), -1);
        assert_eq!(mul_div(4096, 4, 8), 2048);
    }

    #[test]
    fn weight_table_values() {
        assert_eq!(weight(1, 1), 1);
        assert_eq!(weight(15, 8), 136);
        assert_eq!(weight(15, 15), 256); // not clamped to a byte (255)
        assert_eq!(weight(0, 15), 0);
    }

    #[test]
    fn drag_clamp() {
        assert_eq!(clamp_drag(20, 70, 100), (20, 20));
        assert_eq!(clamp_drag(60, 70, 100), (60, 20));
        assert_eq!(clamp_drag(20, -50, 100), (20, -10));
        assert_eq!(clamp_drag(90, -50, 100), (90, -10));
        assert_eq!(clamp_drag(150, 0, 100), (100, 0));
    }

    #[test]
    fn influence_table() {
        // w = 10, target column 4, no drag.
        let m = RubberMap::new(r(0, 0, 10, 10), &drag((4.0, 4.0), (4.0, 4.0)));
        assert_eq!(m.xt[0], 0);
        assert_eq!(m.xt[4], 4096);
        assert_eq!(m.xt[2], 2048);
        assert_eq!(m.xt[7], 2048); // a = 7 - 10 = -3, (4-7)^2 = 9
        assert_eq!(m.xt[9], mul_div(4096, 1, 25 + 1));
    }

    #[test]
    fn target_maps_to_from() {
        let roi = r(2, 3, 40, 30);
        let p = drag((12.0, 13.0), (16.0, 15.0));
        let m = RubberMap::new(roi, &p);
        // WA rows: from y = 32 - 13 = 19, to y = 32 - 15 = 17.
        assert_eq!(m.target, (14, 17));
        assert_eq!(m.map_pixel(16, 15), Some((12.0, 13.0)));
        // Left and bottom edges of the ROI are fixed (X[0] = Y[0] = 0).
        assert_eq!(m.map_pixel(2, 10), Some((2.0, 10.0)));
        assert_eq!(m.map_pixel(20, 32), Some((20.0, 32.0)));
        // The top row (WA row h-1) keeps a small influence.
        assert_eq!(m.yt[29], mul_div(4096, 1, 144 + 1)); // top row: small, nonzero influence
        assert_eq!(
            rubber_inverse_map(50, 50, roi, &p, 16, 15),
            Some((12.0, 13.0))
        );
    }

    #[test]
    fn identity_and_change() {
        let img = gradient(32, 24);
        let roi = r(3, 2, 25, 18);
        assert_eq!(rubber(&img, roi, &RubberParams::default()), img);
        assert_eq!(rubber(&img, roi, &drag((10.0, 10.0), (10.0, 10.0))), img);
        let p = drag((12.0, 10.0), (17.0, 13.0));
        let out = rubber(&img, roi, &p);
        assert_ne!(out, img);
        assert!(outside_unchanged(&img, &out, roi));
        assert_eq!(out.get(17, 13), img.get(12, 10));
        for x in 3..28 {
            assert_eq!(out.get(x, 19), img.get(x, 19)); // bottom ROI row fixed
        }
        let mut q = p.clone();
        q.interpolate = false;
        let out2 = rubber(&img, roi, &q);
        assert_eq!(out2.get(17, 13), img.get(12, 10));
        assert!(outside_unchanged(&img, &out2, roi));
    }

    #[test]
    fn ellipse_mode() {
        let img = gradient(40, 30);
        let roi = r(5, 4, 30, 20);
        let p = RubberParams {
            from: (18.0, 13.0),
            to: (23.0, 16.0),
            shape: RubberShape::Ellipse,
            interpolate: true,
        };
        let m = RubberMap::new(roi, &p);
        assert_eq!(m.col_h[15], 20); // column through the center: full height
        assert_eq!(m.col_h[0], 0);
        assert_eq!(m.row_w[10], 30);
        let out = rubber(&img, roi, &p);
        assert_ne!(out, img);
        assert!(outside_unchanged(&img, &out, roi));
        // ROI corner is outside the ellipse: unchanged.
        assert_eq!(out.get(34, 23), img.get(34, 23));
    }

    #[test]
    fn deterministic() {
        let img = gradient(20, 20);
        let p = drag((7.0, 8.0), (11.0, 5.0));
        assert_eq!(
            rubber(&img, r(1, 1, 18, 18), &p),
            rubber(&img, r(1, 1, 18, 18), &p)
        );
    }

    #[test]
    fn degenerate_sizes_no_panic() {
        for (w, h) in [(1, 1), (1, 7), (7, 1), (2, 2)] {
            let img = gradient(w, h);
            for shape in [RubberShape::Rectangle, RubberShape::Ellipse] {
                for interpolate in [true, false] {
                    let p = RubberParams {
                        from: (0.0, 0.0),
                        to: (5.0, -3.0),
                        shape,
                        interpolate,
                    };
                    let out = rubber(&img, r(0, 0, w, h), &p);
                    assert_eq!((out.w, out.h), (w, h));
                }
            }
        }
        let img = gradient(16, 12);
        let p = drag((15.0, 11.0), (1e300, f64::NAN));
        let _ = rubber(&img, r(10, 8, 100, 100), &p);
        let _ = rubber(&img, r(20, 20, 5, 5), &p);
        let _ = rubber(&img, r(0, 0, 0, 0), &p);
        let q = RubberParams {
            from: (-1e18, 1e18),
            to: (f64::INFINITY, -1e9),
            shape: RubberShape::Ellipse,
            interpolate: true,
        };
        let _ = rubber(&img, r(0, 0, 16, 12), &q);
    }

    #[test]
    fn permille_params() {
        let roi = r(10, 20, 200, 100);
        let p =
            RubberParams::from_permille(roi, (500, 250), (100, -50), RubberShape::Rectangle, true);
        assert_eq!(p.from, (110.0, 45.0));
        assert_eq!(p.to, (130.0, 40.0));
    }
}
