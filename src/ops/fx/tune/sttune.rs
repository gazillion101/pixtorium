//! Tune → TV control, RGB control, Equalize, Expand, Calibrate.
//!
//! Everything here is expressed in RGB. The tools process the bounding
//! rectangle of the selection, and the host commits the rows through the
//! selection mask, so the caller blends through the mask
//! (`crate::core::blend_through_mask`).
//!
//! Compared with the basic tone tools (`crate::ops::tune`):
//!
//! * Equalize and Expand build the same LUTs, from the luma
//!   `(2R + 4G + B + 4) / 7`. Expand always uses luma, also for
//!   selections.
//! * TV control works in HSV at full 8-bit precision, with hue shift,
//!   saturation, contrast and brightness.
//! * RGB control is a curves editor (Linear / Freehand / Spline curves for
//!   All, R, G, B, with Gamma, Smooth, Black/Gray/White point, Equalize,
//!   Normalize and Auto helpers). Its linear-curve table is the basic
//!   [`Linear`] table.
//! * Calibrate ("Adjust colors") is an inverse-distance-weighted color
//!   correction from source→target color pairs.

use crate::core::{Image, Mask, Rect, Rgb};
pub use crate::ops::tune::Linear;

/// An 8-bit transfer curve (look-up table).
pub type Curve = [u8; 256];

/// The identity curve.
pub fn curve_identity() -> Curve {
    let mut t = [0u8; 256];
    for (i, v) in t.iter_mut().enumerate() {
        *v = i as u8;
    }
    t
}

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

/// Applies `f` to every pixel inside the ROI of a copy of `src`.
fn map_roi(src: &Image, roi: Rect, mut f: impl FnMut(Rgb) -> Rgb) -> Image {
    let mut out = src.clone();
    let r = clip_roi(src, roi);
    for y in r.y..r.y + r.h {
        for p in &mut out.row_mut(y)[r.x..r.x + r.w] {
            *p = f(*p);
        }
    }
    out
}

/// The pixels the statistics passes count: every ROI pixel, or with a mask
/// only those with non-zero coverage.
fn stat_pixels<'a>(
    src: &'a Image,
    roi: Rect,
    mask: Option<&'a Mask>,
) -> impl Iterator<Item = Rgb> + 'a {
    let r = clip_roi(src, roi);
    (r.y..r.y + r.h)
        .flat_map(move |y| (r.x..r.x + r.w).map(move |x| (x, y)))
        .filter(move |&(x, y)| match mask {
            Some(m) => x < m.w && y < m.h && m.get(x, y) != 0,
            None => true,
        })
        .map(move |(x, y)| src.get(x, y))
}

// ---------------------------------------------------------------------------
// Equalize (E) / Expand (X)
// ---------------------------------------------------------------------------

/// Luma used by Equalize/Expand:
/// `(2R + 4G + B + 4) / 7`, with truncating division. For 8-bit images the
/// index itself is used.
#[inline]
pub fn luma_ex(p: Rgb) -> usize {
    (2 * p[0] as usize + 4 * p[1] as usize + p[2] as usize + 4) / 7
}

/// Luma histogram over the ROI (and mask) used by Equalize/Expand.
pub fn luma_histogram_ex(src: &Image, roi: Rect, mask: Option<&Mask>) -> [u32; 256] {
    let mut h = [0u32; 256];
    for p in stat_pixels(src, roi, mask) {
        h[luma_ex(p).min(255)] += 1;
    }
    h
}

/// Equalize LUT: `lut[0] = 0`,
/// `lut[i] = min(255, (cum(hist[0..i]) << 8) / N)`, then a monotonic fix-up.
/// `cum << 8` is truncated to 32 bits.
pub fn equalize_lut(hist: &[u32; 256]) -> Curve {
    crate::ops::tune::equalize_lut(hist)
}

/// Expand LUT. `lo` is the first non-empty bin and `hi`
/// the last. The LUT is `clamp((255*i - 255*lo) / (hi - lo))`, or the
/// identity if `lo == hi` or the histogram is empty.
pub fn expand_lut(hist: &[u32; 256]) -> Curve {
    let lo = hist.iter().position(|&v| v != 0);
    let hi = hist.iter().rposition(|&v| v != 0);
    match (lo, hi) {
        (Some(lo), Some(hi)) => crate::ops::tune::expand_lut(lo as i32, hi as i32),
        _ => curve_identity(),
    }
}

/// **Tune → Equalize**.
/// Builds a luma histogram over the selection (`mask`, or the whole ROI when
/// `None`), derives [`equalize_lut`] and applies it to R, G and B. There is
/// no dialog.
pub fn equalize(src: &Image, roi: Rect, mask: Option<&Mask>) -> Image {
    let lut = equalize_lut(&luma_histogram_ex(src, roi, mask));
    map_roi(src, roi, |p| p.map(|c| lut[c as usize]))
}

/// **Tune → Expand**. Linear contrast stretch of the
/// luma range onto 0..255 ([`expand_lut`]), applied to R, G and B. There is
/// no dialog.
pub fn expand(src: &Image, roi: Rect, mask: Option<&Mask>) -> Image {
    let lut = expand_lut(&luma_histogram_ex(src, roi, mask));
    map_roi(src, roi, |p| p.map(|c| lut[c as usize]))
}

// ---------------------------------------------------------------------------
// TV control
// ---------------------------------------------------------------------------

/// Parameters of **Tune → TV control** (the "TV Tune" dialog).
/// The values are typed into up/down edit controls. All four are reset to
/// these defaults each time the dialog opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TvParams {
    /// "Saturation", −255..=255, default 0.
    pub saturation: i32,
    /// "Hue shift", 0..=359 degrees, default 0.
    pub hue_shift: i32,
    /// "Contrast", 0..=100, default 50 (= gain 1.0).
    pub contrast: i32,
    /// "Brightness", −255..=255, default 0.
    pub brightness: i32,
}

impl Default for TvParams {
    fn default() -> Self {
        TvParams {
            saturation: 0,
            hue_shift: 0,
            contrast: 50,
            brightness: 0,
        }
    }
}

