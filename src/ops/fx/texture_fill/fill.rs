//! Fill area: Color (six methods), Gradient (five kinds, including free
//! angle and fractal), Rainbow, Patch.  Pattern fill (Tiled/Scaled/Fitted)
//! lives in `crate::ops::fill::pattern_*`.
//!
//! Row numbers are bottom-up like the work areas (see `util`).

use crate::core::{Image, LcgRand, Mask, Rect, Rgb};

use crate::ops::fx::texture_fill::strand::{ErosionGen, FlucGen, MAX_EROSION_DEGREE, RandomGen};
use crate::ops::fx::texture_fill::util::{bu, clamp_u8, max3, roi_bu, roi_x};

// ===========================================================================
// Fractal ("plasma") generator
// ===========================================================================

/// Signed 8-bit midpoint-displacement field.
/// The area is covered by `n` square-ish blocks (`n = ceil(long/short)`),
/// each subdivided recursively (see `Plasma::subdivide`).
#[derive(Clone, Debug)]
pub struct Plasma {
    pub w: usize,
    pub h: usize,
    pub v: Vec<i8>,
}

/// "Unset" marker: the work area starts filled with 0x80 and only
/// midpoints still at 0x80 are computed (results are clamped to ±127).
const UNSET: i8 = -128;

/// `rand() % (2a+1) - a` in 16 bits.
#[inline]
fn rnd(rng: &mut LcgRand, amp: i32) -> i32 {
    let span = 2 * amp + 1;
    ((rng.rand() % span.max(1)) as i16).wrapping_sub(amp as i16) as i32
}

/// The corner values use a CLAMP macro that re-evaluates its argument:
/// up to four `rand()` calls; with amplitudes <= 100 it always returns the
/// fourth draw.
fn rnd_clamped(rng: &mut LcgRand, amp: i32) -> i8 {
    let r1 = rnd(rng, amp);
    let a = if r1 < -127 { -127 } else { rnd(rng, amp) };
    if a > 127 {
        return 127;
    }
    let r3 = rnd(rng, amp);
    if r3 < -127 { -127 } else { rnd(rng, amp) as i8 }
}

impl Plasma {
    fn get(&self, x: usize, y: usize) -> i32 {
        self.v[y * self.w + x] as i32
    }
    fn set(&mut self, x: usize, y: usize, v: i32) {
        self.v[y * self.w + x] = v as i8;
    }

    /// A `width` x `height` field with amplitude `depth` (the fractal depth,
    /// or 80 for the gradient and rainbow) and `relax` (the relaxation, or
    /// 0).  Pass any seed.
    ///
    /// In the tall layout (h >= w) the left corner (0, y1) of each block is
    /// set, as in the wide layout, so no corner stays unset (which would
    /// leave dark notches down the left edge).
    pub fn new(w: usize, h: usize, depth: i32, relax: i32, rng: &mut LcgRand) -> Option<Plasma> {
        if w == 0 || h == 0 {
            return None;
        }
        let (ww, hh, n, s) = if h >= w {
            let n = h.div_ceil(w);
            (w, w.checked_mul(n)?, n, w)
        } else {
            let n = w.div_ceil(h);
            (h.checked_mul(n)?, h, n, h)
        };
        let area = ww.checked_mul(hh)?;
        if area > 2 * crate::core::MAX_PIXELS {
            return None;
        }
        let amp = depth.clamp(0, 127);
        let relax = relax.clamp(-10, 10);
        let mut p = Plasma {
            w: ww,
            h: hh,
            v: vec![UNSET; area],
        };
        let c = rnd_clamped(rng, amp);
        p.set(0, 0, c as i32);
        if h >= w {
            let c = rnd_clamped(rng, amp);
            p.set(ww - 1, 0, c as i32);
            let mut y0 = 0;
            for _ in 0..n {
                let y1 = (s + y0).min(hh - 1);
                let c = rnd_clamped(rng, amp);
                p.set(0, y1, c as i32);
                let c = rnd_clamped(rng, amp);
                p.set(ww - 1, y1, c as i32);
                p.subdivide(0, y0, ww - 1, y1 - y0, amp, relax, rng);
                y0 += s;
            }
        } else {
            let c = rnd_clamped(rng, amp);
            p.set(0, hh - 1, c as i32);
            let mut x0 = 0;
            for _ in 0..n {
                let x1 = (s + x0).min(ww - 1);
                let c = rnd_clamped(rng, amp);
                p.set(x1, 0, c as i32);
                let c = rnd_clamped(rng, amp);
                p.set(x1, hh - 1, c as i32);
                p.subdivide(x0, 0, x1 - x0, hh - 1, amp, relax, rng);
                x0 += s;
            }
        }
        Some(p)
    }

