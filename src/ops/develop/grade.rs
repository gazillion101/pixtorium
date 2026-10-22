//! Color grading and vignetting, the finishing touches most looks are
//! made of: split toning (a color for the shadows, another for the
//! highlights, in OKLab so lightness stays), a faded, matte black point,
//! and a vignette that darkens or lightens toward the corners in linear
//! light, as a lens does.

use super::color::{Planes, fit_gamut, oklab};
use crate::core::{Image, Rect, Rgb};

/// Split toning and fade. Amounts are 0..1; `balance` (−1..1) moves the
/// split between shadows and highlights; `fade` (0..1) lifts the blacks.
#[derive(Clone, Copy, Debug)]
pub struct Grade {
    pub shadows: Rgb,
    pub shadows_amount: f32,
    pub highlights: Rgb,
    pub highlights_amount: f32,
    pub balance: f32,
    pub fade: f32,
}

/// The direction (OKLab a, b) of a toning color, at unit chroma.
fn hue_of(c: Rgb) -> [f32; 2] {
    let lin = c.map(|v| super::color::srgb_to_linear(v as f32 / 255.0));
    let lab = oklab(lin);
    let n = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if n < 1e-4 {
        [0.0, 0.0]
    } else {
        [lab[1] / n, lab[2] / n]
    }
}

