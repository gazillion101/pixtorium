//! Transformation → Deformations → Custom ("Custom deformation parameters").
//!
//! The user draws a "mirror shape": a 256-entry signed profile `curve[i]`
//! (−128..=127, 0 = flat; the curve box shows `curve + 128`, 0..255 bottom to
//! top). The image is "laid" on that surface: a destination distance `t`
//! along the chosen direction takes its source from the **arc length** of the
//! profile up to `t`, normalized so that the full extent maps onto itself.
//! A flat profile is the identity; bumps stretch, slopes compress.
//!
//! Algorithm (setup → table → map):
//! 1. `N` = table length: Radial `max(w,h)/2+1`, Horizontal `w/2+1`,
//!    Vertical `h/2+1`, Left-to-right `w`, Bottom-to-top `h`.
//! 2. Resample the curve to `N+1` points (linear, ·16):
//!    for i in 1..256: `hi = muldiv(i,N,255)`, `lo = muldiv(i−1,N,255)`,
//!    `P[j] = ((c[i−1]·(hi−j) + c[i]·(j−lo))·16) / max(hi−lo,1)` for lo ≤ j ≤ hi.
//! 3. Arc length: `d = ((P[i+1]−P[i])·strength)/128` (trunc),
//!    `P[i] = Σ_{k<i} trunc(sqrt(d_k² + 256))` for i < N;
//!    `R = (N−1)·16`, `L = max(P[N−1], 1)`.
//! 4. Map (1/16 px, ROI-local, bottom-up):
//!    * Radial: `s = muldiv(R,dx²,(8w)²) + muldiv(R,dy²,(8h)²)` with
//!      `dx = x−8w`, `dy = y−8h` (note: **ρ², not ρ**); identity if `s = 0` or
//!      `s ≥ R`; `v = P` at `s/16` (1/15-step interpolation if `s < R−15`),
//!      `m = muldiv(v,R,L)`, `src = center + muldiv(d, m, s)`.
//!    * Horizontal/Vertical: mirrored about `R`: `t = |x−R|`,
//!      `src = R ± muldiv(P[t>>4], R, L)`.
//!    * Left-to-right / Bottom-to-top: `src = P[x>>4]·R/L` (trunc).
//! 5. Sampling as in [`crate::ops::fx::deform::pure`] (out-of-ROI source → pixel unchanged).

use crate::core::{Image, Rect};
use crate::ops::fx::deform::common::clamp_roi;
use crate::ops::fx::deform::pure::{isqrt, muldiv, warp_roi};

/// Direction picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomDirection {
    /// "Radial" — elliptical, from the ROI center. Default.
    Radial,
    /// "Horizontal" — symmetric about the vertical center line.
    Horizontal,
    /// "Vertical" — symmetric about the horizontal center line.
    Vertical,
    /// "Left To Right" — profile runs from the left edge.
    LeftToRight,
    /// "Bottom To Top" — profile runs from the bottom edge.
    BottomToTop,
}

pub const STRENGTH_MIN: u32 = 10;
pub const STRENGTH_MAX: u32 = 256;
pub const CURVE_LEN: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub struct CustomParams {
    pub direction: CustomDirection,
    /// "Strength" scrollbar 10..=256, default 10;
    /// the profile height scale is `strength/128` px per curve unit.
    pub strength: u32,
    /// "Interpolate" checkbox, default on.
    pub interpolate: bool,
    /// Mirror shape, signed (UI value − 128). Default flat (Reset).
    pub curve: [i8; CURVE_LEN],
}

impl Default for CustomParams {
    fn default() -> Self {
        CustomParams {
            direction: CustomDirection::Radial,
            strength: 10,
            interpolate: true,
            curve: [0; CURVE_LEN],
        }
    }
}

/// Table length `N` for a `w × h` ROI.
pub fn table_len(dir: CustomDirection, w: usize, h: usize) -> usize {
    match dir {
        CustomDirection::Radial => w.max(h) / 2 + 1,
        CustomDirection::Horizontal => w / 2 + 1,
        CustomDirection::Vertical => h / 2 + 1,
        CustomDirection::LeftToRight => w,
        CustomDirection::BottomToTop => h,
    }
    .max(1)
}