    /// `(x, y, w, h, amp)`: fill the unset edge midpoints
    /// (average of the two ends + `rnd*7/10`) and the center (average of
    /// the four corners + `rnd*17/20`), clamp to ±127, recurse into the
    /// quadrants with `amp' = (50 - relax) * amp / 50`.
    #[allow(clippy::too_many_arguments)]
    fn subdivide(
        &mut self,
        mut x: usize,
        mut y: usize,
        mut w: usize,
        mut h: usize,
        mut amp: i32,
        relax: i32,
        rng: &mut LcgRand,
    ) {
        if w == 0 {
            return;
        }
        loop {
            if h == 0 {
                return;
            }
            let hw = w / 2;
            let hh = h / 2;
            let edge = |a: i32, b: i32, rng: &mut LcgRand| -> i32 {
                let avg = (a + b) / 2;
                (avg + rnd(rng, amp) * 7 / 10).clamp(-127, 127)
            };
            if hw != 0 {
                let mx = x + hw;
                if self.get(mx, y) == UNSET as i32 {
                    let v = edge(self.get(x, y), self.get(x + w, y), rng);
                    self.set(mx, y, v);
                }
                if self.get(mx, y + h) == UNSET as i32 {
                    let v = edge(self.get(x, y + h), self.get(x + w, y + h), rng);
                    self.set(mx, y + h, v);
                }
            }
            if hh != 0 {
                let my = y + hh;
                if self.get(x, my) == UNSET as i32 {
                    let v = edge(self.get(x, y), self.get(x, y + h), rng);
                    self.set(x, my, v);
                }
                if self.get(x + w, my) == UNSET as i32 {
                    let v = edge(self.get(x + w, y), self.get(x + w, y + h), rng);
                    self.set(x + w, my, v);
                }
                if hw != 0 && self.get(x + hw, my) == UNSET as i32 {
                    let sum = self.get(x, y)
                        + self.get(x, y + h)
                        + self.get(x + w, y)
                        + self.get(x + w, y + h);
                    let v = (sum / 4 + rnd(rng, amp) * 17 / 20).clamp(-127, 127);
                    self.set(x + hw, my, v);
                }
            }
            let amp2 = ((50 - relax) * amp / 50).clamp(0, 16000);
            if hw >= 2 || hh >= 2 {
                self.subdivide(x, y, hw, hh, amp2, relax, rng);
            }
            if hw >= 2 || h - hh >= 2 {
                self.subdivide(x, y + hh, hw, h - hh, amp2, relax, rng);
            }
            if w - hw >= 2 || hh >= 2 {
                self.subdivide(x + hw, y, w - hw, hh, amp2, relax, rng);
            }
            if w - hw >= 2 || h - hh >= 2 {
                x += hw;
                y += hh;
                w -= hw;
                h -= hh;
                amp = amp2;
                continue;
            }
            return;
        }
    }
}

// ===========================================================================
// Fill ▸ Color
// ===========================================================================

/// "Method" of the Color fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ColorMethod {
    /// 0 — every pixel = the color.
    #[default]
    Plain,
    /// 1 — independent correlated noise per channel (InitFluc/PrepareFluc).
    Fluctuated,
    /// 2 — one correlated noise added to all channels.
    Fractured,
    /// 3 — erosion field.
    Eroded,
    /// 4 — plasma fractal.
    Fractal,
    /// 5 — one plasma per channel.
    ComplexFractal,
}

/// Parameters of Fill ▸ Color.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorFillParams {
    pub method: ColorMethod,
    /// Color, default 128,128,128.
    pub color: Rgb,
    /// Fluctuated "Depth": 1..=100, default 50.
    pub fluctuated_depth: i32,
    /// Fluctuated "Grain size": 1..=16 each, default 8×8.
    pub fluctuated_grain: (i32, i32),
    /// Fractured "Depth": 1..=100, default 50.
    pub fractured_depth: i32,
    /// Fractured "Grain size": 1..=16 each, default 8×8.
    pub fractured_grain: (i32, i32),
    /// Eroded "Scale": 1..=14, default 5.
    pub eroded_scale: i32,
    /// Eroded "Depth": 1..=100, default 50.
    pub eroded_depth: i32,
    /// Fractal "Relaxation": -10..=10, default 0.
    pub fractal_relaxation: i32,
    /// Fractal "Depth": 1..=100, default 50.
    pub fractal_depth: i32,
    /// RNG state before the run (default 1).
    pub seed: u32,
}

impl Default for ColorFillParams {
    fn default() -> Self {
        ColorFillParams {
            method: ColorMethod::Plain,
            color: [128, 128, 128],
            fluctuated_depth: 50,
            fluctuated_grain: (8, 8),
            fractured_depth: 50,
            fractured_grain: (8, 8),
            eroded_scale: 5,
            eroded_depth: 50,
            fractal_relaxation: 0,
            fractal_depth: 50,
            seed: 1,
        }
    }
}