impl TvParams {
    /// Clamped to the dialog ranges.
    pub fn clamped(&self) -> Self {
        TvParams {
            saturation: self.saturation.clamp(-255, 255),
            hue_shift: self.hue_shift.clamp(0, 359),
            contrast: self.contrast.clamp(0, 100),
            brightness: self.brightness.clamp(-255, 255),
        }
    }

    /// `true` for the default values. The tool then refuses to run
    /// ("Nothing to do!").
    pub fn is_identity(&self) -> bool {
        *self == TvParams::default()
    }
}

/// The value contrast pivots on (UX-254).
const MID: i32 = 128;

/// TV tables: the value table, the saturation table and the
/// hue shift in 1/256 sextants.
fn tv_tables(p: &TvParams) -> (Curve, Curve, i32) {
    let mut v = [0u8; 256];
    let mut s = [0u8; 256];
    for i in 0..256i32 {
        // UX-254: contrast pivots on mid-gray.
        v[i as usize] = (MID + mul_div(i - MID, p.contrast, 50) + p.brightness).clamp(0, 255) as u8;
        let sv = if p.saturation < 0 {
            (p.saturation + 255) * i / 255
        } else {
            (p.saturation + 50) * i / 50
        };
        s[i as usize] = sv.clamp(0, 255) as u8;
    }
    (v, s, mul_div(p.hue_shift, 0x600, 360))
}

/// `MulDiv`: `a*b/c` rounded half away from zero.
fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    let n = a as i64 * b as i64;
    let c = c as i64;
    let q = (n.abs() + c.abs() / 2) / c.abs();
    (if (n < 0) != (c < 0) { -q } else { q }) as i32
}

/// Integer RGB→HSV: V = max, S = ((max-min) << 8) / max
/// (0..=256), H in 0..0x600 (six sextants of 256).
pub fn rgb_to_hsv(r: u32, g: u32, b: u32) -> (i32, u32, u32) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let s = if mx != 0 { ((mx - mn) << 8) / mx } else { 0 };
    if s == 0 {
        return (0, 0, mx);
    }
    let d = mx - mn;
    let rc = (((mx - r) << 8) / d) as i32;
    let gc = (((mx - g) << 8) / d) as i32;
    let bc = (((mx - b) << 8) / d) as i32;
    let mut h = if r == mx {
        bc - gc
    } else if g == mx {
        rc - bc + 0x200
    } else {
        gc - rc + 0x400
    };
    if h < 0 {
        h += 0x600;
    }
    (h, s, mx)
}

/// Integer HSV→RGB, with no rounding.
pub fn hsv_to_rgb(h: i32, s: u32, v: u32) -> (u32, u32, u32) {
    if s == 0 {
        return (v, v, v);
    }
    let h = if h == 0x600 { 0 } else { h.clamp(0, 0x5ff) } as u32;
    let f = h & 0xff;
    let p = ((256 - s) * v) >> 8;
    let q = ((256 - ((s * f) >> 8)) * v) >> 8;
    let t = ((256 - (((255 - f) * s) >> 8)) * v) >> 8;
    match h >> 8 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// **Tune → TV control**. Per pixel:
///
/// 1. `(H, S, V) = rgb_to_hsv(R, G, B)`;
/// 2. `V = Tv[V]`, where `Tv[i] = clamp(128 + (i-128)*contrast/50 + brightness)`
///    (contrast pivots on mid-gray, UX-254);
/// 3. `S = Ts[min(S,255)]`, where `Ts[i] = clamp(i*(sat+50)/50)` for
///    `sat >= 0` and `clamp(i*(sat+255)/255)` for `sat < 0`;
/// 4. `H += MulDiv(hue_shift, 1536, 360)`, wrapped into 0..=0x600;
/// 5. back to RGB.
///
/// Default parameters leave the image untouched (the dialog refuses to run
/// then). Otherwise the integer HSV round trip is lossy by a few levels.
/// 8-bit images only get `Tv`.
pub fn tv_control(src: &Image, roi: Rect, params: &TvParams) -> Image {
    let p = params.clamped();
    if p.is_identity() {
        return src.clone();
    }
    let (tv, ts, shift) = tv_tables(&p);
    map_roi(src, roi, |px| {
        let (mut h, s, v) = rgb_to_hsv(px[0] as u32, px[1] as u32, px[2] as u32);
        let v = tv[v.min(255) as usize] as u32;
        let s = ts[s.min(255) as usize] as u32;
        h += shift;
        if h > 0x600 {
            h -= 0x600;
        } else if h < 0 {
            h += 0x600;
        }
        let (r, g, b) = hsv_to_rgb(h, s, v);
        [r.min(255) as u8, g.min(255) as u8, b.min(255) as u8]
    })
}

// ---------------------------------------------------------------------------
// RGB control (curves)
// ---------------------------------------------------------------------------

/// Which curves are applied. In the dialog this is the "Channel" selector
/// at the moment OK is pressed: with "All" selected only the
/// master curve is applied (to R, G and B); with Red, Green or Blue selected
/// the three channel curves are applied and the master curve is ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CurveTarget {
    /// Master curve on all three channels (channel "All").
    #[default]
    All,
    /// Per-channel curves only (channel R, G or B).
    PerChannel,
    /// The channel curve, then the master
    /// curve.
    Composed,
}

/// The four curves of **Tune → RGB control**: All, Red, Green, Blue.
/// All four start as the identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbCurves {
    pub all: Curve,
    pub red: Curve,
    pub green: Curve,
    pub blue: Curve,
    pub target: CurveTarget,
}

impl Default for RgbCurves {
    fn default() -> Self {
        let id = curve_identity();
        RgbCurves {
            all: id,
            red: id,
            green: id,
            blue: id,
            target: CurveTarget::All,
        }
    }
}

