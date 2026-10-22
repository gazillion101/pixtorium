//! UX-239: Effects › Explosions and collapses › Black hole: the picture
//! bent around a black hole, as gravitational lensing bends light.
//!
//! A black disc (the event horizon, Size % of the area's shorter side) sits
//! at the area's middle. Around it each pixel shows the picture from where
//! a thin gravitational lens would bring it: at distance θ from the middle
//! the source lies at β = θ − θE²/θ along the same ray, with the Einstein
//! radius θE growing with Pull. Inside θE the source lies on the other side
//! of the middle, so the picture appears turned over in a ring that hugs the
//! horizon, and far out it is barely moved. Swirl turns the picture around
//! the hole, more the closer it is (as space is dragged round a spinning
//! hole). Glow is the bright warm ring of light just outside the horizon;
//! the picture darkens into the horizon over a soft edge.

use crate::core::{Image, Rect};

/// Black hole's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// The horizon's radius, % of the area's shorter side, 1..=100.
    pub size: u32,
    /// How strongly it bends the picture, 0..=100.
    pub pull: u32,
    /// How much it turns the picture around itself, 0..=100.
    pub swirl: u32,
    /// How bright the ring of light around it is, 0..=100.
    pub glow: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            size: 15,
            pull: 60,
            swirl: 50,
            glow: 40,
        }
    }
}

/// The picture at (x, y), bilinear; outside it, reflected back in.
fn sample(img: &Image, x: f32, y: f32) -> [f32; 3] {
    let reflect = |v: f32, n: usize| {
        let n = n as f32 - 1.0;
        if n <= 0.0 {
            return 0.0;
        }
        let m = v.rem_euclid(2.0 * n);
        if m > n { 2.0 * n - m } else { m }
    };
    let (x, y) = (reflect(x, img.w), reflect(y, img.h));
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let p = |x, y| img.get(x, y).map(|v| v as f32);
    let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
    std::array::from_fn(|k| {
        (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
    })
}

/// A black hole over `roi` of `src`; pixels outside it are unchanged.
pub fn black_hole(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w < 3 || roi.h < 3 {
        return out;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w as f32, area.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let rs = (w.min(h) / 2.0 * p.size.clamp(1, 100) as f32 / 100.0).max(1.0);
    let pull = p.pull.min(100) as f32 / 100.0;
    let swirl = p.swirl.min(100) as f32 / 100.0;
    let glow = p.glow.min(100) as f32 / 100.0;
    // The Einstein radius: from just outside the horizon (no pull) to well
    // beyond it.
    let te = rs * (1.05 + 1.6 * pull);
    let edge = (rs * 0.12).max(1.0);
    for y in 0..area.h {
        for x in 0..area.w {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = (dx * dx + dy * dy).sqrt().max(1e-3);
            // Into the horizon: black, over a soft edge.
            let dark = ((d - rs) / edge).clamp(0.0, 1.0);
            if dark <= 0.0 {
                out.set(roi.x + x, roi.y + y, [0, 0, 0]);
                continue;
            }
            let beta = d - te * te / d;
            // Dragged round: more near the hole, fading as 1/d².
            let turn = swirl * 3.0 * (rs / d).powi(2);
            let a = dy.atan2(dx) + turn;
            let (sx, sy) = (cx + beta * a.cos(), cy + beta * a.sin());
            let c = sample(&area, sx, sy);
            // The ring of light just outside the horizon, warm.
            let ring = glow * 0.9 * (-((d - rs * 1.3) / (rs * 0.28)).powi(2)).exp();
            let warm = [255.0, 200.0, 140.0];
            let px: [u8; 3] = std::array::from_fn(|k| {
                let v = c[k] * dark * (1.0 - 0.5 * ring) + warm[k] * ring;
                v.round().clamp(0.0, 255.0) as u8
            });
            out.set(roi.x + x, roi.y + y, px);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes() -> Image {
        let mut img = Image::new(200, 160, [0, 0, 0]);
        for y in 0..160 {
            for x in 0..200 {
                let v = if (x / 10 + y / 10) % 2 == 0 { 220 } else { 40 };
                img.set(x, y, [v, v / 2 + 60, 255 - v]);
            }
        }
        img
    }

    /// The middle is black, the far corners barely change, and the picture
    /// near the hole is bent.
    #[test]
    fn a_black_middle_and_a_bent_picture_around_it() {
        let img = stripes();
        let out = black_hole(
            &img,
            img.rect(),
            &Params {
                glow: 0,
                ..Default::default()
            },
        );
        assert_eq!(out.get(100, 80), [0, 0, 0]);
        let near = (60..140)
            .filter(|&x| out.get(x, 50) != img.get(x, 50))
            .count();
        assert!(near > 40, "{near}");
        let d = |a: [u8; 3], b: [u8; 3]| (0..3).map(|k| a[k].abs_diff(b[k]) as u32).sum::<u32>();
        assert!(
            d(out.get(1, 1), img.get(1, 1)) < 200,
            "{:?} {:?}",
            out.get(1, 1),
            img.get(1, 1)
        );
    }

    #[test]
    fn the_glow_brightens_the_ring_and_tiny_areas_are_left() {
        let img = Image::new(200, 160, [30, 30, 30]);
        let lit = black_hole(
            &img,
            img.rect(),
            &Params {
                glow: 100,
                ..Default::default()
            },
        );
        let rs = 80.0 * 0.15;
        let ring = lit.get((100.0 + rs * 1.35) as usize, 80);
        assert!(ring[0] > 120 && ring[0] >= ring[2], "{ring:?}");
        let tiny = Image::new(2, 2, [9, 9, 9]);
        assert_eq!(black_hole(&tiny, tiny.rect(), &Params::default()), tiny);
    }
}
