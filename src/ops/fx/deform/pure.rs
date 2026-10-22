//! Transformation → Deformations → Pure ("Pure deformation parameters").
//!
//! Four styles (Whirl, Wave, Concave mirror, Convex mirror), each with a
//! direction (whirl: clockwise / counter-clockwise; the others: horizontal,
//! vertical, radial). They are the "Deformations" mirrors and waves in 32-bit
//! fixed point, with rounding `muldiv` instead of truncating divisions and an
//! exact integer radius instead of a sqrt table.
//!
//! # Coordinates
//!
//! Everything runs in **ROI-local, bottom-up ("WA") coordinates in 1/16 px**:
//! a destination pixel `(i, j)` is evaluated at `(i·16, j·16)` where `j = 0` is
//! the **bottom** row of the ROI (the Custom tool's "Bottom To Top" direction
//! starts at row 0). The inverse mapping ([`PureMap::map`], one of ten
//! functions selected by style and direction) returns the source position,
//! also ·16.
//!
//! # Sampling (nearest / bilinear)
//!
//! If the source pixel `(sx>>4, sy>>4)` lies outside the ROI the destination
//! pixel is left unchanged. Otherwise: nearest = that pixel; bilinear = 4-bit
//! weights `T[a][b] = a·b·256/225` with fractions on a 1/15 scale, result
//! `>> 8`. Neighbors outside the ROI are read from the image (clamped); at the
//! image's right/top edge the fraction is dropped.

use crate::core::{Image, Rect, Rgb};
use crate::ops::fx::deform::common::clamp_roi;

/// Deformation style (combobox "Style", in list order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PureStyle {
    /// "Whirlpool" — clockwise / counter-clockwise. Default.
    Whirl,
    /// "Wave" — horizontal / vertical / radial.
    Wave,
    /// "Concave mirror" — horizontal / vertical / radial.
    Concave,
    /// "Convex mirror" — horizontal / vertical / radial.
    Convex,
}

/// Direction picker. For [`PureStyle::Whirl`] the list holds Clockwise /
/// Counter-clockwise; for the other styles Horizontal, Vertical, Radial (in
/// that list order). A direction that does not belong to the style is mapped
/// by its list index (`dir & 1` for whirl, `dir % 3` otherwise):
/// Horizontal ≙ Clockwise (index 0), Vertical ≙ Counter-clockwise (index 1),
/// Radial ≙ index 2 (whirl: clockwise).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PureDirection {
    Horizontal,
    Vertical,
    Radial,
    Clockwise,
    CounterClockwise,
}

impl PureDirection {
    /// The direction's list index.
    pub fn index(self) -> u32 {
        match self {
            PureDirection::Horizontal | PureDirection::Clockwise => 0,
            PureDirection::Vertical | PureDirection::CounterClockwise => 1,
            PureDirection::Radial => 2,
        }
    }
}

pub const PURE_PARAM_MIN: u32 = 1;
pub const PURE_PARAM_MAX: u32 = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct PureParams {
    pub style: PureStyle,
    pub direction: PureDirection,
    /// "Distortion" scrollbar 1..=50, default 10.
    pub distortion: u32,
    /// "Size" scrollbar 1..=50, default 10; used by Wave
    /// only (number of periods across the ROI).
    pub size: u32,
    /// "Interpolate" checkbox, default on.
    pub interpolate: bool,
}

