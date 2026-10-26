//! Transformation > Deformations > Random ("Random Deformations").
//!
//! Every pixel of the ROI is replaced by a sample of the source taken at a
//! randomly displaced position (inverse mapping dst -> src).  The displacement
//! field is produced row by row, in 1/16-pixel units, by one of three
//! generators (combobox "Type"):
//!
//! * **Excitation**: white noise filtered by a causal first-order recursive (AR(1))
//!   filter along x (coefficient `a/64`) and along y (`b/64`), where
//!   `a = trunc(64*exp(-1/max(gx-1, 0.1)))`, `b` likewise from `gy`.
//!   Noise amplitude `trunc(sqrt((1-a²/4096)(1-b²/4096)) * 3*depth)`.
//! * **Erosion**: the same kind of recursive filter, but "push" style with 16-bit products that
//!   wrap around, giving a fractured, eroded look.  `Scale` (1..14) picks a
//!   pair of filter lengths from a fixed table; displacement is
//!   `field * (depth/4) / 200`.
//! * **Ripples**: value noise — a lattice of random values with spacing `gx` x `gy`,
//!   bilinearly interpolated; displacement `field * g / 8`.
//!
//! Per pixel the displaced position is clamped to the selection rectangle;
//! sampling is nearest or bilinear on a 16x16 weight table.
//!
//! Random numbers: the MSVC `rand()` linear congruential generator, seeded
//! from an explicit `seed` (see `RandomParams::seed`); the whole field is
//! generated from it.

use crate::core::{Image, LcgRand, Rect, Rgb};
use crate::ops::fx::deform::common::clamp_roi;

/// Generator type (combobox "Type").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RandomType {
    /// "Excitation" (Type 0): grain size X x Y 1..16, depth 1..100.
    #[default]
    Excitation,
    /// "Erosion" (Type 1): scale 1..14 (`grain_x`), depth 1..100.
    Erosion,
    /// "Ripples" (Type 2): grain size X x Y 1..64, depth 1..100.
    Ripples,
}

impl RandomType {
    /// Maximum grain/scale for the type (Erosion: the largest degree, 14).
    pub fn max_grain(self) -> i32 {
        match self {
            RandomType::Excitation => 16,
            RandomType::Erosion => 14,
            RandomType::Ripples => 64,
        }
    }
}

/// Default seed, used while "Freeze" is checked (0x30A8).
pub const FREEZE_SEED: u32 = 0x30A8;

#[derive(Clone, Debug, PartialEq)]
pub struct RandomParams {
    pub kind: RandomType,
    /// Grain size X (Excitation 1..16, Ripples 1..64) or Scale (Erosion 1..14).
    /// Default = max/2 (8, 7, 32).
    pub grain_x: i32,
    /// Grain size Y (Excitation 1..16, Ripples 1..64; unused by Erosion).
    pub grain_y: i32,
    /// Depth 1..100, default 50.
    pub depth: i32,
    /// "Interpolate" checkbox (default on): bilinear vs nearest sampling.
    pub interpolate: bool,
    /// RNG seed for the whole displacement field. A UI should keep the seed
    /// when "Freeze" is on and pick a new one otherwise.
    pub seed: u32,
}

impl Default for RandomParams {
    fn default() -> Self {
        RandomParams::defaults_for(RandomType::Excitation)
    }
}

impl RandomParams {
    /// Defaults for a type: grain max/2, depth 100/2.
    pub fn defaults_for(kind: RandomType) -> Self {
        let g = kind.max_grain() / 2;
        RandomParams {
            kind,
            grain_x: g,
            grain_y: g,
            depth: 50,
            interpolate: true,
            seed: FREEZE_SEED,
        }
    }
}

/// `rand() % (2*amp+1) - amp`, in 16-bit arithmetic.
fn rnd(rng: &mut LcgRand, amp: i16) -> i16 {
    let m = 2 * amp as i32 + 1;
    ((rng.rand() % m) as i16).wrapping_sub(amp)
}