/// Resampled profile ·16, `N+1` entries (first pass of the table build).
pub fn resample_curve(curve: &[i8; CURVE_LEN], n: usize) -> Vec<i64> {
    let n = n as i64;
    let mut p = vec![0i64; n as usize + 1];
    p[0] = curve[0] as i64;
    for i in 1..CURVE_LEN as i64 {
        let hi = muldiv(i, n, 255);
        let lo = muldiv(i - 1, n, 255);
        let (c0, c1) = (curve[i as usize - 1] as i64, curve[i as usize] as i64);
        for j in lo..=hi.min(n) {
            p[j as usize] = if hi == lo {
                // A degenerate interval (hi == lo) takes c1·16 instead of the
                // (c0·0 + c1·0)·16 / 1 = 0 the general formula would give.
                c1 << 4
            } else {
                ((c0 * (hi - j) + c1 * (j - lo)) << 4) / (hi - lo)
            };
        }
    }
    p
}

/// Cumulative arc-length table: entries `0..N` (index N keeps the
/// resampled height).
pub fn profile_table(curve: &[i8; CURVE_LEN], n: usize, strength: u32) -> Vec<i64> {
    let strength = strength.clamp(STRENGTH_MIN, STRENGTH_MAX) as i64;
    let mut p = resample_curve(curve, n);
    let mut acc = 0i64;
    for i in 0..n {
        let d = ((p[i + 1] - p[i]) * strength) / 128;
        let step = isqrt(d * d + 256);
        p[i] = acc;
        acc += step;
    }
    p
}

/// Inverse mapping for a `w × h` ROI.
#[derive(Clone, Debug)]
pub struct CustomMap {
    dir: CustomDirection,
    w: i64,
    h: i64,
    /// `(N−1)·16`.
    r: i64,
    /// Total length `max(P[N−1], 1)`.
    l: i64,
    p: Vec<i64>,
}

impl CustomMap {
    pub fn new(params: &CustomParams, w: usize, h: usize) -> Self {
        let n = table_len(params.direction, w, h);
        let p = profile_table(&params.curve, n, params.strength);
        CustomMap {
            dir: params.direction,
            w: w as i64,
            h: h as i64,
            r: (n as i64 - 1) * 16,
            l: p[n - 1].max(1),
            p,
        }
    }

    fn at(&self, i: i64) -> i64 {
        self.p[i.clamp(0, self.p.len() as i64 - 1) as usize]
    }

    /// Mirrored about `R` (Horizontal and Vertical).
    fn mirrored(&self, v: i64) -> i64 {
        let c = self.r - v;
        if c > 0 {
            self.r - muldiv(self.at(c >> 4), self.r, self.l)
        } else {
            self.r + muldiv(self.at((v - self.r) >> 4), self.r, self.l)
        }
    }

    /// Destination `(x, y)` (local, bottom-up, ·16) → source (·16).
    pub fn map(&self, x: i64, y: i64) -> (i64, i64) {
        let (r, l) = (self.r, self.l);
        match self.dir {
            CustomDirection::Radial => {
                let dx = x - self.w * 8;
                let dy = y - self.h * 8;
                let nx = (self.w * 8) * (self.w * 8);
                let ny = (self.h * 8) * (self.h * 8);
                // 64-bit dx², dy²: 32 bits would overflow above ~5800 px.
                let s = muldiv(r, dx * dx, nx) + muldiv(r, dy * dy, ny);
                if s == 0 || s >= r {
                    return (x, y);
                }
                let k = s >> 4;
                let v = if s < r - 15 {
                    let f = s & 15;
                    (self.at(k + 1) * f + self.at(k) * (15 - f)) / 15
                } else {
                    self.at(k)
                };
                let m = muldiv(v, r, l);
                (muldiv(dx, m, s) + self.w * 8, muldiv(dy, m, s) + self.h * 8)
            }
            CustomDirection::Horizontal => (self.mirrored(x), y),
            CustomDirection::Vertical => (x, self.mirrored(y)),
            // P·R in i64: 32 bits would overflow on big ROIs / strong curves.
            CustomDirection::LeftToRight => (self.at(x >> 4) * r / l, y),
            CustomDirection::BottomToTop => (x, self.at(y >> 4) * r / l),
        }
    }
}