/// Fill ▸ Color.  `maxc = max(R,G,B)` of the color.
///
/// * Fluctuated: `FlucGen(w+10, depth*8, grain_x, grain_y)`, no warm-up;
///   channel k gets `field_k[i+10] * maxc / 2040`.
/// * Fractured: `RandomGen(w+10, depth*8, grain_x, grain_y)` + 4 warm-up
///   rows; all channels get `n[i+10] * maxc / 2040`.
/// * Eroded: `ErosionGen(w, 400, scale)` + 4 warm-up rows; all channels get
///   `(n[i+16] * depth / 50) * maxc / 50`.
/// * Fractal: plasma over the area (depth, relaxation); all channels `+ v`.
/// * Complex fractal: three plasmas for R, G, B; a zero R or G of the
///   color is first raised to 1 (B is not).
pub fn color_fill(src: &Image, roi: Rect, p: &ColorFillParams) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let (yb0, h) = roi_bu(src, roi);
    if w == 0 || h == 0 {
        return out;
    }
    let col = p.color;
    let maxc = max3(col) as i32;
    let add = |c: Rgb, d: [i32; 3]| -> Rgb {
        [
            clamp_u8(c[0] as i32 + d[0]),
            clamp_u8(c[1] as i32 + d[1]),
            clamp_u8(c[2] as i32 + d[2]),
        ]
    };
    let mut rng = LcgRand::new(p.seed);
    let put = |out: &mut Image, r: usize, i: usize, c: Rgb| {
        let y = bu(src.h, yb0 + r);
        out.set(x0 + i, y, c);
    };
    match p.method {
        ColorMethod::Plain => {
            for r in 0..h {
                for i in 0..w {
                    put(&mut out, r, i, col);
                }
            }
        }
        ColorMethod::Fluctuated => {
            let (gx, gy) = p.fluctuated_grain;
            let depth = p.fluctuated_depth.clamp(1, 100);
            let mut g = FlucGen::new(w + 10, depth * 8, gx.clamp(1, 16), gy.clamp(1, 16));
            for r in 0..h {
                let f = g.next_row(&mut rng, w + 10);
                for i in 0..w {
                    let d = [
                        f[0][i + 10] as i32 * maxc / 2040,
                        f[1][i + 10] as i32 * maxc / 2040,
                        f[2][i + 10] as i32 * maxc / 2040,
                    ];
                    put(&mut out, r, i, add(col, d));
                }
            }
        }
        ColorMethod::Fractured => {
            let (gx, gy) = p.fractured_grain;
            let depth = p.fractured_depth.clamp(1, 100);
            let mut g = RandomGen::new(w + 10, depth * 8, gx.clamp(1, 16), gy.clamp(1, 16));
            for _ in 0..4 {
                g.next_row(&mut rng, w + 10);
            }
            for r in 0..h {
                let f = g.next_row(&mut rng, w + 10);
                for i in 0..w {
                    let d = f[i + 10] as i32 * maxc / 2040;
                    put(&mut out, r, i, add(col, [d; 3]));
                }
            }
        }
        ColorMethod::Eroded => {
            let depth = p.eroded_depth.clamp(1, 100);
            let mut g = ErosionGen::new(w, 400, p.eroded_scale.clamp(1, MAX_EROSION_DEGREE));
            for _ in 0..4 {
                g.next_row(&mut rng, w);
            }
            for r in 0..h {
                let f = g.next_row(&mut rng, w);
                for i in 0..w {
                    let d = (f[i + 16] as i32 * depth / 50) * maxc / 50;
                    put(&mut out, r, i, add(col, [d; 3]));
                }
            }
        }
        ColorMethod::Fractal | ColorMethod::ComplexFractal => {
            let depth = p.fractal_depth.clamp(1, 100);
            let relax = p.fractal_relaxation.clamp(-10, 10);
            let planes = if p.method == ColorMethod::Fractal {
                1
            } else {
                3
            };
            // One random stream continues across the planes.
            let mut fr = Vec::new();
            for _ in 0..planes {
                match Plasma::new(w, h, depth, relax, &mut rng) {
                    Some(pl) => fr.push(pl),
                    None => return out,
                }
            }
            let mut c = col;
            if planes == 3 {
                c[0] = c[0].max(1);
                c[1] = c[1].max(1);
            }
            for r in 0..h {
                for i in 0..w {
                    let d = if planes == 1 {
                        [fr[0].get(i, r); 3]
                    } else {
                        [fr[0].get(i, r), fr[1].get(i, r), fr[2].get(i, r)]
                    };
                    put(&mut out, r, i, add(c, d));
                }
            }
        }
    }
    out
}

// ===========================================================================
// Gradient / Rainbow geometry
// ===========================================================================

/// "Direction" of Fill ▸ Gradient and "Type" of Fill ▸ Rainbow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GradientKind {
    /// 0 — first color at the bottom row.
    #[default]
    Vertical,
    /// 1 — first color at the left.
    Horizontal,
    /// 2 — first color at the center ("Elliptic" icon).
    Radial,
    /// 3 — plasma fractal (amplitude 80, relaxation 0).
    Fractal,
    /// 4 — linear at a free angle.
    Free,
}