/// `trunc(64 * exp(-1 / max(g - 1, 0.1)))` — recursive-filter coefficient
/// (x/64) for a correlation length `g`.
pub fn corr_coef(g: i32) -> i32 {
    let t = ((g - 1) as f64).max(0.1);
    (64.0 * (-1.0 / t).exp()) as i32
}

/// Erosion "degree" (1..14) -> filter lengths (A, B) from a fixed table;
/// out of 1..13 -> (3, 2).
pub fn erosion_lengths(degree: i32) -> (i32, i32) {
    match degree {
        1 => (2, 2),
        2 => (16, 16),
        3 => (9, 9),
        4 => (7, 7),
        5 => (5, 5),
        6 => (4, 4),
        7 => (3, 4),
        8 => (4, 3),
        9 => (7, 2),
        10 => (5, 2),
        11 => (3, 3),
        12 => (4, 2),
        13 => (2, 3),
        _ => (3, 2),
    }
}

/// Excitation generator.
struct Shifts {
    a: i32,
    b: i32,
    amp: i16,
    cur: [Vec<i16>; 2],
    prev: [Vec<i16>; 2],
}

impl Shifts {
    fn new(n: usize, amp_in: i32, gx: i32, gy: i32) -> Self {
        let a = corr_coef(gx);
        let b = corr_coef(gy);
        let (fa, fb) = (a as f64, b as f64);
        let k = ((fb * fb * (-1.0 / 4096.0) + 1.0) * (fa * fa * (-1.0 / 4096.0) + 1.0)).sqrt();
        let amp = (k * amp_in as f64) as i32;
        Shifts {
            a,
            b,
            amp: amp as i16,
            cur: [vec![0; n], vec![0; n]],
            prev: [vec![0; n], vec![0; n]],
        }
    }

    fn next_row(&mut self, rng: &mut LcgRand) {
        let n = self.cur[0].len();
        let amp = self.amp;
        self.cur[0][0] = rnd(rng, amp);
        self.cur[1][0] = rnd(rng, amp);
        for i in 1..n {
            for c in 0..2 {
                let r = rnd(rng, amp);
                let h = (self.cur[c][i - 1] as i32 * self.a / 64) as i16;
                self.cur[c][i] = r.wrapping_add(h);
            }
        }
        for i in 1..n {
            for c in 0..2 {
                let v = (self.prev[c][i] as i32 * self.b / 64) as i16;
                self.cur[c][i] = self.cur[c][i].wrapping_add(v);
            }
        }
        // Output = cur, then the cur/prev buffers are swapped.
        std::mem::swap(&mut self.cur, &mut self.prev);
    }

    fn row(&self) -> (&[i16], &[i16]) {
        (&self.prev[0], &self.prev[1])
    }
}

/// Erosion generator.
struct Erosion {
    a: i16,
    b: i16,
    amp: i16,
    cur: [Vec<i16>; 2],
    next: [Vec<i16>; 2],
}

impl Erosion {
    fn new(n: usize, degree: i32) -> Self {
        let (la, lb) = erosion_lengths(degree);
        let a = corr_coef(la);
        let b = corr_coef(lb);
        let (fa, fb) = (a as f64, b as f64);
        // No sqrt here (unlike Excitation); amplitude constant 400.
        let k = (fb * fb * (-1.0 / 4096.0) + 1.0) * (fa * fa * (-1.0 / 4096.0) + 1.0);
        let amp = (k * 400.0) as i32;
        let len = n + 32; // buffers of n*2+0x40 bytes
        Erosion {
            a: a as i16,
            b: b as i16,
            amp: amp as i16,
            cur: [vec![0; len], vec![0; len]],
            next: [vec![0; len], vec![0; len]],
        }
    }

