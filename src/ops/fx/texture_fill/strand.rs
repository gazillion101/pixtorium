//! The random-field generators shared by the texture and fill tools.
//! Every generator draws from an MSVC-style C runtime `rand()` (seed 1 by
//! default), so they take an [`LcgRand`].
//!
//! All four generators produce rows of signed 16-bit samples, one row per
//! image row, and keep 16-bit wrap-around arithmetic (the 2-D
//! autoregressive fields are unstable for large grains and wrap; that is
//! part of the look).

use crate::core::LcgRand;

/// `trunc(64 * exp(-1 / max(g - 1, 0.1)))` ([`RandomGen`], [`ErosionGen`],
/// [`FlucGen`]): the AR(1) coefficient in 1/64 units.
pub fn ar_coef(g: i32) -> i32 {
    let m = (g as f64 - 1.0).max(0.1);
    ((-1.0 / m).exp() * 64.0) as i32
}

/// `c*c*(-1/4096) + 1` — the variance correction of one AR(1) direction.
fn var_factor(c: i32) -> f64 {
    (c as f64) * (c as f64) * -0.000244140625 + 1.0
}

/// One innovation: `rand() % (2*amp+1) - amp`, in 16-bit arithmetic
/// (32-bit remainder, then a 16-bit subtraction of `amp`).
#[inline]
fn uni(rng: &mut LcgRand, amp: i16) -> i16 {
    let span = 2 * amp as i32 + 1;
    let r = if span > 0 { rng.rand() % span } else { 0 };
    (r as i16).wrapping_sub(amp)
}

/// `x * c / 64` with C truncation, result added in 16 bits.
#[inline]
fn ar(x: i16, c: i32) -> i16 {
    ((x as i32 * c) / 64) as i16
}

// ---------------------------------------------------------------------------
// RandomGen
// ---------------------------------------------------------------------------

/// Correlated noise: AR(1) along x and along y with uniform innovations.
/// One field per row is drawn.
#[derive(Clone, Debug)]
pub struct RandomGen {
    pub a: i32,
    pub b: i32,
    pub amp: i16,
    cur: Vec<i16>,
    prev: Vec<i16>,
}

impl RandomGen {
    /// `a = coef(gx)`, `b = coef(gy)`, amplitude
    /// `trunc(sqrt((1-b²/4096)(1-a²/4096)) * amp)`.
    pub fn new(n: usize, amp: i32, gx: i32, gy: i32) -> Self {
        let a = ar_coef(gx);
        let b = ar_coef(gy);
        let amp = ((var_factor(b) * var_factor(a)).sqrt() * amp as f64) as i32;
        RandomGen {
            a,
            b,
            amp: amp as i16,
            cur: vec![0; n + 32],
            prev: vec![0; n + 32],
        }
    }

    /// Next row (n samples): `c[0] = u`, `c[i] = c[i-1]*a/64 + u` (one
    /// rand() per sample), then `c[i] += p[i]*b/64` for i >= 1.
    pub fn next_row(&mut self, rng: &mut LcgRand, n: usize) -> &[i16] {
        let n = n.min(self.cur.len());
        if n > 0 {
            self.cur[0] = uni(rng, self.amp);
        }
        for i in 1..n {
            let r = uni(rng, self.amp);
            self.cur[i] = ar(self.cur[i - 1], self.a).wrapping_add(r);
        }
        for i in 1..n {
            let v = ar(self.prev[i], self.b);
            self.cur[i] = self.cur[i].wrapping_add(v);
        }
        std::mem::swap(&mut self.cur, &mut self.prev);
        &self.prev[..n]
    }
}

// ---------------------------------------------------------------------------
// FlucGen
// ---------------------------------------------------------------------------

/// Three independent [`RandomGen`]-style fields drawn interleaved — one per color
/// channel of the Fluctuated color fill.
#[derive(Clone, Debug)]
pub struct FlucGen {
    pub a: i32,
    pub b: i32,
    pub amp: i16,
    cur: [Vec<i16>; 3],
    prev: [Vec<i16>; 3],
}

impl FlucGen {
    pub fn new(n: usize, amp: i32, gx: i32, gy: i32) -> Self {
        let a = ar_coef(gx);
        let b = ar_coef(gy);
        let amp = ((var_factor(b) * var_factor(a)).sqrt() * amp as f64) as i32;
        let z = || vec![0i16; n + 32];
        FlucGen {
            a,
            b,
            amp: amp as i16,
            cur: [z(), z(), z()],
            prev: [z(), z(), z()],
        }
    }

