//! UX-240: Effects › Distort › Pond ripples: rings spreading on still water
//! from the picture's middle, the picture seen as its reflection on them.
//!
//! The water's height at distance r from the middle is a sine wave of
//! wavelength λ (Rings: how many fit from the middle to a corner), its
//! amplitude rising over the first wavelength (the water is calm right at
//! the middle) and fading outward (Spread: how far the rings reach). Each
//! pixel shows the picture moved along its radius by the wave's slope there,
//! as a reflection shifts on rippled water; slopes facing the light (from
//! above) are lighter and slopes facing away darker, and the crests glint
//! (Shine).

use crate::core::{Image, Rect};

/// Pond ripples' settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// How many rings fit from the middle to a corner, 2..=60.
    pub rings: u32,
    /// How high the waves are, 0..=100.
    pub height: u32,
    /// How far the rings reach before they fade, 0..=100.
    pub spread: u32,
    /// How much the water's slopes and crests catch the light, 0..=100.
    pub shine: u32,
    /// How flat the water is seen, 0..=100: 0 from straight above (round
    /// rings), more toward the horizon (flatter ellipses).
    pub tilt: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            rings: 14,
            height: 50,
            spread: 60,
            shine: 50,
            tilt: 55,
        }
    }
}

fn sample(img: &Image, x: f32, y: f32) -> [f32; 3] {
    let x = x.clamp(0.0, (img.w - 1) as f32);
    let y = y.clamp(0.0, (img.h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let p = |x, y| img.get(x, y).map(|v| v as f32);
    let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
    std::array::from_fn(|k| {
        (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
    })
}

/// Pond ripples over `roi` of `src`; pixels outside it are unchanged.
pub fn ripples(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w < 3 || roi.h < 3 || p.height == 0 {
        return out;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w as f32, area.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let corner = (w * w + h * h).sqrt() / 2.0;
    let lambda = corner / p.rings.clamp(2, 60) as f32;
    let amp = p.height.min(100) as f32 / 100.0;
    let reach = corner * (0.15 + 1.1 * p.spread.min(100) as f32 / 100.0);
    let shine = p.shine.min(100) as f32 / 100.0;
    let k = std::f32::consts::TAU / lambda;
    // Seen at a slant, the rings are ellipses, flatter with Tilt.
    let flat = 1.0 - 0.75 * p.tilt.min(100) as f32 / 100.0;
    for y in 0..area.h {
        for x in 0..area.w {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let ey = dy / flat;
            let r = (dx * dx + ey * ey).sqrt().max(1e-3);
            // Across the ring (the gradient of r), in the picture's plane.
            let (gx, gy) = (dx / r, ey / (r * flat));
            let gl = (gx * gx + gy * gy).sqrt().max(1e-6);
            let (ux, uy) = (gx / gl, gy / gl);
            // Calm at the middle, rising over a wavelength, fading outward.
            let rise = (r / lambda).min(1.0);
            let rise = rise * rise * (3.0 - 2.0 * rise);
            let env = rise * (-r / reach).exp();
            // The slope of amp·sin(k r)·env, in units of the wave's steepest.
            let slope = amp * env * (k * r).cos();
            // Moved along the radius by the slope.
            let shift = slope * lambda * 0.55;
            let c = sample(&area, x as f32 + ux * shift, y as f32 + uy * shift);
            // Slopes facing up (the light) lighter; crests glint.
            let facing = -uy * slope;
            let light = 1.0 + shine * 0.6 * facing;
            let crest = (k * r).sin().max(0.0).powi(6) * env * amp;
            let glint = shine * 55.0 * crest;
            let px: [u8; 3] =
                std::array::from_fn(|j| (c[j] * light + glint).round().clamp(0.0, 255.0) as u8);
            out.set(roi.x + x, roi.y + y, px);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checks() -> Image {
        let mut img = Image::new(200, 160, [0, 0, 0]);
        for y in 0..160 {
            for x in 0..200 {
                let v = if (x / 8 + y / 8) % 2 == 0 { 200 } else { 50 };
                img.set(x, y, [v, v, v]);
            }
        }
        img
    }

    /// Calm at the very middle, rippled around it, and flat water (height
    /// 0) changes nothing.
    #[test]
    fn rings_around_a_calm_middle() {
        let img = checks();
        let out = ripples(&img, img.rect(), &Params::default());
        let calm = |a: [u8; 3], b: [u8; 3]| (0..3).all(|k| a[k].abs_diff(b[k]) <= 2);
        assert!(
            calm(out.get(100, 80), img.get(100, 80)),
            "{:?}",
            out.get(100, 80)
        );
        let moved = (110..190)
            .filter(|&x| out.get(x, 80) != img.get(x, 80))
            .count();
        assert!(moved > 20, "{moved}");
        let flat = ripples(
            &img,
            img.rect(),
            &Params {
                height: 0,
                ..Default::default()
            },
        );
        assert_eq!(flat, img);
        let tiny = Image::new(2, 2, [9, 9, 9]);
        assert_eq!(ripples(&tiny, tiny.rect(), &Params::default()), tiny);
    }

    /// The rings are round: with the light from above, the water is the
    /// same on the left and the right of the middle; without shine, a plain
    /// picture shows nothing.
    #[test]
    fn the_rings_are_round() {
        let img = Image::new(201, 201, [128, 128, 128]);
        let p = Params {
            shine: 0,
            tilt: 0,
            ..Default::default()
        };
        assert_eq!(ripples(&img, img.rect(), &p), img);
        let lit = ripples(&img, img.rect(), &Params { shine: 100, ..p });
        for (x, y) in [(150, 100), (130, 60), (190, 170)] {
            assert_eq!(lit.get(x, y), lit.get(200 - x, y), "({x}, {y})");
        }
        assert_ne!(lit, img);
    }
}
