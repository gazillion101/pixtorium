//! Effects → Water paint (Gravity, Wind, Wash Out) and Effects → Pixel
//! Storm.
//!
//! All four are displacement maps in 1/16-pixel fixed point: every
//! destination pixel `(x, y)` fetches the source at `(16x + DX, 16y + DY)`
//! (nearest, or bilinear with "Interpolate"); a fetch outside the area
//! leaves the pixel unchanged.
//!
//! * Gravity / Wind / Wash Out: lattice spacings `sx × sy` and offset
//!   ranges (Wash Out's in a frame rotated by `angle`). UX-214: they drive
//!   fractal noise (see `organic_flow`), not a lattice of random control
//!   vectors with cubic interpolation, which shows as a row of equal waves.
//! * Pixel Storm: an independent random vector per
//!   pixel for `involve`% of the pixels.
//!
//! Rows are processed in work-area order (bottom-up, see
//! `crate::ops::fx::accidents::wa_from_roi`), so "+row" is *up* in the picture: with the default
//! positive gravity the picture runs downward.
//!
//! Defaults: density 16, density variation 16, strength 50, strength
//! variation 50, angle 0, interpolate on, seed 0 (Pixel Storm: strength 16,
//! variation 16, involve 50).

use crate::ops::fx::accidents::{
    Image, LcgRand, Rect, Rgb, clip_roi, sample_bilinear, wa_from_roi, wa_to_roi,
};

/// Degrees → radians (`0.01745327777…`, slightly off π/180).
const DEG: f64 = 0.017_453_277_777_777_78;

/// Gravity / Wind / Wash Out parameters (dialog "Density" and
/// "Gravity" / "Wind strength" / "Intencity" groups).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterPaintParams {
    /// Density "Value", 1..=100, default 16. The control
    /// spacing along the flow is `103 - density` pixels.
    pub density: i32,
    /// Density "Var (%)", 0..=100, default 16. The spacing
    /// across the flow is `max(1, density_var·(103 - density)/200)`.
    pub density_var: i32,
    /// Strength "Value": Gravity -100..=100, Wind and Wash
    /// Out 1..=100. Default 50. Maximum flow displacement is
    /// `strength·spacing/128` pixels.
    pub strength: i32,
    /// Strength "Var (%)", 0..=100, default 50: sideways
    /// jitter `±max(1, strength_var·strength/200)`.
    pub strength_var: i32,
    /// Wash Out "Angle", -180..=180 degrees, default 0.
    /// (For Wind the direction is a check box, see [`WindParams`].)
    pub angle: i32,
    /// "Interpolate", default on.
    pub interpolate: bool,
    /// `srand` seed.
    pub seed: u32,
}

impl Default for WaterPaintParams {
    fn default() -> Self {
        WaterPaintParams {
            density: 16,
            density_var: 16,
            strength: 50,
            strength_var: 50,
            angle: 0,
            interpolate: true,
            seed: 0,
        }
    }
}

pub type GravityParams = WaterPaintParams;
pub type WashOutParams = WaterPaintParams;

/// Wind parameters: the water-paint set plus the direction check box.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WindParams {
    pub base: WaterPaintParams,
    /// Check box labeled "Eastern wind" / "Western wind":
    /// unchecked (default) the flow offsets are in `[-strength, 0]`, i.e.
    /// pixels are fetched from the left and the picture is blown to the
    /// right; checked, `[0, strength]` (blown to the left).
    pub toward_left: bool,
}

/// Pixel Storm parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelStormParams {
    /// "Strength", 1..=100, default 16: displacement along the
    /// storm direction is `10·(rand() % strength)` sixteenths of a pixel.
    pub strength: i32,
    /// "Var (%)", 0..=100, default 16: sideways displacement
    /// `10·(rand() % (var·strength/200))` sixteenths.
    pub var: i32,
    /// "Involve (%)", 1..=100, default 50.
    pub involve: i32,
    /// "Angle", -180..=180, default 0.
    pub angle: i32,
    /// "Interpolate", default on.
    pub interpolate: bool,
    /// `srand` seed (see [`WaterPaintParams::seed`]).
    pub seed: u32,
}

impl Default for PixelStormParams {
    fn default() -> Self {
        PixelStormParams {
            strength: 16,
            var: 16,
            involve: 50,
            angle: 0,
            interpolate: true,
            seed: 0,
        }
    }
}

/// Fetches the source for a 1/16-pixel position, or `None` if it falls
/// outside the work area.
#[inline]
fn fetch(wa: &Image, x16: i64, y16: i64, interpolate: bool) -> Option<Rgb> {
    let (xi, yi) = (x16 >> 4, y16 >> 4);
    if xi < 0 || yi < 0 || xi >= wa.w as i64 || yi >= wa.h as i64 {
        return None;
    }
    Some(if interpolate {
        sample_bilinear(wa, x16, y16)
    } else {
        wa.get(xi as usize, yi as usize)
    })
}