/// Per-area set-up shared by Fill ▸ Gradient and Fill ▸ Rainbow.
struct Geometry {
    kind: GradientKind,
    w: i64,
    h: i64,
    radius: i64,
    ellipse_k2: Option<f64>,
    angle: i64,
    cos: i64,
    sin: i64,
    len: i64,
}

impl Geometry {
    fn new(kind: GradientKind, w: usize, h: usize, elliptic: bool, angle: i32) -> Geometry {
        let (wi, hi) = (w as i64, h as i64);
        let mut g = Geometry {
            kind,
            w: wi,
            h: hi,
            radius: 1,
            ellipse_k2: None,
            angle: angle.clamp(0, 36000) as i64,
            cos: 0,
            sin: 0,
            len: 1,
        };
        match kind {
            GradientKind::Radial if elliptic => {
                g.radius = (wi / 2).max(1);
                let k = (wi as f32) / (hi as f32);
                g.ellipse_k2 = Some((k * k) as f64);
            }
            GradientKind::Radial => {
                let (wf, hf) = (wi as f64, hi as f64);
                g.radius = ((wf * wf * 0.25 + hf * hf * 0.25).sqrt() as i64).max(1);
            }
            GradientKind::Free => {
                let a = g.angle;
                let red = if a <= 9000 {
                    a
                } else if a <= 18000 {
                    a - 9000
                } else if a <= 27000 {
                    a - 18000
                } else {
                    a - 27000
                };
                // 0.00017453277777777779 = 3.14159/18000
                let rad = red as f64 * 0.000_174_532_777_777_777_79;
                g.cos = (rad.cos() * 4096.0) as i64;
                g.sin = (rad.sin() * 4096.0) as i64;
                let l = if a <= 9000 || (18000 < a && a <= 27000) {
                    hi * g.cos + wi * g.sin
                } else {
                    hi * g.sin + wi * g.cos
                };
                g.len = (l / 4096).max(1);
            }
            _ => {}
        }
        g
    }

    /// LUT index 0..=255 for radial/free (row offset r from the bottom,
    /// column offset i from the left).
    fn index(&self, r: i64, i: i64) -> usize {
        match self.kind {
            GradientKind::Radial => {
                let dy = r - self.h / 2;
                let dx = i - self.w / 2;
                let (dyf, dxf) = (dy as f64, dx as f64);
                let d2 = match self.ellipse_k2 {
                    Some(k2) => k2 * dyf * dyf + dxf * dxf,
                    None => dyf * dyf + dxf * dxf,
                };
                let dist = d2.sqrt() as i64;
                (dist * 255 / self.radius).clamp(0, 255) as usize
            }
            GradientKind::Free => {
                let a = self.angle;
                let ri = self.w - 1 - i;
                let rr = if a <= 9000 || a > 27000 {
                    r
                } else {
                    self.h - r
                };
                let v = if a <= 9000 {
                    self.cos * rr + self.sin * i
                } else if a <= 18000 {
                    self.cos * i + self.sin * rr
                } else if a <= 27000 {
                    self.cos * rr + self.sin * ri
                } else {
                    self.cos * ri + self.sin * rr
                };
                let v = v / 4096;
                (v * 255 / self.len).clamp(0, 255) as usize
            }
            _ => 0,
        }
    }
}

/// Shared driver: LUT size N (h / w / 256), LUT, fractal handling.
#[allow(clippy::too_many_arguments)]
fn run_lut_fill(
    src: &Image,
    roi: Rect,
    kind: GradientKind,
    elliptic: bool,
    angle: i32,
    seed: u32,
    lut_of: &dyn Fn(usize) -> Vec<Rgb>,
    fractal: &dyn Fn(i32, &[Rgb]) -> Rgb,
) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let (yb0, h) = roi_bu(src, roi);
    if w == 0 || h == 0 {
        return out;
    }
    let n = match kind {
        GradientKind::Vertical => h,
        GradientKind::Horizontal => w,
        _ => 256,
    };
    let lut = lut_of(n);
    let geo = Geometry::new(kind, w, h, elliptic, angle);
    let plasma = if kind == GradientKind::Fractal {
        let mut rng = LcgRand::new(seed);
        match Plasma::new(w, h, 80, 0, &mut rng) {
            Some(p) => Some(p),
            None => return out,
        }
    } else {
        None
    };
    for r in 0..h {
        let y = bu(src.h, yb0 + r);
        for i in 0..w {
            let c = match kind {
                GradientKind::Vertical => lut[r],
                GradientKind::Horizontal => lut[i],
                GradientKind::Fractal => {
                    let v = plasma.as_ref().map_or(0, |p| p.get(i, r));
                    fractal(v, &lut)
                }
                _ => lut[geo.index(r as i64, i as i64)],
            };
            out.set(x0 + i, y, c);
        }
    }
    out
}

// ===========================================================================
// Fill ▸ Gradient
// ===========================================================================