    fn next_row(&mut self, rng: &mut LcgRand) {
        // The row that received the vertical contributions becomes current,
        // the old current row is cleared and receives the next contributions.
        std::mem::swap(&mut self.cur, &mut self.next);
        self.next[0].fill(0);
        self.next[1].fill(0);
        let len = self.cur[0].len();
        let (a, b, amp) = (self.a, self.b, self.amp);
        let [cx_row, cy_row] = &mut self.cur;
        let [nx_row, ny_row] = &mut self.next;
        // n + 31 iterations; 16-bit multiply, then >> 6 (wraps, floors).
        for i in 0..len - 1 {
            let r = rnd(rng, amp);
            let cx = cx_row[i].wrapping_add(r);
            let down = cx.wrapping_mul(b) >> 6;
            cx_row[i] = cx;
            cx_row[i + 1] = cx_row[i + 1].wrapping_add(cx.wrapping_mul(a) >> 6);
            nx_row[i] = nx_row[i].wrapping_add(down);

            let r2 = rnd(rng, amp);
            // The y channel propagates the value *before* adding its noise (the
            // x channel propagates it after).
            let v = cy_row[i];
            let right = v.wrapping_mul(a) >> 6;
            let down = v.wrapping_mul(b) >> 6;
            cy_row[i] = v.wrapping_add(r2);
            cy_row[i + 1] = cy_row[i + 1].wrapping_add(right);
            ny_row[i] = ny_row[i].wrapping_add(down);
        }
    }

    fn row(&self) -> (&[i16], &[i16]) {
        (&self.cur[0], &self.cur[1])
    }
}

/// Ripples generator.
struct Smooth {
    gx: i32,
    gy: i32,
    amp: i16,
    row0: [Vec<i16>; 2],
    row1: [Vec<i16>; 2],
    out: [Vec<i16>; 2],
}

impl Smooth {
    fn new(n: usize, amp: i32, gx: i32, gy: i32, rng: &mut LcgRand) -> Self {
        let amp = amp as i16;
        let m = gx.min(gy) as usize;
        let cnt = n / m;
        let glen = cnt + 2;
        let mut s = Smooth {
            gx,
            gy,
            amp,
            row0: [vec![0; glen], vec![0; glen]],
            row1: [vec![0; glen], vec![0; glen]],
            out: [vec![0; n], vec![0; n]],
        };
        // Init fills the output rows and both lattice rows (only to be
        // overwritten later, but it consumes random numbers in this order).
        for k in 0..n {
            s.out[0][k] = rnd(rng, amp);
            s.out[1][k] = rnd(rng, amp);
        }
        for k in 0..=cnt {
            s.row0[0][k] = rnd(rng, amp);
            s.row1[0][k] = rnd(rng, amp);
            s.row0[1][k] = rnd(rng, amp);
            s.row1[1][k] = rnd(rng, amp);
        }
        s
    }

    fn next_row(&mut self, rng: &mut LcgRand, y: usize) {
        let n = self.out[0].len();
        let gx = self.gx as usize;
        let gy = self.gy as usize;
        let fy = (y % gy) as i32;
        if fy == 0 {
            let cnt = n / gx;
            // Copies 2n/gx + 2 bytes (the tail beyond the ROI width may be
            // copied only half; it never reaches visible pixels).
            for c in 0..2 {
                let (r0, r1) = (&mut self.row0[c], &self.row1[c]);
                let m = (cnt + 1).min(r0.len());
                r0[..m].copy_from_slice(&r1[..m]);
            }
            for c in 0..2 {
                for k in 0..=cnt {
                    self.row1[c][k] = rnd(rng, self.amp);
                }
            }
        }
        let (gxi, gyi) = (self.gx, self.gy);
        for i in 0..n {
            let fx = (i % gx) as i32;
            let k = i / gx;
            for c in 0..2 {
                let r0 = &self.row0[c];
                let r1 = &self.row1[c];
                let bot = r1[k + 1] as i32 * fx + r1[k] as i32 * (gxi - fx);
                let top = r0[k + 1] as i32 * fx + r0[k] as i32 * (gxi - fx);
                let v = (bot * fy + top * (gyi - fy)) / gxi / gyi;
                self.out[c][i] = v as i16;
            }
        }
    }