/// **Tune → RGB control**:
/// a per-channel LUT. See [`CurveTarget`] for which curves are used.
/// Untouched curves are a no-op (the dialog reports "Nothing to do!").
pub fn rgb_control(src: &Image, roi: Rect, curves: &RgbCurves) -> Image {
    let (r, g, b) = match curves.target {
        CurveTarget::All => (curves.all, curves.all, curves.all),
        CurveTarget::PerChannel => (curves.red, curves.green, curves.blue),
        CurveTarget::Composed => {
            let c = |t: &Curve| t.map(|v| curves.all[v as usize]);
            (c(&curves.red), c(&curves.green), c(&curves.blue))
        }
    };
    map_roi(src, roi, |p| {
        [r[p[0] as usize], g[p[1] as usize], b[p[2] as usize]]
    })
}

/// Curve style "Linear". The control reports `slope%` and an offset, and
/// the table is `clamp(i*k/50 + offset)` with `k = slope%/2`, the basic
/// [`Linear`] table. The labels show "Slope" `k*0.02` and "Value" `offset`.
pub fn linear_curve(slope_percent: i32, offset: i32) -> Curve {
    Linear::from_transfn(slope_percent, offset).table()
}

/// Curve style "Freehand". The control returns the polyline
/// the user drew, one y per client-area column. The dialog samples it as
/// `lut[i] = clamp((h - y[i*w/255]) * 255 / h)`. `ys` holds client y
/// coordinates (0 = top) for `w` columns, and the box is `h` pixels tall.
/// An empty input gives the identity.
pub fn freehand_curve(ys: &[i32], h: i32) -> Curve {
    if ys.is_empty() || h <= 0 {
        return curve_identity();
    }
    let w = ys.len() as i64 - 1;
    let mut t = [0u8; 256];
    for (i, v) in t.iter_mut().enumerate() {
        let col = ((i as i64 * w) / 255).clamp(0, w) as usize;
        *v = (((h as i64 - ys[col] as i64) * 255) / h as i64).clamp(0, 255) as u8;
    }
    t
}

/// Curve style "Spline".
///
/// Knots `(x, y)` in 0..=255. Knots at x = 0 and x = 255 are always present;
/// if missing they are added with the y of the nearest knot. Duplicate x
/// values keep the last knot.
/// * Two knots give a straight line, `y0 + (y1-y0)*i/255`.
/// * Otherwise every knot gets an integer slope (×50):
///   the end knots use the secant to their neighbor, `(Δy*50)/Δx`, and
///   interior knots use `(left + right) >> 1` of the two secants.
///   The first segment is the parabola through its two knots with the slope
///   of its right knot. The last segment is the parabola with the slope of
///   its left knot. Every other segment is the cubic matching both end
///   slopes (Hermite). Values between knots are clamped to 0..=255 and
///   truncated, and knots keep their y exactly.
///
/// It is evaluated directly on the 256 LUT entries (not in the control's
/// pixel grid and resampled).
pub fn spline_curve(knots: &[(u8, u8)]) -> Curve {
    let mut k: Vec<(i32, i32)> = Vec::with_capacity(knots.len() + 2);
    let mut sorted: Vec<(u8, u8)> = knots.to_vec();
    sorted.sort_by_key(|p| p.0);
    for (x, y) in sorted {
        if let Some(last) = k.last_mut()
            && last.0 == x as i32
        {
            last.1 = y as i32;
            continue;
        }
        k.push((x as i32, y as i32));
    }
    if k.is_empty() {
        return curve_identity();
    }
    if k[0].0 != 0 {
        k.insert(0, (0, k[0].1));
    }
    if k.last().map(|p| p.0) != Some(255) {
        let y = k.last().map(|p| p.1).unwrap_or(255);
        k.push((255, y));
    }
    let mut t = [0u8; 256];
    let n = k.len();
    if n == 2 {
        let (y0, y1) = (k[0].1, k[1].1);
        for i in 0..256i32 {
            t[i as usize] = (y0 + (y1 - y0) * i / 255).clamp(0, 255) as u8;
        }
        return t;
    }
    // Integer slopes ×50.
    let sec = |a: (i32, i32), b: (i32, i32)| ((b.1 - a.1) * 50) / (b.0 - a.0);
    let mut s = vec![0i32; n];
    s[0] = sec(k[0], k[1]);
    s[n - 1] = sec(k[n - 2], k[n - 1]);
    for i in 1..n - 1 {
        s[i] = (sec(k[i], k[i + 1]) + sec(k[i - 1], k[i])) >> 1;
    }
    for &(x, y) in &k {
        t[x as usize] = y.clamp(0, 255) as u8;
    }
    for seg in 0..n - 1 {
        let (x0, y0) = (k[seg].0 as f64, k[seg].1 as f64);
        let (x1, y1) = (k[seg + 1].0 as f64, k[seg + 1].1 as f64);
        let (s0, s1) = (s[seg] as f64 / 50.0, s[seg + 1] as f64 / 50.0);
        let dx = x1 - x0;
        for xi in k[seg].0 + 1..k[seg + 1].0 {
            let x = xi as f64;
            let v = if seg == 0 || seg == n - 2 {
                // Parabola through both knots with slope `m` at `xs`:
                // y = y0 + (x-x0)*((y1-y0)/dx + a*(x-x1)),
                // with a chosen so that y'(xs) = m.
                let (xs, m) = if seg == 0 { (x1, s1) } else { (x0, s0) };
                let a = (m - (y1 - y0) / dx) / (2.0 * xs - x0 - x1);
                y0 + (x - x0) * ((y1 - y0) / dx + a * (x - x1))
            } else {
                let u = (x - x0) / dx;
                let (u2, u3) = (u * u, u * u * u);
                (2.0 * u3 - 3.0 * u2 + 1.0) * y0
                    + (u3 - 2.0 * u2 + u) * dx * s0
                    + (-2.0 * u3 + 3.0 * u2) * y1
                    + (u3 - u2) * dx * s1
            };
            t[xi as usize] = (v + 1e-9).clamp(0.0, 255.0) as u8;
        }
    }
    t
}