pub fn color_grade(src: &Image, roi: Rect, g: &Grade) -> Image {
    if g.shadows_amount <= 0.0 && g.highlights_amount <= 0.0 && g.fade <= 0.0 {
        return src.clone();
    }
    let (sh, hi) = (hue_of(g.shadows), hue_of(g.highlights));
    // How far a full-strength tint moves the color, in OKLab chroma.
    const REACH: f32 = 0.06;
    let pivot = (0.5 + 0.25 * g.balance.clamp(-1.0, 1.0)).clamp(0.2, 0.8);
    let floor = 0.22 * g.fade.clamp(0.0, 1.0);
    let mut p = Planes::from_image(src, roi);
    p.map(|_, rgb| {
        let lab = oklab(rgb);
        let l = lab[0].clamp(0.0, 1.0);
        // Smooth weights either side of the pivot.
        let ws = ((pivot - l) / pivot).clamp(0.0, 1.0).powf(0.8);
        let wh = ((l - pivot) / (1.0 - pivot)).clamp(0.0, 1.0).powf(0.8);
        let ks = ws * g.shadows_amount * REACH;
        let kh = wh * g.highlights_amount * REACH;
        let a = lab[1] + sh[0] * ks + hi[0] * kh;
        let b = lab[2] + sh[1] * ks + hi[1] * kh;
        // Fade: blacks rise to the floor, whites stay.
        let l = floor + lab[0] * (1.0 - floor);
        fit_gamut([l, a, b])
    });
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

/// Darkens (`amount` < 0) or lightens (> 0) toward the corners of the
/// whole picture; `amount` −1..1, `size` 0..1 (how much of the middle is
/// left alone).
/// UX-152: Photoshop's Dodge and Burn as one operation: exposure in
/// stops (`amount` -1..1 maps to about -2..+2 stops: positive dodges,
/// negative burns) applied with a weight that depends on how light the
/// pixel is: `range` 0 shadows, 1 midtones, 2 highlights (weights 1 at the
/// range's center, falling off smoothly, so the brush's strokes blend).
pub fn dodge_burn(src: &Image, roi: Rect, amount: f32, range: u8) -> Image {
    if amount == 0.0 {
        return src.clone();
    }
    let gain = 2f32.powf(2.0 * amount.clamp(-1.0, 1.0));
    let center = match range {
        0 => 0.1,
        2 => 0.9,
        _ => 0.5,
    };
    let mut p = Planes::from_image(src, roi);
    p.map(|_, rgb| {
        // Lightness as the encoded luma, so the ranges mean what the eye sees.
        let l = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).clamp(0.0, 1.0);
        let l = l.powf(1.0 / 2.2);
        let w = (1.0 - ((l - center).abs() / 0.5)).clamp(0.0, 1.0);
        let w = w * w * (3.0 - 2.0 * w);
        let k = 1.0 + (gain - 1.0) * w;
        rgb.map(|v| v * k)
    });
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

pub fn vignette(src: &Image, roi: Rect, amount: f32, size: f32) -> Image {
    if amount == 0.0 {
        return src.clone();
    }
    let (cx, cy) = (src.w as f32 / 2.0, src.h as f32 / 2.0);
    let inner = 0.15 + 0.6 * size.clamp(0.0, 1.0);
    let outer = inner + 0.7;
    let a = amount.clamp(-1.0, 1.0);
    let w = roi.w.max(1);
    let mut p = Planes::from_image(src, roi);
    p.map(|i, rgb| {
        let x = (roi.x + i % w) as f32 + 0.5;
        let y = (roi.y + i / w) as f32 + 0.5;
        let (dx, dy) = ((x - cx) / cx, (y - cy) / cy);
        let r = ((dx * dx + dy * dy) / 2.0).sqrt() * std::f32::consts::SQRT_2;
        let t = ((r - inner) / (outer - inner)).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        if a < 0.0 {
            rgb.map(|v| v * (1.0 + a * t))
        } else {
            rgb.map(|v| v + (1.0 - v.min(1.0)) * a * t)
        }
    });
    let mut out = src.clone();
    p.write(&mut out, roi);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> Image {
        let mut img = Image::new(64, 8, [0, 0, 0]);
        for (i, p) in img.px.iter_mut().enumerate() {
            let v = ((i % 64) * 4) as u8;
            *p = [v, v, v];
        }
        img
    }

    #[test]
    fn split_toning_tints_shadows_and_highlights_apart() {
        let img = ramp();
        let g = Grade {
            shadows: [0, 128, 160],
            shadows_amount: 1.0,
            highlights: [255, 160, 60],
            highlights_amount: 1.0,
            balance: 0.0,
            fade: 0.0,
        };
        let out = color_grade(&img, img.rect(), &g);
        let dark = out.get(10, 4);
        let light = out.get(54, 4);
        assert!(dark[2] > dark[0], "shadows turn teal: {dark:?}");
        assert!(light[0] > light[2] + 8, "highlights turn orange: {light:?}");
        // Lightness stays about the same.
        let gray = |p: [u8; 3]| p.iter().map(|&v| v as i32).sum::<i32>() / 3;
        assert!((gray(light) - gray(img.get(54, 4))).abs() < 12);
    }

    #[test]
    fn fade_lifts_the_blacks_and_keeps_white() {
        let img = ramp();
        let g = Grade {
            shadows: [128, 128, 128],
            shadows_amount: 0.0,
            highlights: [128, 128, 128],
            highlights_amount: 0.0,
            balance: 0.0,
            fade: 1.0,
        };
        let out = color_grade(&img, img.rect(), &g);
        assert!(
            out.get(0, 0)[0] > 20,
            "black is lifted: {:?}",
            out.get(0, 0)
        );
        assert!(out.get(63, 0)[0] >= 248);
    }

    #[test]
    fn vignette_darkens_the_corners_only() {
        let img = Image::new(100, 80, [180, 180, 180]);
        let out = vignette(&img, img.rect(), -1.0, 0.5);
        assert_eq!(out.get(50, 40), img.get(50, 40), "the middle stays");
        assert!(out.get(0, 0)[0] < 100, "corner: {:?}", out.get(0, 0));
        let light = vignette(&img, img.rect(), 1.0, 0.5);
        assert!(light.get(0, 0)[0] > 230);
    }

    /// UX-152: dodge lightens and burn darkens the chosen range most,
    /// leaves the other ranges nearly alone, and 0 is no change.
    #[test]
    fn dodge_and_burn_work_on_their_range() {
        let mut img = Image::new(3, 1, [0, 0, 0]);
        img.set(0, 0, [30, 30, 30]); // shadow
        img.set(1, 0, [128, 128, 128]); // midtone
        img.set(2, 0, [230, 230, 230]); // highlight
        for (range, which) in [(0u8, 0usize), (1, 1), (2, 2)] {
            let up = dodge_burn(&img, img.rect(), 0.6, range);
            let down = dodge_burn(&img, img.rect(), -0.6, range);
            for x in 0..3 {
                let (u, d, o) = (
                    up.get(x, 0)[0] as i32,
                    down.get(x, 0)[0] as i32,
                    img.get(x, 0)[0] as i32,
                );
                if x == which {
                    assert!(
                        u > o + 8 && d < o - 8,
                        "range {range} at {x}: {d} < {o} < {u}"
                    );
                } else if (x as i32 - which as i32).abs() == 2 {
                    assert_eq!(
                        (u, d),
                        (o, o),
                        "range {range}: the far tones are untouched at {x}"
                    );
                }
            }
        }
        assert_eq!(dodge_burn(&img, img.rect(), 0.0, 1).px, img.px);
        // Only inside the area.
        let roi = Rect {
            x: 1,
            y: 0,
            w: 1,
            h: 1,
        };
        let part = dodge_burn(&img, roi, 0.6, 1);
        assert_eq!(part.get(0, 0), img.get(0, 0));
        assert!(part.get(1, 0)[0] > 140);
    }
}