    /// Draw order: `A0 B0 C0`, then `A_i B_i C_i` for i = 1..n; the three
    /// vertical passes follow.  Returns the three rows.
    pub fn next_row(&mut self, rng: &mut LcgRand, n: usize) -> [&[i16]; 3] {
        let n = n.min(self.cur[0].len());
        if n > 0 {
            for f in 0..3 {
                self.cur[f][0] = uni(rng, self.amp);
            }
        }
        for i in 1..n {
            for f in 0..3 {
                let r = uni(rng, self.amp);
                self.cur[f][i] = ar(self.cur[f][i - 1], self.a).wrapping_add(r);
            }
        }
        for i in 1..n {
            for f in 0..3 {
                let v = ar(self.prev[f][i], self.b);
                self.cur[f][i] = self.cur[f][i].wrapping_add(v);
            }
        }
        std::mem::swap(&mut self.cur, &mut self.prev);
        [&self.prev[0][..n], &self.prev[1][..n], &self.prev[2][..n]]
    }
}

// ---------------------------------------------------------------------------
// ErosionGen
// ---------------------------------------------------------------------------

/// Highest erosion degree.
pub const MAX_EROSION_DEGREE: i32 = 14;

/// Grain pair (horizontal, vertical) for an erosion degree 1..=14
/// (anything outside 1..=13 uses the default (3, 2)).
pub fn erosion_grains(degree: i32) -> (i32, i32) {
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

/// "Erosion" field:
/// a causal AR filter that pushes each sample forward (`c[k+1] += c[k]*a`)
/// and into the next row (`p[k] += c[k]*b`), using 16-bit multiplies and
/// arithmetic shifts (products wrap, shifts floor).  With a + b > 64 the field grows until
/// the 16-bit wrap folds it — the eroded look.  Amplitude has no sqrt:
/// `trunc((1-b²/4096)(1-a²/4096) * amp)`.
#[derive(Clone, Debug)]
pub struct ErosionGen {
    pub a: i16,
    pub b: i16,
    pub amp: i16,
    x: Vec<i16>,
    y: Vec<i16>,
    cur_is_x: bool,
    /// Sign flag: starts at 1, negated after each row.
    flag: i32,
}

impl ErosionGen {
    pub fn new(n: usize, amp: i32, degree: i32) -> Self {
        Self::with_grains(n, amp, erosion_grains(degree))
    }

    /// The field for chosen grain sizes (horizontal, vertical) rather than a
    /// degree's.
    pub fn with_grains(n: usize, amp: i32, (ga, gb): (i32, i32)) -> Self {
        let a = ar_coef(ga);
        let b = ar_coef(gb);
        let amp = (var_factor(b) * var_factor(a) * amp as f64) as i32;
        ErosionGen {
            a: a as i16,
            b: b as i16,
            amp: amp as i16,
            x: vec![0; n + 32],
            y: vec![0; n + 32],
            cur_is_x: true,
            flag: 1,
        }
    }

    /// One row of `n + 31` samples (the loop runs n+31 times; callers read
    /// up to index n+15).
    pub fn next_row(&mut self, rng: &mut LcgRand, n: usize) -> &[i16] {
        // The buffer that was "current" is cleared, then current/previous
        // are chosen by the sign flag (a ping-pong).
        if self.cur_is_x {
            self.x.iter_mut().for_each(|v| *v = 0);
        } else {
            self.y.iter_mut().for_each(|v| *v = 0);
        }
        self.cur_is_x = self.flag > 0;
        let count = (n + 31).min(self.x.len() - 1);
        let (cur, prev) = if self.cur_is_x {
            (&mut self.x, &mut self.y)
        } else {
            (&mut self.y, &mut self.x)
        };
        for k in 0..count {
            let r = uni(rng, self.amp);
            let c = cur[k].wrapping_add(r);
            cur[k] = c;
            let down = c.wrapping_mul(self.b) >> 6;
            let right = c.wrapping_mul(self.a) >> 6;
            cur[k + 1] = cur[k + 1].wrapping_add(right);
            prev[k] = prev[k].wrapping_add(down);
        }
        self.flag = -self.flag;
        if self.cur_is_x { &self.x } else { &self.y }
    }
}

// ---------------------------------------------------------------------------
// SmoothGen
// ---------------------------------------------------------------------------

/// Value noise on a `gx` × `gy` lattice, bilinearly interpolated, two
/// independent fields.  Used by the bitmap textures as sub-pixel displacement in
/// 1/16 pixel.
#[derive(Clone, Debug)]
pub struct SmoothGen {
    gx: i32,
    gy: i32,
    amp: i16,
    l0: Vec<i16>,
    l1: Vec<i16>,
    m0: Vec<i16>,
    m1: Vec<i16>,
    out1: Vec<i16>,
    out2: Vec<i16>,
}

impl SmoothGen {
    /// Draws `2n` throw-away samples, then `n/gy + 1` lattice
    /// points for each of the four lattice rows (interleaved).  It uses
    /// `n/gy` where the rows need `n/gx + 1` points: with gx < gy the
    /// first lattice band has zeros at the right; this is deliberate
    /// because it fixes the random stream.
    pub fn new(rng: &mut LcgRand, n: usize, amp: i32, gx: i32, gy: i32) -> Self {
        // The dialogs allow 1..=64; clamp so the i32 interpolation cannot
        // overflow on absurd inputs.
        let gx = gx.clamp(1, 256);
        let gy = gy.clamp(1, 256);
        let amp = amp.clamp(0, 4096) as i16;
        let lat = n / gx as usize + n / gy as usize + 2;
        let mut g = SmoothGen {
            gx,
            gy,
            amp,
            l0: vec![0; lat],
            l1: vec![0; lat],
            m0: vec![0; lat],
            m1: vec![0; lat],
            out1: vec![0; n],
            out2: vec![0; n],
        };
        for i in 0..n {
            g.out1[i] = uni(rng, amp);
            g.out2[i] = uni(rng, amp);
        }
        for k in 0..=n / gy as usize {
            g.l0[k] = uni(rng, amp);
            g.l1[k] = uni(rng, amp);
            g.m0[k] = uni(rng, amp);
            g.m1[k] = uni(rng, amp);
        }
        g
    }

    /// Row `row` (0-based row offset inside the area).  Every `gy` rows the
    /// lattice advances: row 0 of a band copies the "next" lattice row
    /// into "current" and draws a new "next" row (`n/gx + 1` points of the
    /// first field, then of the second).
    pub fn next_row(&mut self, rng: &mut LcgRand, row: usize) -> (&[i16], &[i16]) {
        let n = self.out1.len();
        let (gx, gy) = (self.gx as usize, self.gy as usize);
        let r = row % gy;
        if r == 0 {
            let cnt = n / gx + 1;
            self.l0[..cnt].copy_from_slice(&self.l1[..cnt]);
            self.m0[..cnt].copy_from_slice(&self.m1[..cnt]);
            for k in 0..cnt {
                self.l1[k] = uni(rng, self.amp);
            }
            for k in 0..cnt {
                self.m1[k] = uni(rng, self.amp);
            }
        }
        let (gxi, gyi, ri) = (gx as i32, gy as i32, r as i32);
        for i in 0..n {
            let q = i / gx;
            let f = (i % gx) as i32;
            let lerp = |v: &[i16]| v[q + 1] as i32 * f + v[q] as i32 * (gxi - f);
            let a = (lerp(&self.l1) * ri + lerp(&self.l0) * (gyi - ri)) / gxi / gyi;
            let b = (lerp(&self.m1) * ri + lerp(&self.m0) * (gyi - ri)) / gxi / gyi;
            self.out1[i] = a as i16;
            self.out2[i] = b as i16;
        }
        (&self.out1, &self.out2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coefficients() {
        assert_eq!(ar_coef(1), 0);
        assert_eq!(ar_coef(2), 23);
        assert_eq!(ar_coef(3), 38);
        assert_eq!(ar_coef(4), 45);
        assert_eq!(ar_coef(16), 59);
        // grain 3, depth 50 (amp 400) -> amp 258
        assert_eq!(RandomGen::new(4, 400, 3, 3).amp, 258);
        // erosion degree 7 = grains (3,4): (1-45²/4096)(1-38²/4096)*400
        let e = ErosionGen::new(4, 400, 7);
        assert_eq!((e.a, e.b), (38, 45));
        assert_eq!(e.amp, 130);
    }

    #[test]
    fn random_rows_consume_n_rands() {
        let mut r = LcgRand::new(1);
        let mut g = RandomGen::new(20, 160, 8, 8);
        g.next_row(&mut r, 20);
        let mut r2 = LcgRand::new(1);
        for _ in 0..20 {
            r2.rand();
        }
        assert_eq!(r.rand(), r2.rand());
    }

    #[test]
    fn smooth_is_bounded_and_interpolates() {
        let mut r = LcgRand::new(5);
        let mut g = SmoothGen::new(&mut r, 50, 32, 8, 8);
        for row in 0..20 {
            let (a, b) = g.next_row(&mut r, row);
            assert!(a.iter().chain(b.iter()).all(|v| v.abs() <= 32));
        }
    }

    #[test]
    fn erosion_wraps_without_panicking() {
        let mut r = LcgRand::new(1);
        let mut g = ErosionGen::new(30, 400, 2); // grains 16x16, unstable
        for _ in 0..50 {
            let row = g.next_row(&mut r, 30);
            assert!(row.len() >= 30 + 16);
        }
    }
}