/// Lattice spacing and offset ranges shared by the field generators.
struct Field {
    sx: i64,
    sy: i64,
    dx: (i64, i64),
    dy: (i64, i64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Gravity,
    Wind,
    WashOut,
}

/// Lattice spacing and offset ranges for `kind`.
fn setup(p: &WaterPaintParams, kind: Kind, toward_left: bool) -> Field {
    let density = p.density.clamp(1, 100) as i64;
    let var = p.density_var.clamp(0, 100) as i64;
    let lo = if kind == Kind::Gravity { -100 } else { 1 };
    let by = p.strength.clamp(lo, 100) as i64;
    let bx = p.strength_var.clamp(0, 100) as i64;
    let c = (bx * by / 200).abs().max(1);
    let along = 103 - density;
    let across = (var * along / 200).max(1);
    match kind {
        // Wash Out uses the Gravity ranges (its dy is drawn as `rand() % strength`).
        Kind::Gravity | Kind::WashOut => Field {
            sx: across,
            sy: along,
            dx: (-c, c),
            dy: (0, by),
        },
        // Wind: spacings swapped, flow horizontal.
        Kind::Wind => Field {
            sx: along,
            sy: across,
            dx: if toward_left { (0, by) } else { (-by, 0) },
            dy: (-c, c),
        },
    }
}

/// UX-214: the drips' field, as fractal noise rather than a lattice of
/// random vectors (which showed as a row of equal sine waves): each drip's
/// length varies smoothly across the flow and slowly along it, long and
/// short side by side, with a sideways wander; nothing repeats. `along` is
/// the direction a pixel fetches from (work-area coordinates), `across`
/// at right angles; `len16` the longest drip and `wander16` the widest
/// wander, in 1/16 pixel; `along_sp` and `across_sp` the drips' spacing.
/// A fetch beyond the area is reflected back into it.
#[allow(clippy::too_many_arguments)]
fn organic_flow(
    src: &Image,
    roi: Rect,
    along: (f32, f32),
    across: (f32, f32),
    len16: f32,
    wander16: f32,
    along_sp: f32,
    across_sp: f32,
    p: &WaterPaintParams,
) -> Image {
    use crate::ops::fx::texture_fill::craquelure::fbm;
    let mut out = src.clone();
    let Some(r) = clip_roi(src, roi) else {
        return out;
    };
    let wa = wa_from_roi(src, r);
    let (w, h) = (wa.w as i64, wa.h as i64);
    let seed = p.seed ^ 0x3c6e_f372;
    let reflect = |v: i64, n: i64| {
        let hi = 16 * n - 16;
        if hi <= 0 {
            return 0;
        }
        let m = v.rem_euclid(2 * hi);
        if m > hi { 2 * hi - m } else { m }
    };
    let (asp, xsp) = (along_sp.max(1.0), across_sp.max(1.0));
    let row = |y: i64| -> Vec<Rgb> {
        (0..w)
            .map(|x| {
                let (fx, fy) = (x as f32, y as f32);
                // Position along and across the flow.
                let u = fx * along.0 + fy * along.1;
                let v = fx * across.0 + fy * across.1;
                let n = 0.5 + 0.8 * fbm(v / xsp, u / (2.5 * asp), 4, seed);
                // Long drips are rarer than short ones.
                let k = n.clamp(0.0, 1.0).powf(1.6);
                let m = wander16 * fbm(v / (2.0 * xsp) + 13.1, u / (1.5 * asp), 3, seed ^ 0x51);
                let x16 = 16 * x + (along.0 * len16 * k + across.0 * m) as i64;
                let y16 = 16 * y + (along.1 * len16 * k + across.1 * m) as i64;
                let (x16, y16) = (reflect(x16, w), reflect(y16, h));
                if p.interpolate {
                    sample_bilinear(&wa, x16, y16)
                } else {
                    wa.get((x16 >> 4) as usize, (y16 >> 4) as usize)
                }
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<Rgb>> = {
        use rayon::prelude::*;
        (0..h).into_par_iter().map(row).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<Rgb>> = (0..h).map(row).collect();
    let mut res = wa.clone();
    for (y, rr) in rows.iter().enumerate() {
        for (x, c) in rr.iter().enumerate() {
            res.set(x, y, *c);
        }
    }
    wa_to_roi(&mut out, r, &res);
    out
}

/// Gravity and Wind: the lattice ranges and spacings (`setup`) as
/// the longest drip, the widest wander and the drips' spacing.
fn organic(src: &Image, roi: Rect, p: &WaterPaintParams, kind: Kind, toward_left: bool) -> Image {
    let f = setup(p, kind, toward_left);
    match kind {
        Kind::Wind => {
            let (len, dir) = if toward_left {
                (f.dx.1, 1.0)
            } else {
                (-f.dx.0, -1.0)
            };
            organic_flow(
                src,
                roi,
                (dir, 0.0),
                (0.0, 1.0),
                (len * f.sx / 8) as f32,
                (f.dy.1 * f.sy / 8) as f32,
                f.sx as f32,
                f.sy as f32,
                p,
            )
        }
        _ => {
            let dir = if f.dy.1 >= 0 { 1.0 } else { -1.0 };
            organic_flow(
                src,
                roi,
                (0.0, dir),
                (1.0, 0.0),
                (f.dy.1.abs() * f.sy / 8) as f32,
                (f.dx.1 * f.sx / 8) as f32,
                f.sy as f32,
                f.sx as f32,
                p,
            )
        }
    }
}

/// Effects → Water paint → Gravity ("Water paint in Gravity field").
/// The vertical sense follows the bottom-up row order.
pub fn gravity(src: &Image, roi: Rect, p: &GravityParams) -> Image {
    organic(src, roi, p, Kind::Gravity, false)
}

/// Effects → Water paint → Wind ("Windy Water paint"): Gravity turned
/// sideways (spacings swapped, flow offsets horizontal).
pub fn wind(src: &Image, roi: Rect, p: &WindParams) -> Image {
    organic(src, roi, &p.base, Kind::Wind, p.toward_left)
}

/// `sin`/`cos` of `-angle`, ×1024, truncated.
fn rotation(angle: i32) -> (i64, i64) {
    let a = -(angle.clamp(-3600, 3600) as f64) * DEG;
    ((a.sin() * 1024.0) as i64, (a.cos() * 1024.0) as i64)
}

/// Effects → Water paint → Wash Out ("Washing out"): the Gravity field
/// generated in a frame rotated by `angle` and sampled per pixel (vertical
/// sense as for Gravity).
pub fn wash_out(src: &Image, roi: Rect, p: &WashOutParams) -> Image {
    // UX-214: the Gravity field turned by `angle`, generated as fractal
    // noise.
    let f = setup(p, Kind::WashOut, false);
    let (s, c) = rotation(p.angle);
    let (s, c) = (s as f32 / 1024.0, c as f32 / 1024.0);
    organic_flow(
        src,
        roi,
        (s, -c),
        (-c, -s),
        (f.dy.1.max(1) * f.sy / 8) as f32,
        (f.dx.1 * f.sx / 8) as f32,
        f.sy as f32,
        f.sx as f32,
        p,
    )
}

/// Effects → Pixel Storm ("Storming...").
pub fn pixel_storm(src: &Image, roi: Rect, p: &PixelStormParams) -> Image {
    let mut out = src.clone();
    let Some(r) = clip_roi(src, roi) else {
        return out;
    };
    let wa = wa_from_roi(src, r);
    let mut res = wa.clone();
    let mut rng = LcgRand::new(p.seed);
    let (s, c) = rotation(p.angle);
    let sv = p.strength.clamp(1, 100) as i64;
    let su = p.var.clamp(0, 100) as i64 * sv / 200;
    let involve_m1 = p.involve.clamp(0, 100) as i64 - 1;
    for y in 0..wa.h {
        for x in 0..wa.w {
            let (x16, y16) = (16 * x as i64, 16 * y as i64);
            let (sx, sy) = if rng.rand() as i64 % 100 > involve_m1 {
                (x16, y16)
            } else {
                let v = (rng.rand() as i64 % sv) * 10;
                let u = if su != 0 {
                    (rng.rand() as i64 % su) * 10
                } else {
                    0
                };
                (x16 + (u * c + v * s) / 1024, y16 + (u * s - v * c) / 1024)
            };
            if let Some(px) = fetch(&wa, sx, sy, p.interpolate) {
                res.set(x, y, px);
            }
        }
    }
    wa_to_roi(&mut out, r, &res);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::fx::accidents::testutil::*;

    #[test]
    fn setup_matches_the_reference() {
        // c = max(1, |50·50/200|) = 12; along = 103-16 = 87;
        // across = max(1, 16·87/200) = 6.
        let f = setup(&WaterPaintParams::default(), Kind::Gravity, false);
        assert_eq!((f.sx, f.sy, f.dx, f.dy), (6, 87, (-12, 12), (0, 50)));
        let f = setup(&WaterPaintParams::default(), Kind::Wind, false);
        assert_eq!((f.sx, f.sy, f.dx, f.dy), (87, 6, (-50, 0), (-12, 12)));
        assert_eq!(rotation(0), (0, 1024));
        assert_eq!(rotation(90), (-1023, 0));
    }

    fn lit_rows(img: &Image, ys: std::ops::Range<usize>) -> usize {
        ys.flat_map(|y| (0..img.w).map(move |x| (x, y)))
            .filter(|&(x, y)| img.get(x, y)[0] == 255)
            .count()
    }

    #[test]
    fn gravity_runs_downward() {
        // Positive gravity fetches from higher row indices = higher in the
        // picture, so a bright top band spreads down, and negative gravity
        // never pulls it down.
        let mut img = Image::new(24, 40, [0; 3]);
        for y in 0..10 {
            for x in 0..24 {
                img.set(x, y, [255; 3]);
            }
        }
        let p = WaterPaintParams {
            interpolate: false,
            ..Default::default()
        };
        assert!(lit_rows(&gravity(&img, img.rect(), &p), 10..40) > 0);
        let p = WaterPaintParams {
            strength: -50,
            interpolate: false,
            ..Default::default()
        };
        assert_eq!(lit_rows(&gravity(&img, img.rect(), &p), 10..40), 0);
    }

    /// UX-214: drips of many lengths, not a repeating wave: under a bright
    /// top band, the depth each column's drip reaches varies, and no shift
    /// of the columns lines it up again.
    #[test]
    fn drips_do_not_repeat() {
        let mut img = Image::new(200, 160, [0; 3]);
        for y in 0..40 {
            for x in 0..200 {
                img.set(x, y, [255; 3]);
            }
        }
        let p = WaterPaintParams {
            interpolate: false,
            seed: 3,
            ..Default::default()
        };
        let out = gravity(&img, img.rect(), &p);
        let depth: Vec<i32> = (0..200)
            .map(|x| (40..160).filter(|&y| out.get(x, y)[0] > 128).count() as i32)
            .collect();
        let (lo, hi) = (depth.iter().min().unwrap(), depth.iter().max().unwrap());
        assert!(hi - lo > 5, "{depth:?}");
        for lag in 3..80 {
            let d: i32 = (0..100).map(|x| (depth[x] - depth[x + lag]).abs()).sum();
            assert!(d > 30, "repeats at {lag}: {d}");
        }
    }

    #[test]
    fn storm_without_involvement_is_identity() {
        let img = gradient(9, 7);
        let p = PixelStormParams {
            involve: 0,
            ..Default::default()
        };
        assert_eq!(pixel_storm(&img, img.rect(), &p), img);
    }

    #[test]
    fn deterministic_roi_and_smoke() {
        let img = gradient(48, 36);
        let roi = Rect {
            x: 5,
            y: 3,
            w: 30,
            h: 25,
        };
        let wp = WaterPaintParams::default();
        let wd = WindParams::default();
        let wl = WindParams {
            toward_left: true,
            ..Default::default()
        };
        let wo = WaterPaintParams {
            angle: 37,
            ..Default::default()
        };
        let ps = PixelStormParams::default();
        type Op<'a> = &'a dyn Fn(&Image, Rect) -> Image;
        let ops: [Op; 5] = [
            &|i, r| gravity(i, r, &wp),
            &|i, r| wind(i, r, &wd),
            &|i, r| wind(i, r, &wl),
            &|i, r| wash_out(i, r, &wo),
            &|i, r| pixel_storm(i, r, &ps),
        ];
        for op in ops {
            let a = op(&img, roi);
            assert_eq!(a, op(&img, roi));
            assert_outside_untouched(&img, &a, roi);
            assert_ne!(a, img);
            smoke(op);
        }
        let wild = WaterPaintParams {
            density: i32::MIN,
            density_var: i32::MAX,
            strength: i32::MAX,
            strength_var: i32::MIN,
            angle: i32::MAX,
            interpolate: true,
            seed: u32::MAX,
        };
        smoke(|i, r| gravity(i, r, &wild));
        smoke(|i, r| wash_out(i, r, &wild));
        let ww = WindParams {
            base: wild.clone(),
            toward_left: true,
        };
        smoke(|i, r| wind(i, r, &ww));
        let wild = PixelStormParams {
            strength: i32::MAX,
            var: i32::MAX,
            involve: i32::MAX,
            angle: i32::MIN,
            interpolate: false,
            seed: 1,
        };
        smoke(|i, r| pixel_storm(i, r, &wild));
        for a in [-180, -135, -90, -45, 45, 90, 135, 180] {
            let p = WaterPaintParams {
                angle: a,
                ..Default::default()
            };
            smoke(|i, r| wash_out(i, r, &p));
        }
    }
}