/// Parameters of Fill ▸ Gradient.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientParams {
    pub kind: GradientKind,
    /// "First color" (default white): at the bottom / left / center, LUT
    /// index 0.
    pub first: Rgb,
    /// "Second color" (default black): at the top / right / border.
    pub second: Rgb,
    /// Free angle in 1/100 degree, 0..=36000, default 4500.  With a line
    /// selection it is derived from the line:
    /// `atan2(...) * 18000/pi + 18000`.
    pub angle: i32,
    /// Radial only: the selection is an ellipse (`GetFragmentType == 2`):
    /// radius = w/2 and the vertical distance is scaled by w/h.
    pub elliptic: bool,
    /// Fractal only: seed.
    pub seed: u32,
}

impl Default for GradientParams {
    fn default() -> Self {
        GradientParams {
            kind: GradientKind::Vertical,
            first: [255, 255, 255],
            second: [0, 0, 0],
            angle: 4500,
            elliptic: false,
            seed: 1,
        }
    }
}

/// `lut[k] = (first*(N-k) + second*k) / N` per channel.
pub fn gradient_lut(first: Rgb, second: Rgb, n: usize) -> Vec<Rgb> {
    let n = n.max(1) as i64;
    (0..n)
        .map(|k| {
            let mut c = [0u8; 3];
            for j in 0..3 {
                c[j] = ((first[j] as i64 * (n - k) + second[j] as i64 * k) / n) as u8;
            }
            c
        })
        .collect()
}

/// Fill ▸ Gradient.
///
/// * Vertical: N = h, row offset r (from the bottom) -> lut[r].
/// * Horizontal: N = w, column offset i -> lut[i].
/// * Radial: N = 256, `idx = trunc(dist)*255/R`, dist from (w/2, h/2);
///   R = trunc(sqrt(w²/4 + h²/4)) (or w/2 for an ellipse selection).
/// * Fractal: plasma v (amp 80); each channel
///   `second + ((first - second) * (v + 127) >> 8)`.
/// * Free: N = 256; the angle is folded into [0°, 90°] with
///   `cos, sin = trunc(4096·cos/sin)`; projection length
///   `L = (h·cos + w·sin) >> 12` (or `h·sin + w·cos` in the 2nd/4th
///   quadrant), `idx = ((cos·a + sin·b) >> 12) * 255 / L` where (a, b) are
///   the row/column offsets measured from the corner the angle starts at.
pub fn gradient_fill(src: &Image, roi: Rect, p: &GradientParams) -> Image {
    let (first, second) = (p.first, p.second);
    run_lut_fill(
        src,
        roi,
        p.kind,
        p.elliptic,
        p.angle,
        p.seed,
        &|n| gradient_lut(first, second, n),
        &|v, _| {
            let t = v + 127;
            let mut c = [0u8; 3];
            for j in 0..3 {
                let (c1, c2) = (second[j] as i32, first[j] as i32);
                c[j] = clamp_u8(c1 + (((c2 - c1) * t) >> 8));
            }
            c
        },
    )
}

// ===========================================================================
// Fill ▸ Rainbow
// ===========================================================================

/// Parameters of Fill ▸ Rainbow.
#[derive(Clone, Debug, PartialEq)]
pub struct RainbowParams {
    /// "Type", same geometry as the gradient.
    pub kind: GradientKind,
    /// "Pureness" ("pastelness") 1..=180, default 90;
    /// saturation = 255 - pureness, so larger is paler.
    pub pureness: i32,
    /// "Angle" in 1/100 degree, default 4500 (Free type).
    pub angle: i32,
    pub elliptic: bool,
    pub seed: u32,
}

impl Default for RainbowParams {
    fn default() -> Self {
        RainbowParams {
            kind: GradientKind::Vertical,
            pureness: 90,
            angle: 4500,
            elliptic: false,
            seed: 1,
        }
    }
}

/// Integer HSV -> RGB: hue 0..0x600 (256 per sector), s, v
/// 0..255; integer, `v/4` precision for the non-maximal channels.
pub fn hsv1536_to_rgb(h: i32, s: i32, v: i32) -> Rgb {
    if s == 0 {
        let v = clamp_u8(v);
        return [v, v, v];
    }
    let h = if h == 0x600 { 0 } else { h };
    let f = h & 0xff;
    let v4 = v >> 2;
    let p = ((256 - s) * v4) >> 8;
    let q = ((256 - ((f * s) >> 8)) * v4) >> 8;
    let t = ((256 - (((255 - f) * s) >> 8)) * v4) >> 8;
    let (r, g, b) = match h >> 8 {
        0 => (v, t * 4, p * 4),
        1 => (q * 4, v, p * 4),
        2 => (p * 4, v, t * 4),
        3 => (p * 4, q * 4, v),
        4 => (t * 4, p * 4, v),
        _ => (v, p * 4, q * 4),
    };
    [clamp_u8(r), clamp_u8(g), clamp_u8(b)]
}

