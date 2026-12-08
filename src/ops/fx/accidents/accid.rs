//! Effects › Explosions and collapses: Burst, Blot, Earthquake and
//! Quicksands (Splash and Black hole are their own modules).
//!
//! All six are one radial remapping in
//! 1/16-pixel fixed point. For a destination pixel at `(dx, dy)` from the
//! area's center the source is sampled at `(dx, dy) · R0 / (R0 + off)`, where
//! `R0 = w/√2` (in 1/16 px, `w` = area width) and `off` is
//!
//! * Burst / Blot / EarthQuake / QuickSands: the reach in each direction,
//!   positive for the explosions, negated for the collapses. UX-213: it is
//!   fractal noise around the circle (ridged, with sharp spikes, for Burst
//!   and EarthQuake; rounded for Blot and QuickSands), the rays bending a
//!   little with the distance (not a row of evenly spaced peaks and
//!   valleys, which reads as a row of equal triangles);
//!
//! with `R = Maximum% (or Size%) · w/√2`. A positive offset samples nearer
//! the center (the picture is blown outward), a negative one farther out
//! (it caves in). Samples falling outside the area are reflected back into
//! it.
//!
//! Like every op here, the explosions only write inside `roi`.

use crate::ops::develop::color::par_each;
use crate::ops::fx::accidents::{Image, Rect, clip_roi, sample_bilinear, wa_from_roi, wa_to_roi};
use crate::ops::fx::texture_fill::craquelure::{fbm, noise};

/// Defaults shared by every Accidents command: number 16, maximum 50,
/// dispersion 50, interpolate on, seed 0.
#[derive(Clone, Debug, PartialEq)]
pub struct PeaksParams {
    /// "Maximum (%)": largest radial offset as a percentage of `w/√2`.
    /// Dialog range 1..=200 for Burst/Blot, 1..=100 for EarthQuake and
    /// QuickSands. Default 50.
    pub maximum: u32,
    /// "Dispersion (%)": spread of the random peak/valley heights, 0..=100
    /// (values up to 200 are meaningful). Default 50.
    pub dispersion: u32,
    /// "Number of peaks" around the circle, dialog range 4..=1000.
    /// Default 16.
    pub peaks: u32,
    /// "Interpolate": bilinear sampling instead of nearest. Default on.
    pub interpolate: bool,
    /// `srand` seed.
    pub seed: u32,
}

impl Default for PeaksParams {
    fn default() -> Self {
        PeaksParams {
            maximum: 50,
            dispersion: 50,
            peaks: 16,
            interpolate: true,
            seed: 0,
        }
    }
}

pub type BurstParams = PeaksParams;
pub type BlotParams = PeaksParams;
pub type EarthQuakeParams = PeaksParams;
pub type QuickSandsParams = PeaksParams;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Burst,
    Blot,
    EarthQuake,
    QuickSands,
}

/// `a·b/c` rounded half away from zero, -1 for `c == 0`.
fn muldiv(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return -1;
    }
    let (a, c) = if c < 0 { (-a, -c) } else { (a, c) };
    let p = a as i128 * b as i128;
    let half = (c / 2) as i128;
    let r = if p >= 0 {
        (p + half) / c as i128
    } else {
        (p - half) / c as i128
    };
    r.clamp(i64::MIN as i128 / 4, i64::MAX as i128 / 4) as i64
}