/// "Smooth curve" button (half-width 8): a 17-tap
/// box filter with edge clamping and truncating division.
pub fn curve_smooth(lut: &Curve) -> Curve {
    let mut out = [0u8; 256];
    for (i, o) in out.iter_mut().enumerate() {
        let sum: i32 = (-8i32..=8)
            .map(|d| lut[(i as i32 + d).clamp(0, 255) as usize] as i32)
            .sum();
        *o = (sum / 17) as u8;
    }
    out
}

/// The straight line from `(x0, 0)` to `(x1, 255)`.
fn linear_ramp(x0: i32, x1: i32) -> Curve {
    let mut t = [0u8; 256];
    for i in 0..256i32 {
        t[i as usize] = if i < x0 {
            0
        } else if i >= x1 {
            255
        } else {
            (((i - x0) * 255) / (x1 - x0)).clamp(0, 255) as u8
        };
    }
    t
}

/// "Set black level". `level` is the picked value,
/// see [`picked_level`]. In Linear style the curve becomes the ramp from
/// `(level, 0)` to the current white point. Otherwise everything at or below
/// `level` becomes 0, and the curve between `level` and the white point `w`
/// (the last entry below 255) is lowered by
/// `c - (i-level)*c/(w-level)`, with `c = lut[level]`.
pub fn curve_set_black(lut: &Curve, level: u8, linear_style: bool) -> Curve {
    let mut t = *lut;
    let mut w: i32 = 255;
    while w >= 0 && t[w as usize] == 255 {
        w -= 1;
    }
    let level = (level as i32).min(254);
    if w <= level {
        w = level + 1;
    }
    if linear_style {
        return linear_ramp(level, w);
    }
    let c = t[level as usize] as i32;
    for v in &mut t[..level as usize] {
        *v = 0;
    }
    for i in level..w {
        let v = t[i as usize] as i32 + ((i - level) * c) / (w - level) - c;
        t[i as usize] = v.clamp(0, 255) as u8;
    }
    t
}

/// "Set white level": the mirror image of
/// [`curve_set_black`]. Entries above `level` become 255, and the curve
/// between the black point `b` (the first entry above 0) and `level` is
/// raised by `c + (i-level)*c/(level-b)`, with `c = 255 - lut[level]`.
pub fn curve_set_white(lut: &Curve, level: u8, linear_style: bool) -> Curve {
    let mut t = *lut;
    let mut b: i32 = 0;
    while b < 255 && t[b as usize] == 0 {
        b += 1;
    }
    let level = (level as i32).max(1);
    if b >= level {
        b = level - 1;
    }
    if linear_style {
        return linear_ramp(b, level);
    }
    let c = 255 - t[level as usize] as i32;
    for v in &mut t[level as usize + 1..] {
        *v = 255;
    }
    for i in (b..=level).rev() {
        let v = t[i as usize] as i32 + ((i - level) * c) / (level - b) + c;
        t[i as usize] = v.clamp(0, 255) as u8;
    }
    t
}

/// "Set gray level". With `b` the black point (the
/// first entry above 0) and `w` the white point (the last entry below 255),
/// the curve strictly between them is replaced by the parabola through
/// `(b, 0)`, `(level, 128)` and `(w, 255)`, solved by Cramer's rule in f32
/// and truncated. Nothing happens unless `b < level < w`.
///
/// The 3×3 determinants are evaluated in i64, so black points near 255
/// cannot overflow.
pub fn curve_set_gray(lut: &Curve, level: u8) -> Curve {
    let mut t = *lut;
    let mut b: i64 = 0;
    while b < 255 && t[b as usize] == 0 {
        b += 1;
    }
    let mut w: i64 = 255;
    while w >= 0 && t[w as usize] == 255 {
        w -= 1;
    }
    if w == 0 {
        w = 1;
    }
    if b == 255 {
        b = 254;
    }
    if w <= b {
        b = w - 1;
    }
    let v = level as i64;
    if !(v < w && v > b) {
        return t;
    }
    let det = |m: [i64; 9]| {
        m[0] * (m[4] * m[8] - m[5] * m[7])
            + m[1] * (m[5] * m[6] - m[3] * m[8])
            + m[2] * (m[3] * m[7] - m[4] * m[6])
    };
    let (b2, v2, w2) = (b * b, v * v, w * w);
    let d = det([b2, b, 1, v2, v, 1, w2, w, 1]);
    if d == 0 {
        return t;
    }
    let df = d as f32;
    let a = (det([0, b, 1, 128, v, 1, 255, w, 1]) as f32 / df) as f64;
    let bb = (det([b2, 0, 1, v2, 128, 1, w2, 255, 1]) as f32 / df) as f64;
    let c = (det([b2, b, 0, v2, v, 128, w2, w, 255]) as f32 / df) as f64;
    for i in b + 1..w {
        let x = i as f64;
        let y = (a * x + bb) * x + c;
        t[i as usize] = (y.trunc() as i64).clamp(0, 255) as u8;
    }
    t
}

/// The value the pipette picks for the black/gray/white buttons:
/// channel 0 (All) gives `(R+G+B)/3`, and 1, 2, 3 give R, G, B.
pub fn picked_level(color: Rgb, channel: usize) -> u8 {
    match channel {
        1 => color[0],
        2 => color[1],
        3 => color[2],
        _ => ((color[0] as u32 + color[1] as u32 + color[2] as u32) / 3) as u8,
    }
}

/// Gamma from the "Set Gamma" dialog scroll bar (range 0..=255,
/// initial position 128). With `v = pos * 0.0235294122f32`, gamma is `v - 2`
/// when `v > 3`, otherwise `1/(4 - v)` (range 0.25..=4). Lines step by 3,
/// pages by 15. The label initially reads "1.0", but the thumb at 128 means
/// gamma 1.0119.
pub fn gamma_from_slider(pos: i32) -> f64 {
    let v = pos.clamp(0, 255) as f32 * 0.023_529_412_f32;
    if v > 3.0 {
        (v - 2.0) as f64
    } else {
        (1.0f32 / (4.0f32 - v)) as f64
    }
}