/// Rainbow LUT: `lut[k] = hsv(k*0x600/N, 255 - pureness, 255)`.
pub fn rainbow_lut(pureness: i32, n: usize) -> Vec<Rgb> {
    let n = n.max(1) as i64;
    let s = 255 - pureness.clamp(1, 180);
    (0..n)
        .map(|k| hsv1536_to_rgb((k * 0x600 / n) as i32, s, 255))
        .collect()
}

/// Fill ▸ Rainbow: the gradient
/// geometry with a hue-wheel LUT; the fractal type indexes the 256-entry
/// LUT with `clamp(trunc(v*10/8) + 128)`.
pub fn rainbow_fill(src: &Image, roi: Rect, p: &RainbowParams) -> Image {
    let pure = p.pureness;
    run_lut_fill(
        src,
        roi,
        p.kind,
        p.elliptic,
        p.angle,
        p.seed,
        &|n| rainbow_lut(pure, n),
        &|v, lut| {
            let idx = (v * 10 / 8 + 128).clamp(0, 255) as usize;
            lut[idx.min(lut.len() - 1)]
        },
    )
}

// ===========================================================================
// Fill ▸ Patch
// ===========================================================================

/// Fill ▸ Patch direction toggles: Horizontal default on, Vertical
/// default off.
#[derive(Clone, Debug, PartialEq)]
pub struct PatchParams {
    pub horizontal: bool,
    pub vertical: bool,
}

impl Default for PatchParams {
    fn default() -> Self {
        PatchParams {
            horizontal: true,
            vertical: false,
        }
    }
}