#[allow(clippy::too_many_arguments)]
fn run(
    src: &Image,
    roi: Rect,
    kind: Kind,
    max_pct: u32,
    rnd: u32,
    num: u32,
    interpolate: bool,
    seed: u32,
) -> Image {
    let mut out = src.clone();
    let Some(r) = clip_roi(src, roi) else {
        return out;
    };
    let (w, h) = (r.w as i64, r.h as i64);
    let wa = wa_from_roi(src, r);
    let mut res = wa.clone();

    // R = max(16, 16·⌊⌊√(w²/2)⌋·Max/100⌋) in 1/16 px.
    let half_diag = (((w * w) / 2) as f64).sqrt() as i64;
    let big_r = (16 * (half_diag * max_pct.min(100_000) as i64 / 100)).max(16);
    // R0 = ⌊√(128·w²)⌋ = 16·w/√2.
    let r0 = ((128 * w * w) as f64).sqrt() as i64;

    // UX-213: the explosions' and collapses' reach in each direction, as
    // fractal noise around the circle (spikes of every size, not a row of
    // equal triangles), the rays bending a little with the distance.
    let rough = matches!(kind, Kind::Burst | Kind::EarthQuake);
    let sign = if matches!(kind, Kind::EarthQuake | Kind::QuickSands) {
        -1.0
    } else {
        1.0
    };
    let disp = (rnd.min(200) as f32 / 100.0).min(2.0);
    let ring_r = num.clamp(1, 100_000) as f32 / std::f32::consts::TAU;
    let noise_seed = seed ^ 0x6a09_e667;
    let reach = |angle: f32, dist: f32| -> i64 {
        // The direction, bent by the distance (in area widths).
        let along = dist / (16.0 * w as f32);
        let bend = 0.6 / ring_r.max(1.0)
            * fbm(
                along * 3.0,
                libm::cosf(angle) * 2.0 + libm::sinf(angle),
                3,
                noise_seed ^ 0x55,
            );
        let a = angle + bend;
        let (c, s) = (libm::cosf(a) * ring_r, libm::sinf(a) * ring_r);
        let octaves = if rough { 5 } else { 3 };
        let (mut v, mut amp, mut f, mut norm) = (0.0f32, 1.0f32, 1.0f32, 0.0f32);
        for o in 0..octaves {
            let n = noise(
                c * f + 31.7 * o as f32,
                s * f - 17.3 * o as f32,
                noise_seed.wrapping_add(o * 977),
            );
            // Ridged for the rough ones: sharp spikes.
            v += amp
                * if rough {
                    1.0 - (n.abs() * 1.6).min(1.0)
                } else {
                    0.5 + 0.7 * n
                };
            norm += amp;
            amp *= 0.55;
            f *= 2.0;
        }
        // Stretched: deep valleys and full peaks.
        let shape = ((v / norm - 0.5) * 3.0 + 0.5).clamp(0.0, 1.0);
        let shape = if rough {
            shape * shape
        } else {
            shape * shape * (3.0 - 2.0 * shape)
        };
        let k = (1.0 - disp / 2.0).max(0.0) + disp * shape;
        (sign * big_r as f32 * k.clamp(0.0, 1.5)) as i64
    };

    // Rows in work-area order (bottom-up); every pixel is independent.
    let mut pixels = vec![wa.get(0, 0); (w * h) as usize];
    par_each(&mut pixels, |i, slot| {
        let (xr, yr) = (i as i64 % w, i as i64 / w);
        {
            let dy = 16 * yr - 8 * h;
            {
                let dx = 16 * xr - 8 * w;
                let t = muldiv(dy, w, h);
                let (mut sx, mut sy) = (0, 0);
                if t != 0 || dx != 0 {
                    let dist = ((t * t + dx * dx) as f64).sqrt() as i64;
                    let off = Some(reach(libm::atan2f(dy as f32, dx as f32), dist as f32));
                    match off {
                        None => {
                            sx = dx;
                            sy = dy;
                        }
                        Some(off) => {
                            let s = r0 + off;
                            let k = if s > 0 { muldiv(dist, r0, s) } else { 0 };
                            if k > 0 {
                                sx = muldiv(dx, k, dist);
                                sy = muldiv(dy, k, dist);
                            }
                        }
                    }
                }
                sx += 8 * w + 8;
                sy += 8 * h + 8;
                // UX-213: a sample beyond the area is reflected back into it
                // (leaving the pixel as it was would draw a hard box around the
                // effect).
                let reflect = |v: i64, n: i64| {
                    let (lo, hi) = (8, 16 * n - 8);
                    if hi <= lo {
                        return lo;
                    }
                    let span = hi - lo;
                    let m = (v - lo).rem_euclid(2 * span);
                    lo + if m > span { 2 * span - m } else { m }
                };
                let (sx, sy) = (reflect(sx, w), reflect(sy, h));
                let (xi, yi) = ((sx >> 4).min(w - 1), (sy >> 4).min(h - 1));
                // The bilinear path drops the +8 centering offset (see
                // `sample_bilinear`); keeping it would shift by half a pixel.
                let px = if interpolate {
                    sample_bilinear(&wa, sx - 8, sy - 8)
                } else {
                    wa.get(xi as usize, yi as usize)
                };
                *slot = px;
            }
        }
    });
    for (i, px) in pixels.into_iter().enumerate() {
        res.set(i % w as usize, i / w as usize, px);
    }
    wa_to_roi(&mut out, r, &res);
    out
}

/// Effects → Accidents → Explosions → Burst ("Rough explosion"):
/// peaks joined linearly, pushed outward.
pub fn burst(src: &Image, roi: Rect, p: &BurstParams) -> Image {
    run(
        src,
        roi,
        Kind::Burst,
        p.maximum,
        p.dispersion,
        p.peaks,
        p.interpolate,
        p.seed,
    )
}

/// Effects → Accidents → Explosions → Blot ("Smooth explosion"):
/// peaks joined with a smoothstep, pushed outward.
pub fn blot(src: &Image, roi: Rect, p: &BlotParams) -> Image {
    run(
        src,
        roi,
        Kind::Blot,
        p.maximum,
        p.dispersion,
        p.peaks,
        p.interpolate,
        p.seed,
    )
}

