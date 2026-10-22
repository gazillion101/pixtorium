//! Auto-enhance: a predictable classical chain. White balance from the
//! picture, a percentile stretch of luminance, exposure toward a mid-gray
//! key, a little clarity and vibrance; `strength` (0..1) scales it all.

use super::chroma::{Balance, balance_gains};
use super::color::Planes;
use super::tone;
use crate::core::{Image, Rect};

/// What auto-enhance decided, for reporting and tests.
#[derive(Clone, Debug, PartialEq)]
pub struct Decisions {
    pub gains: [f32; 3],
    pub black: f32,
    pub white: f32,
    pub exposure: f32,
}

fn percentile(v: &mut [f32], q: f64) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let k = ((v.len() as f64 * q) as usize).min(v.len() - 1);
    let (_, x, _) = v.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    *x
}

pub fn decide(src: &Image, roi: Rect, strength: f32) -> Decisions {
    let p = Planes::from_image(src, roi);
    // A cast is corrected most of the way at the default strength, never
    // fully: auto white balance can be
    // fooled by pictures that are meant to be colored (sunsets).
    let g = balance_gains(&p, Balance::Auto)
        .map(|v| 1.0 + (v.clamp(0.6, 1.6) - 1.0) * strength.min(0.8));
    let step = (p.len() / 1_000_000).max(1);
    let mut lum: Vec<f32> = (0..p.len())
        .step_by(step)
        .map(|i| 0.2126 * p.c[0][i] * g[0] + 0.7152 * p.c[1][i] * g[1] + 0.0722 * p.c[2][i] * g[2])
        .collect();
    let black = percentile(&mut lum, 0.001).min(0.05) * strength;
    let white = 1.0 + (percentile(&mut lum, 0.999).max(0.5) - 1.0) * strength;
    // Log-average luminance after the stretch, toward 0.18.
    let n = lum.len().max(1) as f64;
    let logavg = (lum
        .iter()
        .map(|&y| (((y - black) / (white - black)).max(0.0) as f64 + 1e-4).ln())
        .sum::<f64>()
        / n)
        .exp() as f32;
    // Up to two and a half stops brighter for a dark picture (a third of a stop
    // left a very dark photo at half its brightness), but only up to a stop
    // darker for a bright one, which may be meant that way.
    let stops = (0.18 / logavg.max(1e-4)).log2();
    let exposure = if stops > 0.0 {
        stops.min(2.5) * (1.4 * strength).min(1.0)
    } else {
        stops.max(-1.0) * 0.5 * strength
    };
    Decisions {
        gains: g,
        black,
        white,
        exposure,
    }
}

pub fn auto_enhance(src: &Image, roi: Rect, strength: f32) -> Image {
    if strength <= 0.0 || roi.is_empty() {
        return src.clone();
    }
    let d = decide(src, roi, strength);
    let mut p = Planes::from_image(src, roi);
    for i in 0..p.len() {
        let c = p.get(i);
        let c: [f32; 3] =
            std::array::from_fn(|k| ((c[k] * d.gains[k] - d.black) / (d.white - d.black)).max(0.0));
        p.set(i, c);
    }
    let mut out = src.clone();
    p.write(&mut out, roi);
    let out = tone::light(
        &out,
        roi,
        &tone::Light {
            exposure: d.exposure,
            ..Default::default()
        },
    );
    let out = tone::clarity(&out, roi, 15.0 * strength);
    super::chroma::vibrance(&out, roi, 20.0 * strength, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brightens_a_dull_dark_picture_and_spreads_its_range() {
        let mut img = Image::new(50, 30, [0, 0, 0]);
        for y in 0..30 {
            for x in 0..50 {
                let v = (30 + x * 2) as u8; // 30..128, dark and flat
                img.set(x, y, [v, v, (v as u32 * 9 / 10) as u8]);
            }
        }
        let out = auto_enhance(&img, img.rect(), 1.0);
        let mean = |i: &Image| i.px.iter().map(|p| p[1] as u32).sum::<u32>() / i.px.len() as u32;
        assert!(
            mean(&out) > mean(&img) + 10,
            "{} → {}",
            mean(&img),
            mean(&out)
        );
        let hi = out.px.iter().map(|p| p[1]).max().unwrap();
        assert!(hi > 160, "stretched up to {hi}");
        assert_eq!(auto_enhance(&img, img.rect(), 0.0), img);
    }

    fn sample() -> Image {
        const SAMPLE: &[u8] = include_bytes!("../../../assets/sample.jpg");
        crate::formats::load_bytes(SAMPLE, Some(crate::formats::Format::Jpeg)).unwrap()
    }

    fn mean(i: &Image) -> [f64; 3] {
        let mut m = [0.0; 3];
        for p in &i.px {
            for c in 0..3 {
                m[c] += p[c] as f64;
            }
        }
        m.map(|v| v / i.px.len() as f64)
    }

    /// The default "Make it better" (strength 0.7) on a clearly bad copy of
    /// the sample photo lands near the original, not half way.
    #[test]
    fn one_click_fixes_a_dark_and_a_tinted_copy() {
        let orig = sample();
        let want = mean(&orig);
        let scale = |f: [f64; 3]| {
            let mut i = orig.clone();
            for p in &mut i.px {
                for c in 0..3 {
                    p[c] = (p[c] as f64 * f[c]).round().min(255.0) as u8;
                }
            }
            i
        };
        let dark = scale([0.35, 0.35, 0.35]);
        let got = mean(&auto_enhance(&dark, dark.rect(), 0.7));
        eprintln!("dark: want {want:?} got {got:?}");
        for c in 0..3 {
            assert!(
                got[c] > 0.78 * want[c],
                "dark channel {c}: {} of {}",
                got[c],
                want[c]
            );
        }
        let yellow = scale([1.0, 0.92, 0.62]);
        let got = mean(&auto_enhance(&yellow, yellow.rect(), 0.7));
        eprintln!("yellow: want {want:?} got {got:?}");
        // Blue (the channel the cast cut) comes back more than half way.
        let before = mean(&yellow);
        assert!(
            (got[2] - before[2]) / (want[2] - before[2]) > 0.5,
            "blue {} of {} (was {})",
            got[2],
            want[2],
            before[2]
        );
    }
}
