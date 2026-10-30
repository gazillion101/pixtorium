//! Tone: Levels, Curves (monotone, never overshooting), Light (exposure,
//! contrast, highlights, shadows, whites, blacks) and Clarity.
//!
//! Levels and Curves work on the encoded values, as in Photoshop (their
//! numbers are the ones people know); Light and Clarity work in linear
//! light on log luminance, split into base and detail by the guided
//! filter so that local changes leave no halos.

use super::color::{Planes, fit_gamut, oklab, par_each};
use super::guided::guided_self;
use crate::core::{Image, Rect};

/// Which channels a tone change applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Rgb,
    Red,
    Green,
    Blue,
    /// OKLab lightness only: hue and chroma stay.
    Luminosity,
}

impl Channel {
    pub fn parse(s: &str) -> Channel {
        match s {
            "red" => Channel::Red,
            "green" => Channel::Green,
            "blue" => Channel::Blue,
            "luminosity" => Channel::Luminosity,
            _ => Channel::Rgb,
        }
    }
}

/// Applies a 0..1 → 0..1 tone function to `roi`.
fn apply_tone(src: &Image, roi: Rect, ch: Channel, f: &(dyn Fn(f32) -> f32 + Sync)) -> Image {
    let mut out = src.clone();
    match ch {
        Channel::Luminosity => {
            let mut p = Planes::from_image(src, roi);
            // New lightness, same hue and chroma (reduced only where the
            // color would leave the gamut).
            p.map(|_, c| {
                let lab = oklab(c);
                fit_gamut([f(lab[0].clamp(0.0, 1.0)), lab[1], lab[2]])
            });
            p.write(&mut out, roi);
        }
        _ => {
            let lut: [u8; 256] =
                std::array::from_fn(|v| (f(v as f32 / 255.0).clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            let which = match ch {
                Channel::Red => [true, false, false],
                Channel::Green => [false, true, false],
                Channel::Blue => [false, false, true],
                _ => [true, true, true],
            };
            for y in roi.y..roi.y + roi.h {
                for p in &mut out.row_mut(y)[roi.x..roi.x + roi.w] {
                    for c in 0..3 {
                        if which[c] {
                            p[c] = lut[p[c] as usize];
                        }
                    }
                }
            }
        }
    }
    out
}

/// Levels: input black and white points, midtone gamma, output range
/// (all 0..255 except gamma).
#[derive(Clone, Copy, Debug)]
pub struct Levels {
    pub in_black: f32,
    pub in_white: f32,
    pub gamma: f32,
    pub out_black: f32,
    pub out_white: f32,
}

impl Levels {
    pub fn map(&self, v: f32) -> f32 {
        let (ib, iw) = (
            self.in_black / 255.0,
            (self.in_white / 255.0).max(self.in_black / 255.0 + 1e-3),
        );
        let t = ((v - ib) / (iw - ib)).clamp(0.0, 1.0);
        let t = t.powf(1.0 / self.gamma.max(0.01));
        (self.out_black + t * (self.out_white - self.out_black)) / 255.0
    }
}

pub fn levels(src: &Image, roi: Rect, ch: Channel, l: &Levels) -> Image {
    apply_tone(src, roi, ch, &|v| l.map(v))
}

/// A monotone cubic through the points (Fritsch-Carlson): smooth, and
/// between two points it never goes beyond them (no overshoot, unlike
/// natural splines). Points are (input, output) in 0..1; ends are held.
pub struct Monotone {
    x: Vec<f32>,
    y: Vec<f32>,
    m: Vec<f32>,
}

impl Monotone {
    pub fn new(points: &[(f32, f32)]) -> Monotone {
        let mut p: Vec<(f32, f32)> = points.to_vec();
        p.sort_by(|a, b| a.0.total_cmp(&b.0));
        p.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6);
        if p.is_empty() {
            p = vec![(0.0, 0.0), (1.0, 1.0)];
        }
        let x: Vec<f32> = p.iter().map(|q| q.0).collect();
        let y: Vec<f32> = p.iter().map(|q| q.1).collect();
        let n = x.len();
        let mut m = vec![0f32; n];
        if n >= 2 {
            let d: Vec<f32> = (0..n - 1)
                .map(|k| (y[k + 1] - y[k]) / (x[k + 1] - x[k]))
                .collect();
            m[0] = d[0];
            m[n - 1] = d[n - 2];
            for k in 1..n - 1 {
                m[k] = if d[k - 1] * d[k] <= 0.0 {
                    0.0
                } else {
                    (d[k - 1] + d[k]) / 2.0
                };
            }
            for k in 0..n - 1 {
                if d[k] == 0.0 {
                    m[k] = 0.0;
                    m[k + 1] = 0.0;
                    continue;
                }
                let (a, b) = (m[k] / d[k], m[k + 1] / d[k]);
                let s = a * a + b * b;
                if s > 9.0 {
                    let t = 3.0 / s.sqrt();
                    m[k] = t * a * d[k];
                    m[k + 1] = t * b * d[k];
                }
            }
        }
        Monotone { x, y, m }
    }

    pub fn eval(&self, v: f32) -> f32 {
        let n = self.x.len();
        if n == 1 || v <= self.x[0] {
            return self.y[0];
        }
        if v >= self.x[n - 1] {
            return self.y[n - 1];
        }
        let k = self.x.partition_point(|&x| x <= v) - 1;
        let h = self.x[k + 1] - self.x[k];
        let t = (v - self.x[k]) / h;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * self.y[k]
            + (t3 - 2.0 * t2 + t) * h * self.m[k]
            + (-2.0 * t3 + 3.0 * t2) * self.y[k + 1]
            + (t3 - t2) * h * self.m[k + 1]
    }
}

/// Curves through `points` ((in, out) on 0..255); the ends default to
/// (0, 0) and (255, 255) unless given.
pub fn curves(src: &Image, roi: Rect, ch: Channel, points: &[(f32, f32)], smooth: bool) -> Image {
    let mut p: Vec<(f32, f32)> = points
        .iter()
        .map(|&(a, b)| (a.clamp(0.0, 255.0) / 255.0, b.clamp(0.0, 255.0) / 255.0))
        .collect();
    if !p.iter().any(|q| q.0 <= 0.0) {
        p.push((0.0, 0.0));
    }
    if !p.iter().any(|q| q.0 >= 1.0) {
        p.push((1.0, 1.0));
    }
    let c = Monotone::new(&p);
    if smooth {
        apply_tone(src, roi, ch, &|v| c.eval(v))
    } else {
        let (xs, ys) = (c.x.clone(), c.y.clone());
        apply_tone(src, roi, ch, &move |v| {
            let k = xs.partition_point(|&x| x <= v).clamp(1, xs.len() - 1);
            let (x0, x1, y0, y1) = (xs[k - 1], xs[k], ys[k - 1], ys[k]);
            if v <= x0 {
                y0
            } else if v >= x1 {
                y1
            } else {
                y0 + (y1 - y0) * (v - x0) / (x1 - x0)
            }
        })
    }
}

/// Lightroom-style basic tone, all in −100..100 except exposure (stops).
#[derive(Clone, Copy, Debug, Default)]
pub struct Light {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
}

impl Light {
    pub fn is_identity(&self) -> bool {
        [
            self.exposure,
            self.contrast,
            self.highlights,
            self.shadows,
            self.whites,
            self.blacks,
        ]
        .iter()
        .all(|v| *v == 0.0)
    }
}

/// Radius of the base/detail split: about 2 % of the image.
pub fn base_radius(w: usize, h: usize) -> usize {
    ((w.max(h) as f32 * 0.02).round() as usize).max(2)
}

const MID: f32 = -2.473_931_2; // log2(0.18)

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Scales each pixel's color so its luminance becomes `new` (keeps hue
/// and saturation), then tames values above white with a soft shoulder.
fn relight(p: &mut Planes, lum: &[f32], new: &[f32], shoulder: bool) {
    p.map(|i, mut c| {
        let y = lum[i];
        if y > 1e-6 {
            let k = new[i] / y;
            c = c.map(|v| v * k);
        } else {
            c = [new[i]; 3];
        }
        if shoulder {
            let m = c[0].max(c[1]).max(c[2]);
            const KNEE: f32 = 0.85;
            if m > KNEE {
                let t = KNEE + (1.0 - KNEE) * (1.0 - (-(m - KNEE) / (1.0 - KNEE)).exp());
                c = c.map(|v| v * t / m);
            }
        }
        c
    });
}

pub fn light(src: &Image, roi: Rect, l: &Light) -> Image {
    if l.is_identity() || roi.is_empty() {
        return src.clone();
    }
    let mut p = Planes::from_image(src, roi);
    let lum = p.luminance();
    const EPS: f32 = 1.0 / 4096.0;
    // Log luminance relative to mid gray, after exposure.
    let mut x = vec![0f32; lum.len()];
    par_each(&mut x, |i, v| *v = (lum[i] + EPS).log2() - MID + l.exposure);
    let local = l.highlights != 0.0 || l.shadows != 0.0;
    let base = if local {
        guided_self(&x, p.w, p.h, base_radius(p.w, p.h), 0.25)
    } else {
        x.clone()
    };
    let contrast = 1.0 + l.contrast / 100.0 * 0.5;
    let (hl, sh) = (l.highlights / 100.0 * 1.5, l.shadows / 100.0 * 1.5);
    // Whites and blacks move the end points (in linear light).
    let white = 2f32.powf(-l.whites / 100.0 * 0.6);
    let black = -l.blacks / 100.0 * 0.02;
    let mut new = vec![0f32; x.len()];
    par_each(&mut new, |i, out| {
        let b = base[i];
        let detail = x[i] - b;
        let mut nb = b * contrast;
        nb += sh * sigmoid(-(nb + 1.0) * 2.0) + hl * sigmoid((nb - 1.0) * 2.0);
        let y = (2f32.powf(nb + detail * contrast + MID) - EPS).max(0.0);
        *out = ((y - black) / (white - black)).max(0.0);
    });
    // On light (L-122) nothing is squeezed under white.
    let shoulder = (l.exposure > 0.0 || l.whites > 0.0 || l.highlights > 0.0 || l.shadows > 0.0)
        && !super::color::light_mode();
    relight(&mut p, &lum, &new, shoulder);
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

/// Clarity: more (or less) mid-frequency contrast, from the guided
/// filter's detail layer of log luminance (−100..100).
pub fn clarity(src: &Image, roi: Rect, amount: f32) -> Image {
    if amount == 0.0 || roi.is_empty() {
        return src.clone();
    }
    let mut p = Planes::from_image(src, roi);
    let lum = p.luminance();
    const EPS: f32 = 1.0 / 4096.0;
    let mut x = vec![0f32; lum.len()];
    par_each(&mut x, |i, v| *v = (lum[i] + EPS).log2());
    let base = guided_self(&x, p.w, p.h, base_radius(p.w, p.h), 0.1);
    let k = amount / 100.0 * 0.8;
    let mut new = vec![0f32; x.len()];
    par_each(&mut new, |i, v| {
        *v = (2f32.powf(x[i] + k * (x[i] - base[i])) - EPS).max(0.0)
    });
    relight(
        &mut p,
        &lum,
        &new,
        amount > 0.0 && !super::color::light_mode(),
    );
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> Image {
        let mut img = Image::new(64, 16, [0, 0, 0]);
        for y in 0..16 {
            for x in 0..64 {
                let v = (x * 4) as u8;
                img.set(x, y, [v, v / 2, 255 - v]);
            }
        }
        img
    }

    #[test]
    fn monotone_curve_passes_its_points_and_never_overshoots() {
        let c = Monotone::new(&[(0.0, 0.0), (0.25, 0.6), (0.3, 0.62), (1.0, 1.0)]);
        assert!((c.eval(0.25) - 0.6).abs() < 1e-6);
        let mut prev = 0.0;
        for i in 0..=1000 {
            let v = c.eval(i as f32 / 1000.0);
            assert!(v >= prev - 1e-6, "rises");
            assert!((0.0..=1.0).contains(&v));
            prev = v;
        }
        // Between (0.25, 0.6) and (0.3, 0.62) it stays inside them.
        for i in 0..=50 {
            let v = c.eval(0.25 + 0.05 * i as f32 / 50.0);
            assert!((0.6 - 1e-5..=0.62 + 1e-5).contains(&v));
        }
    }

    #[test]
    fn defaults_change_nothing() {
        let img = ramp();
        let r = img.rect();
        let id = Levels {
            in_black: 0.0,
            in_white: 255.0,
            gamma: 1.0,
            out_black: 0.0,
            out_white: 255.0,
        };
        assert_eq!(levels(&img, r, Channel::Rgb, &id), img);
        assert_eq!(curves(&img, r, Channel::Rgb, &[], true), img);
        assert_eq!(light(&img, r, &Light::default()), img);
        assert_eq!(clarity(&img, r, 0.0), img);
    }

    #[test]
    fn levels_stretch_and_gamma() {
        let img = ramp();
        let l = Levels {
            in_black: 64.0,
            in_white: 192.0,
            gamma: 1.0,
            out_black: 0.0,
            out_white: 255.0,
        };
        let out = levels(&img, img.rect(), Channel::Red, &l);
        assert_eq!(out.get(16, 0)[0], 0); // 64 → black
        assert_eq!(out.get(32, 0)[0], 128); // 128 → middle
        assert_eq!(out.get(48, 0)[0], 255); // 192 → white
        assert_eq!(out.get(32, 0)[1], img.get(32, 0)[1], "red only");
        let g = Levels {
            gamma: 2.0,
            in_black: 0.0,
            in_white: 255.0,
            out_black: 0.0,
            out_white: 255.0,
        };
        assert!(
            levels(&img, img.rect(), Channel::Rgb, &g).get(16, 0)[0] > 64,
            "gamma > 1 brightens"
        );
    }

    #[test]
    fn luminosity_curves_keep_grays_gray() {
        let img = Image::new(4, 4, [100, 100, 100]);
        let out = curves(
            &img,
            img.rect(),
            Channel::Luminosity,
            &[(100.0, 160.0)],
            true,
        );
        let p = out.get(0, 0);
        assert!(p[0] > 140 && p[0] == p[1] && p[1] == p[2], "{p:?}");
    }

    #[test]
    fn exposure_doubles_linear_light() {
        let img = Image::new(8, 8, [100, 100, 100]); // linear ≈ 0.127
        let out = light(
            &img,
            img.rect(),
            &Light {
                exposure: 1.0,
                ..Default::default()
            },
        );
        // 2 × 0.127 = 0.254 linear ≈ 137 encoded.
        let v = out.get(3, 3)[0] as i32;
        assert!((v - 137).abs() <= 2, "{v}");
    }

    #[test]
    fn shadows_lift_dark_areas_more_than_bright_ones() {
        let mut img = Image::new(40, 20, [30, 30, 30]);
        for y in 0..20 {
            for x in 20..40 {
                img.set(x, y, [220, 220, 220]);
            }
        }
        let out = light(
            &img,
            img.rect(),
            &Light {
                shadows: 100.0,
                ..Default::default()
            },
        );
        let (dark, bright) = (
            out.get(5, 10)[0] as i32 - 30,
            out.get(35, 10)[0] as i32 - 220,
        );
        assert!(
            dark > 15 && bright.abs() < 8,
            "dark +{dark}, bright {bright}"
        );
        let out = light(
            &img,
            img.rect(),
            &Light {
                highlights: -100.0,
                ..Default::default()
            },
        );
        let (dark, bright) = (
            out.get(5, 10)[0] as i32 - 30,
            out.get(35, 10)[0] as i32 - 220,
        );
        assert!(
            bright < -15 && dark.abs() < 5,
            "dark {dark}, bright {bright}"
        );
    }

    #[test]
    fn clarity_adds_local_contrast_without_changing_flat_areas() {
        let mut img = Image::new(60, 20, [120, 120, 120]);
        for y in 0..20 {
            for x in 28..32 {
                img.set(x, y, [160, 160, 160]);
            }
        }
        let out = clarity(&img, img.rect(), 100.0);
        assert!(out.get(30, 10)[0] > 160, "the stripe stands out more");
        assert!((out.get(3, 10)[0] as i32 - 120).abs() <= 1, "flat stays");
    }
}