    fn row(&self) -> (&[i16], &[i16]) {
        (&self.out[0], &self.out[1])
    }
}

enum Gen {
    Shifts(Shifts),
    Erosion(Erosion),
    Smooth(Smooth),
}

/// Parameters clamped to their ranges: (gx, gy, depth).
fn clamped(p: &RandomParams) -> (i32, i32, i32) {
    let max = p.kind.max_grain();
    (
        p.grain_x.clamp(1, max),
        p.grain_y.clamp(1, max),
        p.depth.clamp(1, 100),
    )
}

/// The displaced source positions for a `w` x `h` rectangle in WA
/// (bottom-up) orientation: element `[y_wa * w + x]` holds `(sx16, sy16)`
/// for the pixel in WA row `y_wa` (row 0 = bottom of the rectangle), with
/// `sy16` also bottom-up, clamped to `[0, (w-1)*16] x [0, (h-1)*16]`. The
/// generators run over WA rows 0, 1, 2... (bottom to top), so the causal
/// filters propagate upwards.
pub fn random_field_wa(w: usize, h: usize, params: &RandomParams) -> Vec<(i32, i32)> {
    let mut out = Vec::with_capacity(w.saturating_mul(h));
    if w == 0 || h == 0 {
        return out;
    }
    let (gx, gy, depth) = clamped(params);
    let mut rng = LcgRand::new(params.seed);
    let n = w + 10;
    let mut generator = match params.kind {
        RandomType::Excitation => Gen::Shifts(Shifts::new(n, depth * 3, gx, gy)),
        RandomType::Erosion => Gen::Erosion(Erosion::new(n, gx)),
        RandomType::Ripples => Gen::Smooth(Smooth::new(n, depth, gx, gy, &mut rng)),
    };
    let xmax = ((w - 1) as i64 * 16).min(i32::MAX as i64) as i32;
    let ymax = ((h - 1) as i64 * 16).min(i32::MAX as i64) as i32;
    for y in 0..h {
        let (dx, dy): (&[i16], &[i16]) = match &mut generator {
            Gen::Shifts(g) => {
                g.next_row(&mut rng);
                g.row()
            }
            Gen::Erosion(g) => {
                g.next_row(&mut rng);
                g.row()
            }
            Gen::Smooth(g) => {
                g.next_row(&mut rng, y);
                g.row()
            }
        };
        let y16 = (y as i64 * 16).min(i32::MAX as i64) as i32;
        for x in 0..w {
            let x16 = (x as i64 * 16).min(i32::MAX as i64) as i32;
            let (ddx, ddy) = (dx[x] as i32, dy[x] as i32);
            let (ox, oy) = match params.kind {
                RandomType::Excitation => (ddx, ddy),
                // depth/4 truncated: depth 1..3 gives no displacement. The
                // divisor is 80 so that the effect is plain to see at the top
                // of the range (2.5 times the displacement a divisor of 200 gave).
                RandomType::Erosion => (ddx * (depth / 4) / 80, ddy * (depth / 4) / 80),
                RandomType::Ripples => (ddx * gx / 8, ddy * gy / 8),
            };
            let sx = x16.saturating_add(ox).clamp(0, xmax);
            let sy = y16.saturating_add(oy).clamp(0, ymax);
            out.push((sx, sy));
        }
    }
    out
}