impl Default for PureParams {
    fn default() -> Self {
        PureParams {
            style: PureStyle::Whirl,
            direction: PureDirection::Clockwise,
            distortion: 10,
            size: 10,
            interpolate: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Shared fixed-point helpers (also used by `custom`)
// ---------------------------------------------------------------------------

/// `muldiv(a, b, c)`: `a·b/c` with a 64-bit intermediate, rounded half away
/// from zero; `c == 0` gives −1. Computed in i64, so there is no 32-bit
/// overflow case.
pub fn muldiv(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return -1;
    }
    let t = a as i128 * b as i128;
    let c = c as i128;
    let q = (t.abs() + c.abs() / 2) / c.abs();
    let neg = (t < 0) != (c < 0);
    let q = if neg { -q } else { q };
    q.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// `trunc(sqrt(v))`, exact integer version.
pub fn isqrt(v: i64) -> i64 {
    if v <= 0 {
        return 0;
    }
    let mut r = (v as f64).sqrt() as i64;
    while r > 0 && r.saturating_mul(r) > v {
        r -= 1;
    }
    while (r + 1).saturating_mul(r + 1) <= v {
        r += 1;
    }
    r
}

/// Signed division by 4096 truncating toward zero.
#[inline]
fn div4096(v: i64) -> i64 {
    v / 4096
}

/// Bilinear weight table: `T[16a + b] = a·b·256/225`.
// T[15][15] = 256, not clamped to a byte (255), so integer positions are
// exact copies rather than one level darker; the same in the whole family.
#[inline]
fn weight(a: i64, b: i64) -> u32 {
    (a * b * 256 / 225) as u32
}

/// Source sampler over a ROI in bottom-up local coordinates (shared by all
/// styles). Returns `None` when the source pixel is outside the ROI
/// (destination left unchanged).
pub struct WaSampler<'a> {
    pub src: &'a Image,
    pub roi: Rect,
    pub interpolate: bool,
}

impl WaSampler<'_> {
    /// Local bottom-up `(lx, ly)` → image pixel, clamped to the image.
    fn get(&self, lx: i64, ly: i64) -> Rgb {
        let gx = self.roi.x as i64 + lx;
        let gy = self.roi.y as i64 + self.roi.h as i64 - 1 - ly;
        self.src.get_clamped(gx as isize, gy as isize)
    }

    pub fn sample(&self, sx: i64, sy: i64) -> Option<Rgb> {
        let (w, h) = (self.roi.w as i64, self.roi.h as i64);
        let (ix, iy) = (sx >> 4, sy >> 4);
        if ix < 0 || iy < 0 || ix >= w || iy >= h {
            return None;
        }
        if !self.interpolate {
            return Some(self.get(ix, iy));
        }
        let mut fx = sx & 15;
        let mut fy = sy & 15;
        // Last image column / top image row: no right/upper neighbor.
        if self.roi.x as i64 + ix >= self.src.w as i64 - 1 {
            fx = 0;
        }
        let gy = self.roi.y as i64 + h - 1 - iy;
        if gy <= 0 {
            fy = 0;
        }
        let p00 = self.get(ix, iy);
        let p10 = self.get(ix + 1, iy);
        let p11 = self.get(ix + 1, iy + 1);
        let p01 = self.get(ix, iy + 1);
        let w0 = weight(15 - fx, 15 - fy);
        let w1 = weight(fx, 15 - fy);
        let w2 = weight(fx, fy);
        let w3 = weight(15 - fx, fy);
        let mut out = [0u8; 3];
        for c in 0..3 {
            let s =
                w0 * p00[c] as u32 + w1 * p10[c] as u32 + w2 * p11[c] as u32 + w3 * p01[c] as u32;
            out[c] = (s >> 8).min(255) as u8;
        }
        Some(out)
    }
}

/// Run an inverse mapping (bottom-up local ·16 → ·16) over the ROI.
pub fn warp_roi(
    src: &Image,
    roi: Rect,
    interpolate: bool,
    map: impl Fn(i64, i64) -> (i64, i64),
) -> Image {
    let mut out = src.clone();
    let sampler = WaSampler {
        src,
        roi,
        interpolate,
    };
    for j in 0..roi.h {
        let ly = (roi.h - 1 - j) as i64;
        for i in 0..roi.w {
            let (sx, sy) = map((i as i64) << 4, ly << 4);
            if let Some(c) = sampler.sample(sx, sy) {
                out.set(roi.x + i, roi.y + j, c);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The mapping
// ---------------------------------------------------------------------------

/// π taken as `3.1415`.
#[allow(clippy::approx_constant)]
const PI_SHORT: f64 = 3.1415;
/// 2π, π, π/2, 3π/2 in the 4096-per-radian phase unit.
const TWO_PI: i64 = 0x6488;
const PI: i64 = 0x3244;
const HALF_PI: i64 = 0x1922;
const THREE_HALF_PI: i64 = 0x4b66;

/// Quarter-wave sine table: `S[i] = trunc(sin(i·3.1415/2048)·4096)`, i = 0..=1024.
pub fn sine_table() -> Vec<i64> {
    (0..=1024)
        .map(|i| ((i as f64 * PI_SHORT * 0.00048828125).sin() * 4096.0).trunc() as i64)
        .collect()
}

/// Inverse mapping state for a `w × h` ROI. All fields are 1/16 px unless
/// noted.
#[derive(Clone, Debug)]
pub struct PureMap {
    style: PureStyle,
    dir: u32,
    w: i64,
    h: i64,
    /// Semi-axes (w−1)·8, (h−1)·8.
    a: i64,
    b: i64,
    /// Center w·8, h·8.
    cx: i64,
    cy: i64,
    /// K = trunc(sqrt(64(w²+h²)))·75 / distortion.
    k: i64,
    size: i64,
    /// Wave amplitudes (x, y, radial) and whirl divisor.
    amp_x: i64,
    amp_y: i64,
    amp_r: i64,
    whirl_q: i64,
    sin_t: Vec<i64>,
}

impl PureMap {
    pub fn new(p: &PureParams, w: usize, h: usize) -> Self {
        let (w, h) = (w as i64, h as i64);
        let dist = p.distortion.clamp(PURE_PARAM_MIN, PURE_PARAM_MAX) as i64;
        let size = p.size.clamp(PURE_PARAM_MIN, PURE_PARAM_MAX) as i64;
        // (w²+h²)<<6, the sqrt and the semi-axes in i64: 32/16 bits would
        // wrap for ROIs above ~8000 px.
        let diag8 = isqrt((w * w + h * h) << 6);
        let a = (w - 1) * 8;
        let b = (h - 1) * 8;
        let dir = match p.style {
            PureStyle::Whirl => p.direction.index() & 1,
            _ => p.direction.index() % 3,
        };
        PureMap {
            style: p.style,
            dir,
            w,
            h,
            a,
            b,
            cx: w * 8,
            cy: h * 8,
            k: diag8 * 75 / dist,
            size,
            amp_x: ((w * dist / size) / 50) << 3,
            amp_y: ((h * dist / size) / 50) << 3,
            amp_r: ((a * dist / size) / 50) >> 1,
            whirl_q: ((a * a / dist) * 50 / PI).max(1),
            sin_t: sine_table(),
        }
    }

    /// Sine of a phase in 4096-per-radian units (2π = 25736), ·4096.
    pub fn sin(&self, ph: i64) -> i64 {
        // rem_euclid keeps a negative phase inside the table.
        let d = ph.rem_euclid(TWO_PI);
        let idx = |v: i64| ((v << 11) / PI).clamp(0, 1024) as usize;
        if d < HALF_PI {
            self.sin_t[idx(d)]
        } else if d < PI {
            self.sin_t[idx(PI - d)]
        } else if d < THREE_HALF_PI {
            -self.sin_t[idx(d - PI)]
        } else {
            -self.sin_t[idx(TWO_PI - d)]
        }
    }

    /// cos(ph) = sin(ph + π/2).
    pub fn cos(&self, ph: i64) -> i64 {
        self.sin(ph + HALF_PI)
    }

    fn squash(&self, dy: i64) -> i64 {
        muldiv(dy, self.a, self.b)
    }

    fn unsquash(&self, sy: i64) -> i64 {
        muldiv(sy - self.cx, self.b, self.a) + self.cy
    }

    fn in_w16(&self, v: i64) -> bool {
        v >= 0 && v < self.w << 4
    }

    /// Inverse mapping: destination `(x, y)` (local, bottom-up, ·16) → source (·16).
    /// "No change" positions return `(x, y)`.
    pub fn map(&self, x: i64, y: i64) -> (i64, i64) {
        let (a, b, k, cx, cy) = (self.a, self.b, self.k, self.cx, self.cy);
        let dx = x - cx;
        let dy = y - cy;
        match (self.style, self.dir) {
            // ---- Concave mirror -------------------------------------------
            (PureStyle::Concave, 0) => {
                // horizontal
                let sx = cx + muldiv(dx, k - dx.abs(), k - a);
                if !self.in_w16(sx) {
                    return (x, y);
                }
                (sx, y)
            }
            (PureStyle::Concave, 1) => {
                // vertical
                let sy = cy + muldiv(dy, k - dy.abs(), k - b);
                if sy < 0 || sy >= self.h << 4 {
                    return (x, y);
                }
                (x, sy)
            }
            (PureStyle::Concave, _) | (PureStyle::Convex, 2) => {
                // radial
                let v = self.squash(dy);
                let r = isqrt(dx * dx + v * v);
                if r > a {
                    return (x, y);
                }
                let (num, den) = if self.style == PureStyle::Concave {
                    (k - r, k - a)
                } else {
                    (k / 2 + r, k / 2 + a)
                };
                let sx = cx + muldiv(dx, num, den);
                let sv = cx + muldiv(v, num, den);
                if !self.in_w16(sx) || !self.in_w16(sv) {
                    return (x, y);
                }
                (sx, self.unsquash(sv))
            }
            // ---- Convex mirror (H/V have no range check) ------------------
            (PureStyle::Convex, 0) => (cx + muldiv(dx, k / 2 + dx.abs(), k / 2 + a), y),
            (PureStyle::Convex, _) => (x, cy + muldiv(dy, k / 2 + dy.abs(), k / 2 + b)),
            // ---- Wave ------------------------------------------------------
            (PureStyle::Wave, 0) | (PureStyle::Wave, 1) => {
                // horizontal (x) / vertical (y)
                let horiz = self.dir == 0;
                let (p, n, amp) = if horiz {
                    (x, self.w, self.amp_x)
                } else {
                    (y, self.h, self.amp_y)
                };
                // n − 1 at least 1: a 1-px ROI must not divide by zero.
                let phase = ((p >> 4) * TWO_PI) / (n - 1).max(1) * self.size;
                let sp = p + div4096(self.sin(phase) * amp);
                if (sp >> 4) >= n || sp < 0 {
                    return (x, y);
                }
                if horiz { (sp, y) } else { (x, sp) }
            }
            (PureStyle::Wave, _) => {
                // radial
                let v = self.squash(dy);
                let r = isqrt(dx * dx + v * v);
                if r == 0 || r > a {
                    return (x, y);
                }
                let phase = ((r >> 4) * TWO_PI) / (self.w - 1).max(1) * self.size;
                let d = div4096(self.sin(phase) * self.amp_r);
                let sx = dx + muldiv(d, dx, r) + cx;
                let sv = v + muldiv(d, v, r) + cx;
                if !self.in_w16(sx) || !self.in_w16(sv) {
                    return (x, y);
                }
                (sx, self.unsquash(sv))
            }
            // ---- Whirl -----------------------------------------------------
            (PureStyle::Whirl, _) => {
                // clockwise / counter-clockwise
                let v = self.squash(dy);
                let r = isqrt(dx * dx + v * v);
                if r == 0 || r > a {
                    return (x, y);
                }
                let ang = muldiv(r - a, r - a, self.whirl_q);
                let (c, s) = (self.cos(ang), self.sin(ang));
                let (sx, sv) = if self.dir == 0 {
                    (
                        div4096(c * dx) - div4096(s * v) + cx,
                        div4096(c * v) + div4096(s * dx) + cx,
                    )
                } else {
                    (
                        div4096(s * v) + div4096(c * dx) + cx,
                        div4096(c * v) - div4096(s * dx) + cx,
                    )
                };
                if !self.in_w16(sx) || !self.in_w16(sv) {
                    return (x, y);
                }
                (sx, self.unsquash(sv))
            }
        }
    }
}

/// Transformation → Deformations → Pure.
pub fn pure_deform(src: &Image, roi: Rect, params: &PureParams) -> Image {
    let Some(roi) = clamp_roi(roi, src.w, src.h) else {
        return src.clone();
    };
    let m = PureMap::new(params, roi.w, roi.h);
    warp_roi(src, roi, params.interpolate, |x, y| m.map(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::deform::common::{gradient, outside_unchanged};

    const STYLES: [PureStyle; 4] = [
        PureStyle::Whirl,
        PureStyle::Wave,
        PureStyle::Concave,
        PureStyle::Convex,
    ];
    const DIRS: [PureDirection; 5] = [
        PureDirection::Horizontal,
        PureDirection::Vertical,
        PureDirection::Radial,
        PureDirection::Clockwise,
        PureDirection::CounterClockwise,
    ];

    fn all_params() -> Vec<PureParams> {
        let mut v = Vec::new();
        for s in STYLES {
            for d in DIRS {
                for interpolate in [false, true] {
                    v.push(PureParams {
                        style: s,
                        direction: d,
                        interpolate,
                        ..Default::default()
                    });
                }
            }
        }
        v
    }

    #[test]
    fn muldiv_rounds_half_away() {
        assert_eq!(muldiv(7, 1, 2), 4);
        assert_eq!(muldiv(-7, 1, 2), -4);
        assert_eq!(muldiv(5, 3, 0), -1);
        assert_eq!(muldiv(-136, 1304, 1312), -135);
    }

    #[test]
    fn sine_table_values() {
        let t = sine_table();
        assert_eq!(t.len(), 1025);
        assert_eq!(t[0], 0);
        assert_eq!(t[1024], 4095); // sin(1.57075)·4096 truncated
        let m = PureMap::new(&PureParams::default(), 10, 10);
        assert_eq!(m.sin(HALF_PI), 4095);
        assert_eq!(m.cos(0), 4095);
        assert_eq!(m.sin(PI + HALF_PI), -4095);
    }

    #[test]
    fn known_mapping_values() {
        // 17×17 ROI, distortion 10: diag8 = 192, K = 1440, a = 128, cx = 136.
        let p = PureParams {
            style: PureStyle::Concave,
            direction: PureDirection::Horizontal,
            ..Default::default()
        };
        let m = PureMap::new(&p, 17, 17);
        assert_eq!(m.k, 1440);
        assert_eq!(m.map(0, 32), (1, 32));
        assert_eq!(m.map(136, 32), (136, 32));
        // Convex horizontal: x = 0 maps to −1 (outside → unchanged pixel).
        let p = PureParams {
            style: PureStyle::Convex,
            direction: PureDirection::Horizontal,
            ..Default::default()
        };
        assert_eq!(PureMap::new(&p, 17, 17).map(0, 32), (-1, 32));
        // Whirl: the center is a fixed point, outside the ellipse identity.
        let m = PureMap::new(&PureParams::default(), 17, 17);
        assert_eq!(m.map(136, 136), (136, 136));
        assert_eq!(m.map(0, 0), (0, 0));
    }

    #[test]
    fn deterministic_and_outside_untouched() {
        let img = gradient(40, 30);
        let roi = Rect {
            x: 5,
            y: 4,
            w: 25,
            h: 20,
        };
        for p in all_params() {
            let a = pure_deform(&img, roi, &p);
            assert_eq!(a, pure_deform(&img, roi, &p));
            assert!(outside_unchanged(&img, &a, roi));
        }
    }

    #[test]
    fn defaults_change_something() {
        // Wave amplitude is ((w·dist/size)/50)·8 /16 px: zero below 50 px at
        // the defaults, so use a 128-px image.
        let img = gradient(128, 128);
        let roi = img.rect();
        for s in STYLES {
            let p = PureParams {
                style: s,
                interpolate: false,
                ..Default::default()
            };
            assert_ne!(pure_deform(&img, roi, &p), img, "{s:?}");
        }
    }

    #[test]
    fn degenerate_sizes_do_not_panic() {
        for (w, h) in [(1, 1), (1, 9), (9, 1), (2, 2), (3, 7)] {
            let img = gradient(w, h);
            for p in all_params() {
                for d in [1u32, 50] {
                    for s in [1u32, 50] {
                        let q = PureParams {
                            distortion: d,
                            size: s,
                            ..p.clone()
                        };
                        let _ = pure_deform(&img, img.rect(), &q);
                        let _ = pure_deform(
                            &img,
                            Rect {
                                x: w - 1,
                                y: h - 1,
                                w: 5,
                                h: 5,
                            },
                            &q,
                        );
                        let _ = pure_deform(
                            &img,
                            Rect {
                                x: 0,
                                y: 0,
                                w: 0,
                                h: 0,
                            },
                            &q,
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn extreme_params_clamped() {
        let img = gradient(20, 20);
        let p = PureParams {
            distortion: 0,
            size: u32::MAX,
            style: PureStyle::Wave,
            ..Default::default()
        };
        let q = PureParams {
            distortion: 1,
            size: 50,
            ..p.clone()
        };
        assert_eq!(
            pure_deform(&img, img.rect(), &p),
            pure_deform(&img, img.rect(), &q)
        );
    }
}