/// Fill ▸ Patch.  For a selected pixel let L/R be its
/// distances (counting itself) to the ends of its horizontal run and U/D to
/// the ends of its vertical run; A, B are the run's first/last pixels, C, E
/// the column run's ends.
///
/// * H = (A·R + B·L) / (L+R), V = (C·D + E·U) / (U+D) (per channel, trunc)
/// * both on: (H·wv + V·wh) / (wh+wv), wh = min(L,R), wv = min(U,D)
///
/// Runs are clipped to the ROI.  Unselected pixels are left as they are.
/// With both toggles off the image is returned unchanged.
pub fn patch(src: &Image, roi: Rect, mask: &Mask, p: &PatchParams) -> Image {
    let mut out = src.clone();
    let (x0, w) = roi_x(src, roi);
    let y0 = roi.y.min(src.h);
    let h = roi.y.saturating_add(roi.h).min(src.h).saturating_sub(y0);
    if w == 0 || h == 0 || (!p.horizontal && !p.vertical) || mask.w != src.w || mask.h != src.h {
        return out;
    }
    let sel = |x: usize, y: usize| mask.get(x, y) != 0;
    // column runs: for each pixel its run's [top, bottom]
    let mut col_top = vec![0usize; w * h];
    let mut col_bot = vec![0usize; w * h];
    for i in 0..w {
        let x = x0 + i;
        let mut j = 0;
        while j < h {
            if !sel(x, y0 + j) {
                j += 1;
                continue;
            }
            let s = j;
            while j < h && sel(x, y0 + j) {
                j += 1;
            }
            for k in s..j {
                col_top[k * w + i] = y0 + s;
                col_bot[k * w + i] = y0 + j - 1;
            }
        }
    }
    for j in 0..h {
        let y = y0 + j;
        let mut i = 0;
        while i < w {
            if !sel(x0 + i, y) {
                i += 1;
                continue;
            }
            let s = i;
            while i < w && sel(x0 + i, y) {
                i += 1;
            }
            let (xl, xr) = (x0 + s, x0 + i - 1);
            let (a, b) = (src.get(xl, y), src.get(xr, y));
            for k in s..i {
                let x = x0 + k;
                let l = (x - xl + 1) as i32;
                let r = (xr - x + 1) as i32;
                let (yt, yb) = (col_top[j * w + k], col_bot[j * w + k]);
                let u = (y - yt + 1) as i32;
                let d = (yb - y + 1) as i32;
                let (c, e) = (src.get(x, yt), src.get(x, yb));
                let mut px = [0u8; 3];
                for ch in 0..3 {
                    let hv = (a[ch] as i32 * r + b[ch] as i32 * l) / (l + r).max(1);
                    let vv = (c[ch] as i32 * d + e[ch] as i32 * u) / (u + d).max(1);
                    let v = match (p.horizontal, p.vertical) {
                        (true, false) => hv,
                        (false, true) => vv,
                        _ => {
                            let wh = l.min(r).max(1);
                            let wv = u.min(d).max(1);
                            (hv * wv + vv * wh) / (wh + wv)
                        }
                    };
                    px[ch] = clamp_u8(v);
                }
                out.set(x, y, px);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient_img(w: usize, h: usize) -> Image {
        let mut im = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                im.set(
                    x,
                    y,
                    [(x * 255 / w.max(1)) as u8, (y * 255 / h.max(1)) as u8, 77],
                );
            }
        }
        im
    }

    fn check_roi(a: &Image, src: &Image, roi: Rect) {
        for y in 0..src.h {
            for x in 0..src.w {
                if !roi.contains(x, y) {
                    assert_eq!(a.get(x, y), src.get(x, y), "({x},{y}) outside roi changed");
                }
            }
        }
    }

    #[test]
    fn rnd_clamped_is_fourth_draw() {
        let mut a = LcgRand::new(9);
        let v = rnd_clamped(&mut a, 50);
        let mut b = LcgRand::new(9);
        for _ in 0..3 {
            rnd(&mut b, 50);
        }
        assert_eq!(v as i32, rnd(&mut b, 50));
        assert_eq!(a.rand(), b.rand());
    }

    #[test]
    fn plasma_shapes_and_bounds() {
        let mut rng = LcgRand::new(1);
        let p = Plasma::new(10, 25, 50, 0, &mut rng).unwrap();
        assert_eq!((p.w, p.h), (10, 30)); // tall: 3 blocks of 10
        assert!(p.v.iter().all(|&v| v != UNSET));
        let p = Plasma::new(25, 10, 50, 5, &mut rng).unwrap();
        assert_eq!((p.w, p.h), (30, 10));
        assert!(p.v.iter().all(|&v| v != UNSET));
        let p = Plasma::new(1, 1, 50, 0, &mut rng).unwrap();
        assert_eq!(p.v.len(), 1);
        assert!(Plasma::new(0, 5, 50, 0, &mut rng).is_none());
        let p = Plasma::new(64, 64, 100, -10, &mut rng).unwrap();
        assert!(p.v.iter().all(|&v| (-127..=127).contains(&(v as i32))));
    }

    #[test]
    fn hsv_known_values() {
        // pureness 90 -> s = 165, v4 = 63, p = 22
        assert_eq!(hsv1536_to_rgb(0, 165, 255), [255, 88, 88]);
        assert_eq!(hsv1536_to_rgb(0x200, 165, 255), [88, 255, 88]);
        assert_eq!(hsv1536_to_rgb(0x400, 165, 255), [88, 88, 255]);
        assert_eq!(hsv1536_to_rgb(0x600, 0, 200), [200, 200, 200]);
        let lut = rainbow_lut(90, 6);
        assert_eq!(lut[0], [255, 88, 88]);
        assert_eq!(lut[2], [88, 255, 88]); // hue 2*1536/6 = 0x200
    }

    #[test]
    fn gradient_lut_and_vertical() {
        let lut = gradient_lut([255, 255, 255], [0, 0, 0], 4);
        assert_eq!(lut, vec![[255; 3], [191; 3], [127; 3], [63; 3]]);
        let src = Image::new(1, 4, [9, 9, 9]);
        let out = gradient_fill(&src, src.rect(), &GradientParams::default());
        assert_eq!(out.get(0, 3), [255; 3]); // bottom = first color
        assert_eq!(out.get(0, 0), [63; 3]);
    }

    #[test]
    fn free_angle_matches_axes() {
        let src = Image::new(8, 6, [0; 3]);
        let mk = |angle| GradientParams {
            kind: GradientKind::Free,
            angle,
            ..Default::default()
        };
        let v = gradient_fill(&src, src.rect(), &mk(0));
        // angle 0: idx = r*255/h along rows from the bottom
        assert_eq!(v.get(3, 5), [255; 3]);
        assert_eq!(
            v.get(3, 0),
            gradient_lut([255; 3], [0; 3], 256)[5 * 255 / 6]
        );
        let hz = gradient_fill(&src, src.rect(), &mk(9000));
        assert_eq!(hz.get(0, 2), [255; 3]);
        // sin(90°) is truncated to 4095/4096: L = 8*4095>>12 = 7 and
        // column 7 gives (7*4095>>12)*255/7 = 6*255/7 = 218.
        assert_eq!(hz.get(7, 2), gradient_lut([255; 3], [0; 3], 256)[218]);
        for x in 1..8 {
            assert!(hz.get(x, 2)[0] <= hz.get(x - 1, 2)[0]);
            assert_eq!(hz.get(x, 0), hz.get(x, 5)); // no vertical change
        }
        let rev = gradient_fill(&src, src.rect(), &mk(18000));
        assert_eq!(rev.get(3, 5), [0; 3]); // h - 0 = h -> 255
    }

    #[test]
    fn radial_center_is_first() {
        let src = Image::new(5, 5, [0; 3]);
        let p = GradientParams {
            kind: GradientKind::Radial,
            ..Default::default()
        };
        let out = gradient_fill(&src, src.rect(), &p);
        assert_eq!(out.get(2, 2), [255; 3]);
        // R = trunc(sqrt(12.5)) = 3, corner dist trunc(sqrt 8)=2 -> idx 170
        assert_eq!(out.get(0, 0), gradient_lut([255; 3], [0; 3], 256)[170]);
    }

    #[test]
    fn color_methods_basic() {
        let src = gradient_img(21, 13);
        let roi = Rect {
            x: 2,
            y: 3,
            w: 15,
            h: 8,
        };
        for method in [
            ColorMethod::Plain,
            ColorMethod::Fluctuated,
            ColorMethod::Fractured,
            ColorMethod::Eroded,
            ColorMethod::Fractal,
            ColorMethod::ComplexFractal,
        ] {
            let p = ColorFillParams {
                method,
                ..Default::default()
            };
            let a = color_fill(&src, roi, &p);
            assert_eq!(a, color_fill(&src, roi, &p), "{method:?}");
            check_roi(&a, &src, roi);
            if method != ColorMethod::Plain {
                // noise around the color, not constant
                let vals: Vec<Rgb> = (3..11).map(|y| a.get(9, y)).collect();
                assert!(vals.iter().any(|&c| c != [128; 3]), "{method:?}");
            }
            for (w, h) in [(1, 1), (1, 9), (9, 1)] {
                let s = gradient_img(w, h);
                let _ = color_fill(&s, s.rect(), &p);
                let _ = color_fill(
                    &s,
                    Rect {
                        x: w - 1,
                        y: h - 1,
                        w: 4,
                        h: 4,
                    },
                    &p,
                );
            }
        }
        let p = ColorFillParams {
            method: ColorMethod::Fractured,
            ..Default::default()
        };
        let a = color_fill(&src, roi, &p);
        for y in 3..11 {
            let c = a.get(5, y);
            let d = c[0] as i32 - 128;
            assert_eq!(c[1] as i32 - 128, d);
            assert_eq!(c[2] as i32 - 128, d);
        }
    }

    #[test]
    fn gradient_and_rainbow_all_kinds() {
        let src = gradient_img(17, 11);
        let roi = Rect {
            x: 1,
            y: 2,
            w: 14,
            h: 7,
        };
        for kind in [
            GradientKind::Vertical,
            GradientKind::Horizontal,
            GradientKind::Radial,
            GradientKind::Fractal,
            GradientKind::Free,
        ] {
            for angle in [0, 4500, 9000, 13500, 18000, 22500, 27000, 31500, 36000] {
                let g = GradientParams {
                    kind,
                    angle,
                    elliptic: angle == 4500,
                    ..Default::default()
                };
                let a = gradient_fill(&src, roi, &g);
                assert_eq!(a, gradient_fill(&src, roi, &g));
                check_roi(&a, &src, roi);
                let r = RainbowParams {
                    kind,
                    angle,
                    ..Default::default()
                };
                let b = rainbow_fill(&src, roi, &r);
                check_roi(&b, &src, roi);
                for (w, h) in [(1, 1), (1, 6), (6, 1)] {
                    let s = gradient_img(w, h);
                    let _ = gradient_fill(&s, s.rect(), &g);
                    let _ = rainbow_fill(
                        &s,
                        Rect {
                            x: w - 1,
                            y: 0,
                            w: 9,
                            h: 9,
                        },
                        &r,
                    );
                }
            }
        }
    }

    #[test]
    fn patch_interpolates_runs() {
        let mut src = Image::new(7, 5, [0, 0, 0]);
        src.set(5, 2, [200, 100, 40]);
        for x in 2..5 {
            src.set(x, 2, [255, 255, 255]);
        }
        let mut m = Mask::empty(7, 5);
        for x in 1..=5 {
            m.set(x, 2, 255);
        }
        let out = patch(&src, src.rect(), &m, &PatchParams::default());
        // run x=1..5: A = (0,0,0) at x=1, B = (200,100,40) at x=5
        // x=3: L=3, R=3 -> (0*3 + 200*3)/6 = 100
        assert_eq!(out.get(3, 2), [100, 50, 20]);
        // ends: x=1: L=1,R=5 -> 200/6 = 33
        assert_eq!(out.get(1, 2), [33, 16, 6]);
        assert_eq!(out.get(0, 2), [0, 0, 0]);
        // vertical: single-row column runs leave the value (C = E = pixel)
        let v = patch(
            &src,
            src.rect(),
            &m,
            &PatchParams {
                horizontal: false,
                vertical: true,
            },
        );
        assert_eq!(v, src);
        let off = patch(
            &src,
            src.rect(),
            &m,
            &PatchParams {
                horizontal: false,
                vertical: false,
            },
        );
        assert_eq!(off, src);
        let both = patch(
            &src,
            src.rect(),
            &m,
            &PatchParams {
                horizontal: true,
                vertical: true,
            },
        );
        // wh = min(3,3)=3, wv = 1: (H*1 + V*3)/4 with V = pixel itself (255)
        assert_eq!(both.get(3, 2)[0], ((100 + 255 * 3) / 4) as u8);
        let tiny = Image::new(1, 1, [5; 3]);
        let _ = patch(
            &tiny,
            tiny.rect(),
            &Mask::full(1, 1),
            &PatchParams {
                horizontal: true,
                vertical: true,
            },
        );
    }
}