/// The same field in top-down form: element `[y * w + x]` (y = 0 at the
/// top) holds `(sx16, sy16)` with `sy16` top-down (`(h-1)*16 - sy_wa`).
/// Note: `random_deform` samples in WA orientation; with the f/15 bilinear
/// weights the vertical fraction of a top-down position is not identical.
pub fn random_field(w: usize, h: usize, params: &RandomParams) -> Vec<(i32, i32)> {
    let wa = random_field_wa(w, h, params);
    let mut out = Vec::with_capacity(wa.len());
    if wa.is_empty() {
        return out;
    }
    let ymax = ((h - 1) as i64 * 16).min(i32::MAX as i64) as i32;
    for y in 0..h {
        let row = &wa[(h - 1 - y) * w..(h - y) * w];
        out.extend(row.iter().map(|&(sx, sy)| (sx, ymax - sy)));
    }
    out
}

/// Bilinear sample at (sx16, sy16) relative to `roi`, with
/// `sy16` in WA (bottom-up) coordinates: neighbor `y0+1` is the row above.
///
/// Weights from the 16x16 table `T[i][j] = i*j*256/225` using `(15-f, f)`
/// with `f = coord & 15` (so the position step is f/15), summed and `>> 8`,
/// result clamped to 255. T[15][15] = 256 (not clamped to a byte), so an
/// unshifted pixel is an exact copy rather than `p*255 >> 8`, as in the other
/// deformations.
fn sample_bilinear(src: &Image, roi: Rect, sx: i32, sy: i32) -> Rgb {
    let (w, h) = (roi.w as i32, roi.h as i32);
    let (mut x0, mut fx) = (sx >> 4, sx & 15);
    let x1 = if x0 >= w - 1 {
        x0 = w - 1;
        fx = 0;
        x0
    } else {
        x0 + 1
    };
    let (mut y0, mut fy) = (sy >> 4, sy & 15);
    let y1 = if y0 >= h - 1 {
        y0 = h - 1;
        fy = 0;
        y0
    } else {
        y0 + 1
    };
    let px = |x: i32, y: i32| src.get(roi.x + x as usize, roi.y + (h - 1 - y) as usize);
    let (p00, p10, p01, p11) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
    let t = |i: i32, j: i32| i * j * 256 / 225;
    let w00 = t(15 - fx, 15 - fy);
    let w10 = t(fx, 15 - fy);
    let w01 = t(15 - fx, fy);
    let w11 = t(fx, fy);
    let mut out = [0u8; 3];
    for c in 0..3 {
        let s =
            w00 * p00[c] as i32 + w10 * p10[c] as i32 + w01 * p01[c] as i32 + w11 * p11[c] as i32;
        out[c] = (s >> 8).clamp(0, 255) as u8;
    }
    out
}