/// Transformation → Deformations → Custom.
pub fn custom_deform(src: &Image, roi: Rect, params: &CustomParams) -> Image {
    let Some(roi) = clamp_roi(roi, src.w, src.h) else {
        return src.clone();
    };
    // A flat (reset) curve does nothing: the picture is returned unchanged.
    if params.curve.iter().all(|&c| c == 0) {
        return src.clone();
    }
    let m = CustomMap::new(params, roi.w, roi.h);
    warp_roi(src, roi, params.interpolate, |x, y| m.map(x, y))
}

// ---------------------------------------------------------------------------
// Curve editing helpers (dialog buttons)
// ---------------------------------------------------------------------------

/// "Smooth" button: radius 8 — 17-tap box filter with
/// edge clamping, C division (truncation toward zero).
pub fn smooth_curve(curve: &[i8; CURVE_LEN]) -> [i8; CURVE_LEN] {
    smooth_curve_radius(curve, 8)
}

pub fn smooth_curve_radius(curve: &[i8; CURVE_LEN], r: usize) -> [i8; CURVE_LEN] {
    let r = r.min(CURVE_LEN) as i64;
    let mut out = [0i8; CURVE_LEN];
    for (i, o) in out.iter_mut().enumerate() {
        let sum: i64 = (-r..=r)
            .map(|j| curve[(i as i64 + j).clamp(0, CURVE_LEN as i64 - 1) as usize] as i64)
            .sum();
        *o = (sum / (2 * r + 1)) as i8;
    }
    out
}

/// "Invert" button: reverses the curve left↔right (swap `c[i]`, `c[255−i]`).
pub fn invert_curve(curve: &[i8; CURVE_LEN]) -> [i8; CURVE_LEN] {
    let mut out = *curve;
    out.reverse();
    out
}

/// Freehand box → curve (line style 0). `ys[x]` is the drawn
/// y (client pixels, 0 = top) for every client column, `width`/`height` the
/// client rect size: `c[i] = clamp(255·(height − ys[i·width/255]) / height, 0, 255) − 128`.
pub fn curve_from_freehand(ys: &[i32], width: i32, height: i32) -> [i8; CURVE_LEN] {
    let mut out = [0i8; CURVE_LEN];
    if ys.is_empty() || height <= 0 {
        return out;
    }
    for (i, o) in out.iter_mut().enumerate() {
        let idx = ((i as i64 * width.max(0) as i64) / 255).clamp(0, ys.len() as i64 - 1) as usize;
        let v = (255 * (height as i64 - ys[idx] as i64) / height as i64).clamp(0, 255);
        *o = (v - 128) as i8;
    }
    out
}

/// Convenience: piecewise-linear curve through knots `(x, y)` in the control's
/// 0..=255 space (y up). Not a spline: the curve control's own
/// quadratic/cubic interpolator hands over the finished 256-byte table.
pub fn curve_from_knots_linear(knots: &[(u8, u8)]) -> [i8; CURVE_LEN] {
    let mut k: Vec<(i64, i64)> = knots.iter().map(|&(x, y)| (x as i64, y as i64)).collect();
    k.sort_by_key(|p| p.0);
    k.dedup_by_key(|p| p.0);
    let mut out = [0i8; CURVE_LEN];
    if k.is_empty() {
        return out;
    }
    for (i, o) in out.iter_mut().enumerate() {
        let x = i as i64;
        let y = match k.iter().position(|p| p.0 >= x) {
            None => k[k.len() - 1].1,
            Some(0) => k[0].1,
            Some(j) => {
                let (x0, y0) = k[j - 1];
                let (x1, y1) = k[j];
                y0 + (y1 - y0) * (x - x0) / (x1 - x0)
            }
        };
        *o = (y.clamp(0, 255) - 128) as i8;
    }
    out
}