/// Initial position of the gamma scroll bar.
pub const GAMMA_SLIDER_DEFAULT: i32 = 128;

/// "Gamma" button. It replaces the curve by a power curve between its end
/// values: `lut[i] = clamp_[lo,hi](trunc(y0 + (y255-y0) * (i/255)^gamma))`
/// for i in 1..=255, where `y0 = lut[0]`, `y255 = lut[255]` and lo/hi are
/// their min/max. `lut[0]` is kept.
///
/// `i` is normalized by 255 (not by the span between the first and last
/// entries other than 0 and 255), so gamma 1.0 leaves the identity
/// unchanged.
pub fn curve_gamma(lut: &Curve, gamma: f64) -> Curve {
    let mut t = *lut;
    let y0 = lut[0] as f64;
    let y1 = lut[255] as f64;
    let (lo, hi) = (y0.min(y1), y0.max(y1));
    let g = if gamma.is_finite() && gamma > 0.0 {
        gamma
    } else {
        1.0
    };
    for (i, v) in t.iter_mut().enumerate().skip(1) {
        let y = y0 + (y1 - y0) * (i as f64 / 255.0).powf(g);
        *v = (y + 1e-9).clamp(lo, hi).trunc() as u8;
    }
    t
}

/// Histograms gathered by the RGB dialog. The luma there is
/// `(2R + 4G + B + 3) / 7` (note: +3, while Equalize/Expand use +4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histograms {
    pub luma: [u32; 256],
    pub red: [u32; 256],
    pub green: [u32; 256],
    pub blue: [u32; 256],
}

impl Histograms {
    /// Histograms over the ROI (with a mask: only covered pixels). The
    /// dialog's "Fragment" button switches between the selection and the
    /// whole image (`roi = src.rect()`, `mask = None`).
    pub fn compute(src: &Image, roi: Rect, mask: Option<&Mask>) -> Self {
        let mut h = Histograms {
            luma: [0; 256],
            red: [0; 256],
            green: [0; 256],
            blue: [0; 256],
        };
        for p in stat_pixels(src, roi, mask) {
            let l = (2 * p[0] as usize + 4 * p[1] as usize + p[2] as usize + 3) / 7;
            h.luma[l.min(255)] += 1;
            h.red[p[0] as usize] += 1;
            h.green[p[1] as usize] += 1;
            h.blue[p[2] as usize] += 1;
        }
        h
    }

    /// The histogram for the curve channel (0 All → luma, 1..3 → R, G, B).
    pub fn channel(&self, channel: usize) -> &[u32; 256] {
        match channel {
            1 => &self.red,
            2 => &self.green,
            3 => &self.blue,
            _ => &self.luma,
        }
    }
}

/// The histogram of the curve's output:
/// `out[lut[i]] += hist[i]`.
pub fn remap_histogram(hist: &[u32; 256], lut: &Curve) -> [u32; 256] {
    let mut out = [0u32; 256];
    for i in 0..256 {
        out[lut[i] as usize] = out[lut[i] as usize].saturating_add(hist[i]);
    }
    out
}

/// "Auto correction" LUT. `thr = total/100` (1 %). Bins
/// from the bottom are set to 0 until their running sum reaches `thr`
/// (including the bin that crosses it), and likewise bins from the top are
/// set to 255. In between: `lut[i] = (i-lo)*255/(hi-lo)`.
///
/// * with fewer than 100 pixels (`thr = 0`) the top bin is still 255;
/// * when lo == hi, lo is kept and hi is put at lo+1 (or 253/254 at the
///   top), so the values below are not zeroed.
pub fn auto_lut(hist: &[u32; 256]) -> Curve {
    let total: u64 = hist.iter().map(|&v| v as u64).sum::<u64>().max(1);
    let thr = total / 100;
    let mut t = [0u8; 256];
    let mut lo: i32 = 0;
    let mut hi: i32 = 255;
    if thr != 0 {
        let mut acc = 0u64;
        while lo < 256 {
            acc += hist[lo as usize] as u64;
            lo += 1;
            if acc >= thr {
                break;
            }
        }
        let mut acc = 0u64;
        while hi >= 0 {
            acc += hist[hi as usize] as u64;
            t[hi as usize] = 255;
            hi -= 1;
            if acc >= thr {
                break;
            }
        }
    }
    hi = hi.min(254);
    if hi == lo {
        if lo > 253 {
            lo = 253;
        }
        hi = lo + 1;
    }
    if hi >= lo {
        for i in lo.max(0)..=hi {
            t[i as usize] = (((i - lo) * 255) / (hi - lo).max(1)).clamp(0, 255) as u8;
        }
    }
    for v in &mut t[(hi + 1).clamp(0, 256) as usize..] {
        *v = 255;
    }
    t
}

/// Applies a histogram-derived LUT to a curve.
///
/// The new LUT is built from the histogram of the curve's output
/// (`remap_histogram`) and composed with the curve, not substituted for it:
/// `new[i] = f(remapped)[lut[i]]`. For the identity curve the two are the
/// same.
fn compose_hist_lut(lut: &Curve, hist: &[u32; 256], f: impl Fn(&[u32; 256]) -> Curve) -> Curve {
    let m = f(&remap_histogram(hist, lut));
    lut.map(|v| m[v as usize])
}

/// "Equalize histogram" button.
pub fn curve_equalize(lut: &Curve, hist: &[u32; 256]) -> Curve {
    compose_hist_lut(lut, hist, equalize_lut)
}

/// "Normalize histogram" button, the Expand LUT.
pub fn curve_normalize(lut: &Curve, hist: &[u32; 256]) -> Curve {
    compose_hist_lut(lut, hist, expand_lut)
}

/// "Auto correction" button.
pub fn curve_auto(lut: &Curve, hist: &[u32; 256]) -> Curve {
    compose_hist_lut(lut, hist, auto_lut)
}