/// Effects → Accidents → Collapses → EarthQuake ("Rough collapse"):
/// Burst with negated offsets.
pub fn earthquake(src: &Image, roi: Rect, p: &EarthQuakeParams) -> Image {
    run(
        src,
        roi,
        Kind::EarthQuake,
        p.maximum,
        p.dispersion,
        p.peaks,
        p.interpolate,
        p.seed,
    )
}

/// Effects → Accidents → Collapses → QuickSands ("Smooth collapse"):
/// Blot with negated offsets.
pub fn quicksands(src: &Image, roi: Rect, p: &QuickSandsParams) -> Image {
    run(
        src,
        roi,
        Kind::QuickSands,
        p.maximum,
        p.dispersion,
        p.peaks,
        p.interpolate,
        p.seed,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::accidents::testutil::*;

    type Op = fn(&Image, Rect, &PeaksParams) -> Image;
    const PEAK_OPS: [Op; 4] = [burst, blot, earthquake, quicksands];

    #[test]
    fn muldiv_rounds_half_away_from_zero() {
        assert_eq!(muldiv(5, 1, 2), 3);
        assert_eq!(muldiv(-5, 1, 2), -3);
        assert_eq!(muldiv(7, 3, -2), -11); // -10.5 → -11
        assert_eq!(muldiv(1, 1, 0), -1);
    }

    #[test]
    fn burst_samples_toward_center() {
        // A burst never fetches from farther out than the pixel itself, so
        // a single bright center pixel can only spread.
        let mut img = Image::new(21, 21, [0; 3]);
        img.set(10, 10, [255; 3]);
        let p = PeaksParams {
            maximum: 200,
            interpolate: false,
            ..Default::default()
        };
        let out = burst(&img, img.rect(), &p);
        let lit = out.px.iter().filter(|c| c[0] == 255).count();
        assert!(lit > 1, "{lit}");
        // EarthQuake pulls from farther out: the bright center does not
        // spread as it does in a burst.
        let quake = earthquake(
            &img,
            img.rect(),
            &PeaksParams {
                interpolate: false,
                ..Default::default()
            },
        );
        let shaken = quake.px.iter().filter(|c| c[0] == 255).count();
        assert!(shaken < lit && shaken <= 4, "{shaken} vs {lit}");
    }

    /// UX-213: the explosion's reach varies around the circle (spikes of
    /// many sizes, not one) and nothing outside the area is left as a box:
    /// every pixel of a collapse is the picture's, reflected at the edges.
    #[test]
    fn reach_is_irregular_and_has_no_box() {
        let img = gradient(120, 120);
        let quake = earthquake(
            &img,
            img.rect(),
            &PeaksParams {
                maximum: 100,
                ..Default::default()
            },
        );
        // Some pixels near the corners changed (no untouched box).
        let corner_changed = (0..10).any(|i| quake.get(i, i) != img.get(i, i));
        assert!(corner_changed);
        // The burst moves the ring at radius 40 by different amounts in
        // different directions.
        let b = burst(
            &img,
            img.rect(),
            &PeaksParams {
                maximum: 100,
                ..Default::default()
            },
        );
        let moved: Vec<i32> = (0..16)
            .map(|k| {
                let a = k as f32 / 16.0 * std::f32::consts::TAU;
                let (x, y) = (
                    (60.0 + 40.0 * a.cos()) as usize,
                    (60.0 + 40.0 * a.sin()) as usize,
                );
                let (p, q) = (b.get(x, y), img.get(x, y));
                (0..3).map(|c| (p[c] as i32 - q[c] as i32).abs()).sum()
            })
            .collect();
        let (lo, hi) = (moved.iter().min().unwrap(), moved.iter().max().unwrap());
        assert!(hi - lo > 10, "{moved:?}");
    }

    #[test]
    fn deterministic_roi_and_smoke() {
        let img = gradient(40, 30);
        let roi = Rect {
            x: 5,
            y: 4,
            w: 25,
            h: 19,
        };
        for op in PEAK_OPS {
            let p = PeaksParams::default();
            let a = op(&img, roi, &p);
            assert_eq!(a, op(&img, roi, &p));
            assert_outside_untouched(&img, &a, roi);
            assert_ne!(a, img);
            smoke(|i, r| op(i, r, &p));
            let wild = PeaksParams {
                maximum: u32::MAX,
                dispersion: u32::MAX,
                peaks: u32::MAX,
                interpolate: false,
                seed: u32::MAX,
            };
            smoke(|i, r| op(i, r, &wild));
            let one = PeaksParams {
                peaks: 1000,
                ..Default::default()
            };
            smoke(|i, r| op(i, r, &one));
        }
    }
}