// ---------------------------------------------------------------------------
// Curve files (load and save)
// ---------------------------------------------------------------------------

/// Header magic (sic).
pub const CURVE_FILE_MAGIC: &str = "Curve FIle";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CurveFileError {
    /// First line does not start with [`CURVE_FILE_MAGIC`] ("not a curves file").
    NotCurveFile,
    /// Curve count is not 1 or the signed flag is not set.
    WrongLayout,
    /// Fewer than 256 data lines ("Unexpected end of file...").
    UnexpectedEof,
}

/// C `atoi`: optional leading blanks, sign, digits; garbage → 0.
fn atoi(s: &str) -> i64 {
    let s = s.trim_start_matches([' ', '\t']);
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut v: i64 = 0;
    for b in rest.bytes().take_while(|b| b.is_ascii_digit()) {
        v = (v * 10 + (b - b'0') as i64).min(1 << 40);
    }
    if neg { -v } else { v }
}

/// Write a single signed curve (text mode, CRLF line ends):
/// `Curve FIle`, `1 ;Curves`, `1 ;Signed`, then 256 lines `"%.3d \n"`.
pub fn curve_file_write(curve: &[i8; CURVE_LEN]) -> String {
    let mut s = format!("{CURVE_FILE_MAGIC}\r\n1 ;Curves\r\n1 ;Signed\r\n");
    for &c in curve {
        let c = c as i32;
        if c < 0 {
            s.push_str(&format!("-{:03} \r\n", -c));
        } else {
            s.push_str(&format!("{c:03} \r\n"));
        }
    }
    s
}