/// Writes the six curves in the curve text format (6 curves, unsigned).
/// The curves are All, two unused identity tables, Red, Green, Blue.
/// Format:
/// ```text
/// <header>\n
/// 6 ;Curves\n
/// 0 ;Signed\n
/// 256 lines of "%.3d " × 6, then "\n"
/// ```
pub fn curve_file_write(curves: &RgbCurves) -> String {
    let id = curve_identity();
    let set = [
        &curves.all,
        &id,
        &id,
        &curves.red,
        &curves.green,
        &curves.blue,
    ];
    let mut s = String::from("Curve FIle\n6 ;Curves\n0 ;Signed\n");
    for i in 0..256 {
        for c in set {
            s.push_str(&format!("{:03} ", c[i]));
        }
        s.push('\n');
    }
    s
}

/// Reads a curve file written by [`curve_file_write`]. It skips the
/// header and reads the curve count, the signed flag and 256 rows. Returns
/// `None` if malformed. The returned `target` is `All`.
pub fn curve_file_read(text: &str) -> Option<RgbCurves> {
    let mut lines = text.lines();
    lines.next()?;
    let count: usize = lines.next()?.split_whitespace().next()?.parse().ok()?;
    let signed: i32 = lines.next()?.split_whitespace().next()?.parse().ok()?;
    if !(1..=64).contains(&count) {
        return None;
    }
    let mut cs = vec![[0u8; 256]; count];
    for i in 0..256 {
        let mut it = lines.next()?.split_whitespace();
        for c in cs.iter_mut() {
            let v: i32 = it.next()?.parse().ok()?;
            c[i] = if signed != 0 {
                v as i8 as u8
            } else {
                v.clamp(0, 255) as u8
            };
        }
    }
    let id = curve_identity();
    let get = |k: usize| cs.get(k).copied().unwrap_or(id);
    Some(RgbCurves {
        all: get(0),
        red: get(3),
        green: get(4),
        blue: get(5),
        target: CurveTarget::All,
    })
}

// ---------------------------------------------------------------------------
// Calibrate ("Adjust colors")
// ---------------------------------------------------------------------------

/// Parameters of **Tune → Calibrate** (the "Adjust colors" dialog). This is
/// a list of source→target color pairs, with no limit on their number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalibrateParams {
    pub pairs: Vec<(Rgb, Rgb)>,
}

impl Default for CalibrateParams {
    /// Two pairs, both 0,0,0 → 0,0,0, which is a no-op.
    fn default() -> Self {
        CalibrateParams {
            pairs: vec![([0, 0, 0], [0, 0, 0]); 2],
        }
    }
}

impl CalibrateParams {
    /// A sample pair: 13,16,16 → 254,240,196.
    pub fn defaults() -> Self {
        CalibrateParams {
            pairs: vec![([13, 16, 16], [254, 240, 196])],
        }
    }
}

