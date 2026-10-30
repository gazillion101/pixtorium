//! What film does that a sensor does not: grain, glow and halation
//! (docs/requirements/usability.md, UX-42).

use super::color::{Planes, linear_to_srgb, par_each, par_fill, srgb_to_linear};
use super::guided::box_mean;
use crate::core::{Image, Rect, Rgb};

/// Film grain settings (percent values 0..100 unless noted).
#[derive(Clone, Copy, Debug)]
pub struct Grain {
    pub amount: f32,
    /// Grain size, 1..10, relative to the picture (see `cell`).
    pub size: f32,
    /// 0 = soft clumps, 100 = fine speckle.
    pub roughness: f32,
    /// 0 = monochrome grain, 100 = independent in each channel.
    pub color: f32,
    pub seed: u32,
}

/// A hash of a lattice point and stream, uniform in -1..1.
fn hash(x: i64, y: i64, seed: u32, stream: u32) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B1_85EB_CA87)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ ((seed as u64) << 32 | stream as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^= h >> 33;
    ((h >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
}

/// Smooth value noise on a lattice of `cell` pixels.
fn clumps(x: f32, y: f32, cell: f32, seed: u32, stream: u32) -> f32 {
    let (u, v) = (x / cell, y / cell);
    let (x0, y0) = (u.floor(), v.floor());
    let (fx, fy) = (u - x0, v - y0);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (s(fx), s(fy));
    let (x0, y0) = (x0 as i64, y0 as i64);
    let n = |dx, dy| hash(x0 + dx, y0 + dy, seed, stream);
    let top = n(0, 0) * (1.0 - fx) + n(1, 0) * fx;
    let bottom = n(0, 1) * (1.0 - fx) + n(1, 1) * fx;
    top * (1.0 - fy) + bottom * fy
}

pub fn grain(src: &Image, roi: Rect, g: &Grain) -> Image {
    if g.amount <= 0.0 || roi.is_empty() {
        return src.clone();
    }
    // The grain's size follows the picture, so it looks alike on a phone
    // photo and a scan.
    let cell = (g.size.max(1.0) * src.w.max(src.h) as f32 / 1500.0).max(1.0);
    let k = g.amount / 100.0 * 0.22;
    let rough = (g.roughness / 100.0).clamp(0.0, 1.0);
    let color = (g.color / 100.0).clamp(0.0, 1.0);
    let seed = g.seed;
    // The picture's own encoded values: the grain is added where the eye
    // judges lightness, with no round trip through linear light.
    let mut out = src.clone();
    let area = crate::core::Rect {
        x: roi.x.min(src.w),
        y: roi.y.min(src.h),
        w: roi.w.min(src.w.saturating_sub(roi.x)),
        h: roi.h.min(src.h.saturating_sub(roi.y)),
    };
    par_fill(&mut out, area, |lx, ly| {
        // Position in the whole picture, not in the selection.
        let (x, y) = ((area.x + lx) as i64, (area.y + ly) as i64);
        let noise = |stream: u32| {
            let soft = clumps(x as f32, y as f32, cell, seed, stream);
            let fine = hash(x, y, seed, stream + 100);
            // Both are roughly uniform; their sum is bell-shaped.
            (soft * (1.0 - rough) + fine * rough) * 1.2
        };
        let mono = noise(0);
        let enc = src.get(x as usize, y as usize).map(|v| v as f32 / 255.0);
        let l = 0.2126 * enc[0] + 0.7152 * enc[1] + 0.0722 * enc[2];
        // Most in the midtones, a little everywhere.
        let weight = 0.25 + 0.75 * 4.0 * l * (1.0 - l);
        let mut px = [0u8; 3];
        for c in 0..3 {
            let n = mono * (1.0 - color) + noise(c as u32 + 1) * color;
            px[c] = ((enc[c] + n * k * weight).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        Some(px)
    });
    out
}

/// A light that bleeds from the bright parts.
#[derive(Clone, Copy, Debug)]
pub struct Bloom {
    pub amount: f32,
    /// Spread, 1..100, relative to the picture's shorter side.
    pub spread: f32,
    /// How bright counts as bright, 0..100.
    pub threshold: f32,
    /// The color of the bled light; `None` keeps the highlights' own.
    pub tint: Option<Rgb>,
}

/// A soft blur: three box passes approximate a Gaussian.
fn soften(plane: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut v = plane.to_vec();
    for _ in 0..3 {
        v = box_mean(&v, w, h, r.max(1));
    }
    v
}

pub fn bloom(src: &Image, roi: Rect, b: &Bloom) -> Image {
    if b.amount <= 0.0 || roi.is_empty() {
        return src.clone();
    }
    let mut p = Planes::from_image(src, roi);
    let (w, h) = (p.w, p.h);
    let short = src.w.min(src.h) as f32;
    let r = (b.spread / 100.0 * short * 0.08 / 3.0).round().max(1.0) as usize;
    let t = (b.threshold / 100.0).clamp(0.0, 0.99);
    let lum = p.luminance();
    // How much of each pixel is "bright", by its perceptual lightness.
    let mut mask = vec![0f32; lum.len()];
    par_each(&mut mask, |i, m| {
        let l = linear_to_srgb(lum[i].clamp(0.0, 1.0));
        let x = ((l - t) / (1.0 - t)).clamp(0.0, 1.0);
        *m = x * x * (3.0 - 2.0 * x);
    });
    let k = b.amount / 100.0;
    let tint = b.tint.map(|c| c.map(|v| srgb_to_linear(v as f32 / 255.0)));
    let glow: [Vec<f32>; 3] = match tint {
        // The bled light is the highlights' own color.
        None => {
            let mut chans = [vec![], vec![], vec![]];
            for (c, out) in chans.iter_mut().enumerate() {
                let mut plane = p.c[c].clone();
                par_each(&mut plane, |i, v| *v *= mask[i]);
                *out = soften(&plane, w, h, r);
            }
            chans
        }
        // The bled light is one color, as bright as the highlights.
        Some(t) => {
            let mut plane = lum.clone();
            par_each(&mut plane, |i, v| *v *= mask[i]);
            let y = soften(&plane, w, h, r);
            [
                y.iter().map(|v| v * t[0]).collect(),
                y.iter().map(|v| v * t[1]).collect(),
                y.iter().map(|v| v * t[2]).collect(),
            ]
        }
    };
    // Screen: light only adds, and never passes white.
    p.map(|i, rgb| {
        let mut o = rgb;
        for c in 0..3 {
            let g = (glow[c][i] * k).min(1.0);
            o[c] = rgb[c] + g - rgb[c] * g;
        }
        o
    });
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(v: u8) -> Image {
        Image::new(64, 48, [v, v, v])
    }

    fn g(amount: f32) -> Grain {
        Grain {
            amount,
            size: 3.0,
            roughness: 50.0,
            color: 0.0,
            seed: 1,
        }
    }

    fn all(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    fn spread(img: &Image) -> f32 {
        let v: Vec<f32> = img.px.iter().map(|p| p[0] as f32).collect();
        let m = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn grain_is_deterministic_and_zero_amount_changes_nothing() {
        let src = flat(128);
        let a = grain(&src, all(&src), &g(40.0));
        let b = grain(&src, all(&src), &g(40.0));
        assert_eq!(a.px, b.px);
        assert_ne!(a.px, src.px);
        assert_eq!(grain(&src, all(&src), &g(0.0)).px, src.px);
        let other = Grain { seed: 2, ..g(40.0) };
        assert_ne!(
            grain(&src, all(&src), &other).px,
            a.px,
            "the seed changes it"
        );
    }

    #[test]
    fn grain_grows_with_amount_and_keeps_the_average() {
        let src = flat(128);
        let weak = grain(&src, all(&src), &g(20.0));
        let strong = grain(&src, all(&src), &g(80.0));
        assert!(spread(&strong) > spread(&weak) * 2.0);
        let mean = |i: &Image| i.px.iter().map(|p| p[0] as f32).sum::<f32>() / i.px.len() as f32;
        assert!((mean(&strong) - 128.0).abs() < 4.0, "{}", mean(&strong));
    }

    #[test]
    fn grain_is_strongest_in_the_midtones() {
        let mid = grain(&flat(128), all(&flat(128)), &g(60.0));
        let dark = grain(&flat(8), all(&flat(8)), &g(60.0));
        let bright = grain(&flat(248), all(&flat(248)), &g(60.0));
        assert!(spread(&mid) > spread(&dark) && spread(&mid) > spread(&bright));
    }

    #[test]
    fn grain_follows_the_picture_not_the_selection() {
        let src = flat(128);
        let whole = grain(&src, all(&src), &g(50.0));
        let part = Rect {
            x: 10,
            y: 8,
            w: 20,
            h: 16,
        };
        let some = grain(&src, part, &g(50.0));
        for y in 0..src.h {
            for x in 0..src.w {
                let inside = (10..30).contains(&x) && (8..24).contains(&y);
                if inside {
                    assert_eq!(some.px[y * src.w + x], whole.px[y * src.w + x]);
                } else {
                    assert_eq!(some.px[y * src.w + x], src.px[y * src.w + x]);
                }
            }
        }
    }

    #[test]
    fn color_grain_differs_between_channels_and_mono_does_not() {
        let src = flat(128);
        let mono = grain(&src, all(&src), &g(60.0));
        assert!(mono.px.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        let col = grain(
            &src,
            all(&src),
            &Grain {
                color: 100.0,
                ..g(60.0)
            },
        );
        assert!(col.px.iter().any(|p| p[0] != p[1]));
    }

    fn spot() -> Image {
        let mut img = Image::new(64, 64, [10, 10, 10]);
        for y in 28..36 {
            for x in 28..36 {
                img.set(x, y, [255, 255, 255]);
            }
        }
        img
    }

    fn b(amount: f32, tint: Option<Rgb>) -> Bloom {
        Bloom {
            amount,
            spread: 30.0,
            threshold: 60.0,
            tint,
        }
    }

    #[test]
    fn glow_spreads_light_from_the_bright_spot_only() {
        let src = spot();
        let out = bloom(&src, all(&src), &b(80.0, None));
        assert!(
            out.get(26, 31)[0] > src.get(26, 31)[0] + 5,
            "beside the spot"
        );
        assert_eq!(out.get(31, 31), [255, 255, 255], "never past white");
        assert_eq!(out.get(1, 1), src.get(1, 1), "far away is untouched");
        assert_eq!(bloom(&src, all(&src), &b(0.0, None)).px, src.px);
    }

    #[test]
    fn halation_bleeds_the_tint() {
        let src = spot();
        let out = bloom(&src, all(&src), &b(100.0, Some([255, 60, 20])));
        let p = out.get(26, 31);
        assert!(p[0] > p[2] + 10, "red beside the spot: {p:?}");
    }

    #[test]
    fn a_dark_picture_gets_no_glow() {
        let src = flat(40);
        assert_eq!(bloom(&src, all(&src), &b(100.0, None)).px, src.px);
    }
}