/// Random Deformations.  Returns a copy of `src` with the ROI deformed.
/// Source reads are confined to the ROI (the displaced position is clamped
/// to the selection rectangle).
pub fn random_deform(src: &Image, roi: Rect, params: &RandomParams) -> Image {
    let mut out = src.clone();
    let Some(r) = clamp_roi(roi, src.w, src.h) else {
        return out;
    };
    // Work in WA (bottom-up) rows: WA row y_wa is top-down row h-1-y_wa of
    // the ROI.
    let field = random_field_wa(r.w, r.h, params);
    for y_wa in 0..r.h {
        for x in 0..r.w {
            let (sx, sy) = field[y_wa * r.w + x];
            let c = if params.interpolate {
                sample_bilinear(src, r, sx, sy)
            } else {
                src.get(r.x + (sx >> 4) as usize, r.y + r.h - 1 - (sy >> 4) as usize)
            };
            out.set(r.x + x, r.y + r.h - 1 - y_wa, c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::deform::common::{gradient, outside_unchanged};

    fn all_params() -> Vec<RandomParams> {
        let mut v = Vec::new();
        for kind in [
            RandomType::Excitation,
            RandomType::Erosion,
            RandomType::Ripples,
        ] {
            for interpolate in [false, true] {
                let mut p = RandomParams::defaults_for(kind);
                p.interpolate = interpolate;
                v.push(p);
            }
        }
        v
    }

    /// UX-272: erosion is plain to see at the top of the range: the pixels
    /// are taken from some pixels away on average, more at 100 than at 50,
    /// and still nothing at the bottom of the range.
    #[test]
    fn erosion_displaces_by_pixels_at_full_strength() {
        let mean = |depth: i32| {
            let mut p = RandomParams::defaults_for(RandomType::Erosion);
            p.depth = depth;
            let f = random_field_wa(160, 120, &p);
            let mut sum = 0.0f64;
            for (i, &(sx, sy)) in f.iter().enumerate() {
                let (x, y) = ((i % 160) as i32 * 16, (i / 160) as i32 * 16);
                sum += (((sx - x).pow(2) + (sy - y).pow(2)) as f64).sqrt() / 16.0;
            }
            sum / f.len() as f64
        };
        let (m3, m50, m100) = (mean(3), mean(50), mean(100));
        assert_eq!(m3, 0.0);
        assert!(m50 > 2.0, "{m50}");
        assert!(m100 > 1.2 * m50, "{m100} vs {m50}");
        assert!(m100 > 4.0, "{m100}");
    }

    #[test]
    fn defaults() {
        let p = RandomParams::default();
        assert_eq!(
            (p.kind, p.grain_x, p.grain_y, p.depth, p.interpolate),
            (RandomType::Excitation, 8, 8, 50, true)
        );
        assert_eq!(RandomParams::defaults_for(RandomType::Erosion).grain_x, 7);
        assert_eq!(RandomParams::defaults_for(RandomType::Ripples).grain_x, 32);
    }

    #[test]
    fn coefficients_are_exact() {
        assert_eq!(corr_coef(1), 0);
        assert_eq!(corr_coef(2), 23);
        assert_eq!(corr_coef(8), 55);
        assert_eq!(corr_coef(16), 59);
        // Erosion degree 1: A=B=2 -> a=b=23, amp=trunc(0.87085^2*400)=303.
        let e = Erosion::new(20, 1);
        assert_eq!((e.a, e.b, e.amp), (23, 23, 303));
        let e = Erosion::new(20, 2);
        assert_eq!((e.a, e.b, e.amp), (59, 59, 9));
        let e = Erosion::new(20, 14);
        assert_eq!((e.a, e.b, e.amp), (38, 23, 225));
        // Excitation 8x8, depth 50: amp = trunc((1-55²/4096)*150) = 39.
        let s = Shifts::new(20, 150, 8, 8);
        assert_eq!((s.a, s.b, s.amp), (55, 55, 39));
    }

    #[test]
    fn first_shift_values_follow_ms_rand() {
        // Row 0 of Excitation: v[0] = rand()%(2amp+1)-amp, v[1] = r + v[0]*a/64.
        let mut s = Shifts::new(16, 150, 8, 8);
        let mut rng = LcgRand::new(7);
        s.next_row(&mut rng);
        let mut r = LcgRand::new(7);
        let m = 2 * 39 + 1;
        let x0 = (r.rand() % m - 39) as i16;
        let _y0 = r.rand();
        let r1 = (r.rand() % m - 39) as i16;
        let (dx, _) = s.row();
        assert_eq!(dx[0], x0);
        assert_eq!(dx[1], r1 + (x0 as i32 * 55 / 64) as i16);
    }

    #[test]
    fn ripples_lattice_points() {
        // At x multiple of gx on a row multiple of gy, the field equals the
        // lattice value (exact interpolation nodes).
        let mut rng = LcgRand::new(3);
        let mut s = Smooth::new(40, 50, 8, 4, &mut rng);
        s.next_row(&mut rng, 0);
        for k in 0..4 {
            assert_eq!(s.out[0][k * 8], s.row0[0][k]);
            assert_eq!(s.out[1][k * 8], s.row0[1][k]);
        }
        assert!(s.out[0].iter().all(|v| v.abs() <= 50));
    }

    #[test]
    fn deterministic_and_seed_dependent() {
        let img = gradient(23, 17);
        let roi = Rect {
            x: 0,
            y: 0,
            w: 23,
            h: 17,
        };
        for p in all_params() {
            let a = random_deform(&img, roi, &p);
            let b = random_deform(&img, roi, &p);
            assert_eq!(a.px, b.px);
            let mut q = p.clone();
            q.seed = 12345;
            let c = random_deform(&img, roi, &q);
            assert_ne!(a.px, c.px, "{:?}", p.kind);
            assert_ne!(a.px, img.px, "{:?}", p.kind);
        }
    }

    #[test]
    fn outside_roi_untouched() {
        let img = gradient(30, 25);
        let roi = Rect {
            x: 5,
            y: 4,
            w: 14,
            h: 11,
        };
        for p in all_params() {
            let out = random_deform(&img, roi, &p);
            assert!(outside_unchanged(&img, &out, roi));
        }
    }

    #[test]
    fn erosion_small_depth_is_identity() {
        // depth/4 == 0 -> zero displacement; with T[15][15]=256 bilinear is exact.
        let img = gradient(20, 12);
        let roi = Rect {
            x: 0,
            y: 0,
            w: 20,
            h: 12,
        };
        for interpolate in [false, true] {
            let p = RandomParams {
                kind: RandomType::Erosion,
                depth: 3,
                interpolate,
                ..RandomParams::defaults_for(RandomType::Erosion)
            };
            assert_eq!(random_deform(&img, roi, &p).px, img.px);
        }
    }

    #[test]
    fn tiny_images_and_edges_no_panic() {
        for (w, h) in [(1, 1), (1, 9), (9, 1), (2, 2), (70, 3)] {
            let img = gradient(w, h);
            for p in all_params() {
                for roi in [
                    Rect { x: 0, y: 0, w, h },
                    Rect {
                        x: w - 1,
                        y: h - 1,
                        w: 5,
                        h: 5,
                    },
                    Rect {
                        x: w,
                        y: 0,
                        w: 3,
                        h: 3,
                    },
                    Rect {
                        x: 0,
                        y: 0,
                        w: 0,
                        h: 0,
                    },
                ] {
                    let out = random_deform(&img, roi, &p);
                    assert_eq!((out.w, out.h), (w, h));
                }
            }
        }
    }

    #[test]
    fn field_orientation() {
        let p = RandomParams::default();
        let (w, h) = (9, 6);
        let wa = random_field_wa(w, h, &p);
        let td = random_field(w, h, &p);
        for y in 0..h {
            for x in 0..w {
                let (ax, ay) = wa[(h - 1 - y) * w + x];
                assert_eq!(td[y * w + x], (ax, (h as i32 - 1) * 16 - ay));
            }
        }
    }

    #[test]
    fn extreme_params_clamped() {
        let img = gradient(40, 30);
        let roi = Rect {
            x: 0,
            y: 0,
            w: 40,
            h: 30,
        };
        for kind in [
            RandomType::Excitation,
            RandomType::Erosion,
            RandomType::Ripples,
        ] {
            for (g, d) in [(i32::MIN, i32::MIN), (i32::MAX, i32::MAX), (0, 0), (1, 100)] {
                let p = RandomParams {
                    kind,
                    grain_x: g,
                    grain_y: g,
                    depth: d,
                    interpolate: true,
                    seed: u32::MAX,
                };
                let _ = random_deform(&img, roi, &p);
            }
        }
        // Erosion with every scale (exercises the 16-bit wrapping path).
        for g in 1..=14 {
            let p = RandomParams {
                kind: RandomType::Erosion,
                grain_x: g,
                depth: 100,
                ..Default::default()
            };
            let f = random_field(40, 30, &p);
            assert!(
                f.iter()
                    .all(|&(x, y)| (0..=39 * 16).contains(&x) && (0..=29 * 16).contains(&y))
            );
        }
    }
}