/// **Tune → Calibrate**. For each pixel
/// `p`, every pair `(S_k, D_k)` gets the weight
/// `w_k = 1 / (|p - S_k|² + 1)` (squared RGB distance). Then
/// `p' = clamp(p + trunc(Σ w_k (D_k - S_k) / (1e-7 + Σ w_k)))`
/// per channel (double arithmetic; the 1e-7 is the double
/// 1.0000000116860974e-07). A pixel equal to a source color moves almost
/// all the way to its target. Far colors get a weighted mix of all the
/// shifts, because the weights fall off only as 1/d².
pub fn calibrate(src: &Image, roi: Rect, params: &CalibrateParams) -> Image {
    const EPS: f64 = 1.000_000_011_686_097_4e-7;
    let pairs: Vec<([i32; 3], [f64; 3])> = params
        .pairs
        .iter()
        .map(|(s, d)| {
            (
                s.map(|v| v as i32),
                [0, 1, 2].map(|c| d[c] as f64 - s[c] as f64),
            )
        })
        .collect();
    map_roi(src, roi, |p| {
        let pi = p.map(|v| v as i32);
        let mut sw = EPS;
        let mut acc = [0.0f64; 3];
        for (s, d) in &pairs {
            let dist: i32 = (0..3).map(|c| (pi[c] - s[c]) * (pi[c] - s[c])).sum();
            let w = 1.0 / (dist + 1) as f64;
            sw += w;
            for c in 0..3 {
                acc[c] += d[c] * w;
            }
        }
        [0, 1, 2].map(|c| (pi[c] + (acc[c] / sw).trunc() as i32).clamp(0, 255) as u8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                im.set(
                    x,
                    y,
                    [
                        (x * 255 / w.max(1)) as u8,
                        (y * 255 / h.max(1)) as u8,
                        ((x + y) * 7 % 256) as u8,
                    ],
                );
            }
        }
        im
    }

    type Op = Box<dyn Fn(&Image, Rect) -> Image>;

    fn ops() -> Vec<(&'static str, Op)> {
        let tv = TvParams {
            saturation: 40,
            hue_shift: 90,
            contrast: 60,
            brightness: -10,
        };
        let curves = RgbCurves {
            all: spline_curve(&[(0, 0), (64, 100), (255, 255)]),
            red: linear_curve(150, -20),
            target: CurveTarget::Composed,
            ..Default::default()
        };
        vec![
            (
                "equalize",
                Box::new(|s: &Image, r: Rect| equalize(s, r, None)),
            ),
            ("expand", Box::new(|s: &Image, r: Rect| expand(s, r, None))),
            (
                "tv",
                Box::new(move |s: &Image, r: Rect| tv_control(s, r, &tv)),
            ),
            (
                "rgb",
                Box::new(move |s: &Image, r: Rect| rgb_control(s, r, &curves)),
            ),
            (
                "calibrate",
                Box::new(|s: &Image, r: Rect| calibrate(s, r, &CalibrateParams::defaults())),
            ),
        ]
    }

    #[test]
    fn deterministic_and_roi_only() {
        let im = gradient(16, 12);
        let roi = Rect {
            x: 3,
            y: 2,
            w: 6,
            h: 5,
        };
        for (name, op) in ops() {
            let a = op(&im, roi);
            assert_eq!(a, op(&im, roi), "{name}");
            assert_ne!(a, im, "{name} did nothing");
            for y in 0..im.h {
                for x in 0..im.w {
                    if !roi.contains(x, y) {
                        assert_eq!(a.get(x, y), im.get(x, y), "{name} at {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn tiny_images_and_edge_rois() {
        for (w, h) in [(1, 1), (1, 7), (7, 1), (3, 3)] {
            let im = gradient(w, h);
            for (_, op) in ops() {
                let _ = op(&im, im.rect());
                let _ = op(
                    &im,
                    Rect {
                        x: w - 1,
                        y: h - 1,
                        w: 10,
                        h: 10,
                    },
                );
                let _ = op(
                    &im,
                    Rect {
                        x: 50,
                        y: 50,
                        w: 3,
                        h: 3,
                    },
                );
            }
        }
    }

    #[test]
    fn defaults_are_noops() {
        let im = gradient(20, 10);
        let r = im.rect();
        assert_eq!(tv_control(&im, r, &TvParams::default()), im);
        assert_eq!(rgb_control(&im, r, &RgbCurves::default()), im);
        assert_eq!(calibrate(&im, r, &CalibrateParams::default()), im);
    }

    #[test]
    fn luma_and_ex_luts() {
        assert_eq!(luma_ex([255, 255, 255]), 255);
        assert_eq!(luma_ex([0, 0, 7]), 1); // (7+4)/7
        assert_eq!(luma_ex([7, 0, 0]), 2); // (14+4)/7
        let mut h = [0u32; 256];
        h[50] = 3;
        h[150] = 1;
        let e = expand_lut(&h);
        assert_eq!((e[50], e[100], e[150], e[0], e[255]), (0, 127, 255, 0, 255));
        assert_eq!(expand_lut(&[0; 256]), curve_identity());
        let q = equalize_lut(&h);
        assert_eq!((q[50], q[150]), (0, 192)); // (3<<8)/4
    }

    #[test]
    fn equalize_and_expand_images() {
        let mut im = Image::new(2, 1, [50; 3]);
        im.set(1, 0, [150; 3]);
        let out = expand(&im, im.rect(), None);
        assert_eq!(out.px, vec![[0; 3], [255; 3]]);
        let out = equalize(&im, im.rect(), None);
        assert_eq!(out.px, vec![[0; 3], [128; 3]]);
        // The mask restricts the statistics: a single level gives the identity.
        let mut m = Mask::empty(2, 1);
        m.set(0, 0, 255);
        let out = expand(&im, im.rect(), Some(&m));
        assert_eq!(out, im);
    }

    #[test]
    fn hsv_round_trip_known_values() {
        assert_eq!(rgb_to_hsv(200, 100, 50), (86, 192, 200));
        assert_eq!(hsv_to_rgb(86, 192, 200), (200, 101, 50));
        assert_eq!(rgb_to_hsv(0, 0, 0), (0, 0, 0));
        assert_eq!(rgb_to_hsv(10, 10, 10), (0, 0, 10));
        // Pure green: H = 0x200.
        assert_eq!(rgb_to_hsv(0, 255, 0).0, 0x200);
    }

    #[test]
    fn tv_brightness_contrast_and_gray() {
        let im = Image::new(1, 1, [100, 100, 100]);
        let p = TvParams {
            brightness: 20,
            ..Default::default()
        };
        assert_eq!(tv_control(&im, im.rect(), &p).px[0], [120; 3]);
        let p = TvParams {
            contrast: 100,
            ..Default::default()
        };
        // UX-254: double contrast pushes 100 away from the middle, to 72.
        assert_eq!(tv_control(&im, im.rect(), &p).px[0], [72; 3]);
        // Saturation never colors a gray pixel.
        let p = TvParams {
            saturation: 255,
            hue_shift: 120,
            ..Default::default()
        };
        assert_eq!(tv_control(&im, im.rect(), &p).px[0], [100; 3]);
        // Full desaturation.
        let im = Image::new(1, 1, [200, 40, 40]);
        let p = TvParams {
            saturation: -255,
            ..Default::default()
        };
        assert_eq!(tv_control(&im, im.rect(), &p).px[0], [200; 3]);
    }

    #[test]
    fn tv_hue_shift_rotates() {
        // Red shifted by 120° (MulDiv → 512 = 2 sextants) becomes green.
        let im = Image::new(1, 1, [255, 0, 0]);
        let p = TvParams {
            hue_shift: 120,
            ..Default::default()
        };
        let o = tv_control(&im, im.rect(), &p).px[0];
        assert_eq!(o[0], 0);
        assert_eq!(o[1], 255);
        assert!(o[2] <= 1);
        assert_eq!(mul_div(120, 0x600, 360), 512);
        assert_eq!(mul_div(1, 0x600, 360), 4); // 4.27 → 4
    }

    #[test]
    fn curve_targets() {
        let im = Image::new(1, 1, [10, 20, 30]);
        let inv = curve_identity().map(|v| 255 - v);
        let c = RgbCurves {
            all: inv,
            red: [0; 256],
            ..Default::default()
        };
        assert_eq!(rgb_control(&im, im.rect(), &c).px[0], [245, 235, 225]);
        let c = RgbCurves {
            target: CurveTarget::PerChannel,
            ..c
        };
        assert_eq!(rgb_control(&im, im.rect(), &c).px[0], [0, 20, 30]);
        let c = RgbCurves {
            target: CurveTarget::Composed,
            ..c
        };
        assert_eq!(rgb_control(&im, im.rect(), &c).px[0], [255, 235, 225]);
    }

    #[test]
    fn linear_freehand_smooth() {
        let l = linear_curve(200, -10);
        assert_eq!((l[0], l[10], l[200]), (0, 10, 255));
        assert_eq!(linear_curve(100, 0), curve_identity());
        // Freehand: a diagonal line drawn in a 256×255 box.
        let ys: Vec<i32> = (0..256).map(|x| 255 - x).collect();
        let f = freehand_curve(&ys, 255);
        assert_eq!((f[0], f[128], f[255]), (0, 128, 255));
        assert_eq!(freehand_curve(&[], 10), curve_identity());
        // Smoothing the identity keeps the middle, flattens the ends.
        let s = curve_smooth(&curve_identity());
        assert_eq!(s[128], 128);
        assert_eq!(s[0], 2); // (0*9 + 1+..+8)/17 = 36/17
        assert_eq!(s[255], 252); // (247+..+254 + 255*9)/17 = 4299/17
    }

    #[test]
    fn spline_properties() {
        assert_eq!(spline_curve(&[(0, 0), (255, 255)]), curve_identity());
        assert_eq!(spline_curve(&[]), curve_identity());
        // Collinear knots stay a straight line.
        let s = spline_curve(&[(0, 0), (85, 85), (170, 170), (255, 255)]);
        for i in 0..256 {
            assert!((s[i] as i32 - i as i32).abs() <= 1, "{i}: {}", s[i]);
        }
        // Knots are hit exactly; the curve bends toward them.
        let s = spline_curve(&[(0, 0), (64, 128), (255, 255)]);
        assert_eq!(s[64], 128);
        assert!(s[32] > 32 && s[200] > 200);
        // Missing end knots are added.
        let s = spline_curve(&[(100, 50)]);
        assert_eq!((s[0], s[255]), (50, 50));
    }

    #[test]
    fn black_white_gray_points() {
        let id = curve_identity();
        let b = curve_set_black(&id, 50, false);
        assert_eq!((b[0], b[50], b[255]), (0, 0, 255));
        assert_eq!(b[152], 127); // 152 + 102*50/204 - 50
        let bl = curve_set_black(&id, 50, true);
        assert_eq!((bl[50], bl[255]), (0, 255));
        let w = curve_set_white(&id, 200, false);
        assert_eq!((w[200], w[201], w[0]), (255, 255, 0));
        assert_eq!(w[100], 128); // 100 + (-100*55)/199 + 55
        let g = curve_set_gray(&id, 64);
        assert_eq!((g[0], g[255]), (0, 255));
        assert!((127..=128).contains(&g[64]));
        assert!(g[32] > 32);
        // Outside the black..white span: unchanged.
        assert_eq!(curve_set_gray(&id, 0), id);
    }

    #[test]
    fn gamma_curve() {
        let id = curve_identity();
        assert_eq!(curve_gamma(&id, 1.0), id);
        let g = curve_gamma(&id, 0.5);
        assert_eq!(g[64], 127); // sqrt(64/255)*255 = 127.75
        assert!((gamma_from_slider(0) - 0.25).abs() < 1e-6);
        assert!((gamma_from_slider(255) - 4.0).abs() < 1e-5);
        assert!((gamma_from_slider(GAMMA_SLIDER_DEFAULT) - 1.0119).abs() < 1e-3);
    }

    #[test]
    fn histogram_helpers() {
        let mut h = [0u32; 256];
        for v in h.iter_mut().take(200).skip(20) {
            *v = 10;
        }
        let a = auto_lut(&h);
        // 1 % of 1800 = 18: bins 20..=21 go to 0 and bins 198..=199 to 255.
        assert_eq!(
            (a[20], a[21], a[198], a[199], a[255]),
            (0, 0, 255, 255, 255)
        );
        assert!(a[100] > 90 && a[100] < 130);
        // Few pixels: lut[255] stays 255.
        let mut h = [0u32; 256];
        h[10] = 1;
        assert_eq!(auto_lut(&h)[255], 255);
        // Composition with a non-identity curve.
        let mut h = [0u32; 256];
        h[50] = 1;
        h[150] = 1;
        let inv = curve_identity().map(|v| 255 - v);
        let n = curve_normalize(&inv, &h);
        assert_eq!((n[50], n[150]), (255, 0));
        let id = curve_identity();
        assert_eq!(curve_normalize(&id, &h)[150], 255);
        let e = curve_equalize(&id, &h);
        assert_eq!((e[50], e[150]), (0, 128));
        let _ = curve_auto(&inv, &h);
        assert_eq!(picked_level([30, 60, 90], 0), 60);
        assert_eq!(picked_level([30, 60, 90], 3), 90);
        let im = Image::new(2, 2, [7, 0, 0]);
        let hs = Histograms::compute(&im, im.rect(), None);
        assert_eq!(hs.luma[2], 4); // (14+3)/7
        assert_eq!(hs.channel(1)[7], 4);
    }

    #[test]
    fn curve_file_round_trip() {
        let c = RgbCurves {
            all: curve_gamma(&curve_identity(), 2.0),
            red: linear_curve(150, 3),
            green: [7; 256],
            blue: curve_identity(),
            target: CurveTarget::All,
        };
        let s = curve_file_write(&c);
        assert!(s.starts_with("Curve FIle\n6 ;Curves\n0 ;Signed\n000 000 000 003 007 000 \n"));
        assert_eq!(s.lines().count(), 3 + 256);
        assert_eq!(curve_file_read(&s), Some(c));
        assert_eq!(curve_file_read("junk"), None);
    }

    #[test]
    fn calibrate_known_values() {
        let p = CalibrateParams::defaults();
        // The source color itself: w = 1, shift = (D - S)/(1 + 1e-7), truncated.
        let im = Image::new(1, 1, [13, 16, 16]);
        let o = calibrate(&im, im.rect(), &p).px[0];
        assert_eq!(o, [13 + 240, 16 + 223, 16 + 179]);
        // A single pair shifts every pixel by almost the same amount.
        let im = Image::new(1, 1, [100, 100, 100]);
        let o = calibrate(&im, im.rect(), &p).px[0];
        assert_eq!(o, [255, 255, 255]);
        // Two pairs: weights decide.
        let p = CalibrateParams {
            pairs: vec![([0, 0, 0], [10, 0, 0]), ([255, 255, 255], [255, 255, 255])],
        };
        let im = Image::new(1, 1, [0, 0, 0]);
        let o = calibrate(&im, im.rect(), &p).px[0];
        assert_eq!(o[0], 9); // 10/(1 + 1/195076 + 1e-7) → 9.99995 → 9
    }
}