/// Read a curve file holding one signed curve.
/// Values are clamped to −128..=127; on each data line only the first number is used.
pub fn curve_file_read(text: &str) -> Result<[i8; CURVE_LEN], CurveFileError> {
    let mut lines = text.lines();
    let magic = lines.next().ok_or(CurveFileError::NotCurveFile)?;
    if !magic.starts_with(CURVE_FILE_MAGIC) {
        return Err(CurveFileError::NotCurveFile);
    }
    let n = atoi(lines.next().ok_or(CurveFileError::WrongLayout)?);
    let signed = atoi(lines.next().ok_or(CurveFileError::WrongLayout)?) != 0;
    if n != 1 || !signed {
        return Err(CurveFileError::WrongLayout);
    }
    let mut out = [0i8; CURVE_LEN];
    for o in out.iter_mut() {
        let line = lines.next().ok_or(CurveFileError::UnexpectedEof)?;
        *o = atoi(line).clamp(-128, 127) as i8;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::deform::common::{gradient, outside_unchanged};

    const DIRS: [CustomDirection; 5] = [
        CustomDirection::Radial,
        CustomDirection::Horizontal,
        CustomDirection::Vertical,
        CustomDirection::LeftToRight,
        CustomDirection::BottomToTop,
    ];

    fn bump() -> [i8; CURVE_LEN] {
        let mut c = [0i8; CURVE_LEN];
        for (i, v) in c.iter_mut().enumerate() {
            *v = (((i as f64) * std::f64::consts::PI / 255.0).sin() * 120.0) as i8;
        }
        c
    }

    #[test]
    fn flat_profile_is_identity_mapping() {
        let p = CustomParams::default();
        for d in DIRS {
            let m = CustomMap::new(
                &CustomParams {
                    direction: d,
                    ..p.clone()
                },
                21,
                15,
            );
            for (x, y) in [(0, 0), (16, 32), (160, 112), (320, 224)] {
                assert_eq!(m.map(x, y), (x, y), "{d:?}");
            }
        }
        let t = profile_table(&[0; CURVE_LEN], 5, 10);
        assert_eq!(&t[..5], &[0, 16, 32, 48, 64]);
    }

    #[test]
    fn known_profile_values() {
        // Linear ramp −128..127 over N = 255: P steps follow sqrt(d²+256).
        let mut c = [0i8; CURVE_LEN];
        for (i, v) in c.iter_mut().enumerate() {
            *v = (i as i32 - 128) as i8;
        }
        let r = resample_curve(&c, 255);
        assert_eq!(r[0], -128 * 16);
        assert_eq!(r[255], 127 * 16);
        let t = profile_table(&c, 255, 128);
        // d = 16 per step → trunc(sqrt(512)) = 22.
        assert_eq!(t[1], 22);
        assert_eq!(t[10], 220);
        // Degenerate interval fix: N small keeps the last height.
        let r = resample_curve(&[5; CURVE_LEN], 10);
        assert_eq!(r[10], 80);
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
        for d in DIRS {
            for interpolate in [false, true] {
                let p = CustomParams {
                    direction: d,
                    interpolate,
                    strength: 200,
                    curve: bump(),
                };
                let a = custom_deform(&img, roi, &p);
                assert_eq!(a, custom_deform(&img, roi, &p));
                assert!(outside_unchanged(&img, &a, roi));
                assert_ne!(a, img, "{d:?}");
            }
        }
    }

    #[test]
    fn flat_curve_returns_source() {
        let img = gradient(16, 16);
        assert_eq!(
            custom_deform(&img, img.rect(), &CustomParams::default()),
            img
        );
    }

    #[test]
    fn degenerate_sizes_do_not_panic() {
        let mut extreme = [127i8; CURVE_LEN];
        for v in extreme.iter_mut().step_by(2) {
            *v = -128;
        }
        for (w, h) in [(1, 1), (1, 9), (9, 1), (2, 2), (3, 7)] {
            let img = gradient(w, h);
            for d in DIRS {
                for curve in [bump(), extreme] {
                    for strength in [0, 10, 256, u32::MAX] {
                        let p = CustomParams {
                            direction: d,
                            strength,
                            interpolate: true,
                            curve,
                        };
                        let _ = custom_deform(&img, img.rect(), &p);
                        let _ = custom_deform(
                            &img,
                            Rect {
                                x: w - 1,
                                y: h - 1,
                                w: 4,
                                h: 4,
                            },
                            &p,
                        );
                        let _ = custom_deform(
                            &img,
                            Rect {
                                x: 0,
                                y: 0,
                                w: 0,
                                h: 3,
                            },
                            &p,
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn curve_helpers() {
        let c = bump();
        assert_eq!(smooth_curve(&[7; CURVE_LEN]), [7; CURVE_LEN]);
        let inv = invert_curve(&c);
        assert_eq!(inv[0], c[255]);
        assert_eq!(invert_curve(&inv), c);
        assert_eq!(curve_from_freehand(&[54; 55], 54, 54), [-128; CURVE_LEN]);
        assert_eq!(curve_from_freehand(&[0; 55], 54, 54), [127; CURVE_LEN]);
        let k = curve_from_knots_linear(&[(0, 128), (255, 128)]);
        assert_eq!(k, [0; CURVE_LEN]);
        let k = curve_from_knots_linear(&[(0, 0), (255, 255)]);
        assert_eq!((k[0], k[255]), (-128, 127));
    }

    #[test]
    fn pmc_roundtrip_and_errors() {
        let c = bump();
        let mut neg = c;
        neg[3] = -5;
        let text = curve_file_write(&neg);
        assert!(text.starts_with("Curve FIle\r\n1 ;Curves\r\n1 ;Signed\r\n"));
        assert!(text.contains("-005 \r\n"));
        assert_eq!(curve_file_read(&text), Ok(neg));
        assert_eq!(curve_file_read("Bad\n"), Err(CurveFileError::NotCurveFile));
        assert_eq!(
            curve_file_read("Curve FIle\n1\n0\n"),
            Err(CurveFileError::WrongLayout)
        );
        assert_eq!(
            curve_file_read("Curve FIle\n1\n1\n5\n"),
            Err(CurveFileError::UnexpectedEof)
        );
        let mut big = String::from("Curve FIle\n1 ;Curves\n1 ;Signed\n");
        for _ in 0..256 {
            big.push_str("  999 \n");
        }
        assert_eq!(curve_file_read(&big), Ok([127; CURVE_LEN]));
    }
}
