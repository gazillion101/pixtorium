//! UX-273: Effects › Distort › Rippled glass: the picture seen through
//! hammered, textured glass.
//!
//! The glass is a field of height, rippled at a size of its own and
//! stretched along one direction; it acts as a field of lenses, so the
//! picture is taken from where the slope of the glass points, bent and
//! smeared along the ripples, and the surface catches the light from the
//! upper left: slopes facing it lighter, glints along the crests.

use crate::core::{Image, Rect};
use crate::ops::develop::color::{par_each, par_fill};
use crate::ops::fx::texture_fill::craquelure::{fbm, noise};
use crate::ops::rain::sample;

/// Rippled glass's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// The ripples' size in pixels; 0 takes it from the picture.
    pub size: u32,
    /// How far the glass bends the picture, 0..=100.
    pub strength: u32,
    /// How much the ripples are drawn out along the glass, 0 (round) to
    /// 100 (long streaks running down).
    pub stretch: u32,
    /// How much the surface catches the light, 0..=100.
    pub shine: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            size: 0,
            strength: 50,
            stretch: 30,
            shine: 40,
            seed: 1,
        }
    }
}

/// The ripples' size in pixels for a picture `w` by `h`.
fn ripple_size(p: &Params, w: usize, h: usize) -> f32 {
    if p.size > 0 {
        p.size as f32
    } else {
        (w.max(h) as f32 / 1200.0 * 60.0).max(6.0)
    }
}

/// The glass's height at each pixel of `w` by `h`, about -1..1.
fn glass(w: usize, h: usize, p: &Params) -> Vec<f32> {
    let size = ripple_size(p, w, h);
    let stretch = 1.0 + p.stretch.min(100) as f32 / 100.0 * 4.0;
    let s = p.seed;
    let mut field = vec![0.0f32; w * h];
    par_each(&mut field, |i, slot| {
        let (x, y) = (i % w, i / w);
        {
            let (u, v) = (x as f32 / size, y as f32 / (size * stretch));
            // Warped, so the ripples flow and fold instead of forming a grid.
            let wu = u + 0.9 * noise(u * 0.5 + 3.1, v * 0.5, s ^ 0x51);
            let wv = v + 0.9 * noise(u * 0.5, v * 0.5 + 7.7, s ^ 0x52);
            *slot = fbm(wu, wv, 3, s) + 0.12 * noise(u * 2.7, v * 2.7, s ^ 0x77);
        }
    });
    field
}

/// How far each pixel of the picture is moved, in pixels (x then y): along
/// the slope of the glass, more where it is steeper.
fn displacement(w: usize, h: usize, p: &Params, field: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let size = ripple_size(p, w, h);
    // The slope is about 0.9 of a ripple's size per pixel, so the picture
    // moves by about a fifth of a ripple at full strength.
    let k = 0.4 * p.strength.min(100) as f32 / 100.0 * size * size;
    let at = |x: i64, y: i64| {
        field[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let (mut dx, mut dy) = (vec![0.0f32; w * h], vec![0.0f32; w * h]);
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i64, y as i64);
            let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5;
            let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5;
            dx[y * w + x] = gx * k;
            dy[y * w + x] = gy * k;
        }
    }
    (dx, dy)
}

/// Rippled glass over `roi` of `src`; pixels outside it are unchanged.
pub fn rippled_glass(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w < 2 || roi.h < 2 || (p.strength == 0 && p.shine == 0) {
        return out;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w, area.h);
    let field = glass(w, h, p);
    let (dx, dy) = displacement(w, h, p, &field);
    let size = ripple_size(p, w, h);
    let shine = p.shine.min(100) as f32 / 100.0;
    // The light, from the upper left and toward the viewer, and the
    // half-way vector for the glint.
    let light = [-0.5f32, -0.6, 0.62];
    let ln = (light[0] * light[0] + light[1] * light[1] + light[2] * light[2]).sqrt();
    let light = light.map(|v| v / ln);
    let half = {
        let v = [light[0], light[1], light[2] + 1.0];
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|c| c / n)
    };
    let at = |x: i64, y: i64| {
        field[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    par_fill(&mut out, roi, |x, y| {
        {
            let i = y * w + x;
            let mut c = sample(&area, x as f32 + dx[i], y as f32 + dy[i]);
            if shine > 0.0 {
                // The surface's slope, whatever the strength of the bending.
                let (xi, yi) = (x as i64, y as i64);
                let sx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5 * size * 0.8;
                let sy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5 * size * 0.8;
                let n = (sx * sx + sy * sy + 1.0).sqrt();
                let nrm = [-sx / n, -sy / n, 1.0 / n];
                let facing = nrm[0] * light[0] + nrm[1] * light[1] + nrm[2] * light[2];
                let glint = (nrm[0] * half[0] + nrm[1] * half[1] + nrm[2] * half[2])
                    .max(0.0)
                    .powf(48.0);
                // Slopes toward the light lighter, away darker, and white
                // glints along the crests.
                let tone = 1.0 + 0.45 * shine * (facing - light[2]);
                for v in c.iter_mut() {
                    *v = *v * tone + 255.0 * 0.6 * shine * glint;
                }
            }
            Some(c.map(|v| v.round().clamp(0.0, 255.0) as u8))
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Image {
        let mut img = Image::new(240, 160, [40, 50, 90]);
        for y in 0..160 {
            for x in 0..240 {
                if (x / 20 + y / 20) % 2 == 0 {
                    img.set(x, y, [220, 190, 120]);
                }
            }
        }
        img
    }

    /// No bending and no shine leave the picture as it was; the same seed
    /// gives the same glass, another seed another; a tiny picture is left
    /// alone.
    #[test]
    fn rippled_glass_changes_the_picture_reproducibly() {
        let img = picture();
        let none = Params {
            strength: 0,
            shine: 0,
            ..Default::default()
        };
        assert_eq!(rippled_glass(&img, img.rect(), &none), img);
        let a = rippled_glass(&img, img.rect(), &Params::default());
        assert_ne!(a, img);
        assert_eq!(a, rippled_glass(&img, img.rect(), &Params::default()));
        let b = rippled_glass(
            &img,
            img.rect(),
            &Params {
                seed: 2,
                ..Default::default()
            },
        );
        assert_ne!(a, b);
        let tiny = Image::new(1, 1, [5, 5, 5]);
        assert_eq!(rippled_glass(&tiny, tiny.rect(), &Params::default()), tiny);
    }

    /// Strength sets how far the picture moves.
    #[test]
    fn strength_sets_how_far_the_picture_is_bent() {
        let (w, h) = (240usize, 160usize);
        let mean = |strength: u32| {
            let p = Params {
                strength,
                ..Default::default()
            };
            let (dx, dy) = displacement(w, h, &p, &glass(w, h, &p));
            dx.iter()
                .zip(&dy)
                .map(|(a, b)| (a * a + b * b).sqrt())
                .sum::<f32>()
                / (w * h) as f32
        };
        assert_eq!(mean(0), 0.0);
        assert!(mean(100) > 1.8 * mean(50), "{} {}", mean(100), mean(50));
        assert!(mean(50) > 1.0, "visible: {}", mean(50));
    }

    /// Stretch draws the ripples out along the glass: with long streaks the
    /// picture moves sideways much more than up and down, round ripples move
    /// it about equally.
    #[test]
    fn stretch_makes_the_ripples_run_down_the_glass() {
        let (w, h) = (300usize, 300usize);
        let ratio = |stretch: u32| {
            let p = Params {
                stretch,
                size: 20,
                ..Default::default()
            };
            let (dx, dy) = displacement(w, h, &p, &glass(w, h, &p));
            let m = |v: &[f32]| v.iter().map(|a| a.abs()).sum::<f32>() / v.len() as f32;
            m(&dx) / m(&dy)
        };
        assert!((0.6..1.7).contains(&ratio(0)), "round: {}", ratio(0));
        assert!(ratio(100) > 2.5 * ratio(0), "streaks: {}", ratio(100));
    }

    /// Shine brings glints: on a dark picture the brightest pixel is
    /// brighter with it.
    #[test]
    fn shine_adds_glints() {
        let img = Image::new(240, 160, [30, 30, 30]);
        let brightest = |shine: u32| {
            let p = Params {
                shine,
                strength: 0,
                ..Default::default()
            };
            let out = rippled_glass(&img, img.rect(), &p);
            (0..160)
                .flat_map(|y| (0..240).map(move |x| (x, y)))
                .map(|(x, y)| out.get(x, y)[0])
                .max()
                .unwrap()
        };
        assert!(brightest(100) > brightest(0) + 60);
    }

    /// Random sizes, settings and selections stay inside the picture and
    /// do not panic; pixels outside the selection are unchanged.
    #[test]
    fn random_settings_and_selections_behave() {
        let mut s = 7u32;
        let mut next = |n: u32| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s % n
        };
        for _ in 0..24 {
            let (w, h) = (2 + next(120) as usize, 2 + next(90) as usize);
            let mut img = Image::new(w, h, [10, 20, 30]);
            for y in 0..h {
                for x in 0..w {
                    img.set(x, y, [(x * 7 % 256) as u8, (y * 9 % 256) as u8, 100]);
                }
            }
            let roi = Rect {
                x: next(w as u32) as usize,
                y: next(h as u32) as usize,
                w: next(w as u32 + 5) as usize,
                h: next(h as u32 + 5) as usize,
            };
            let p = Params {
                size: next(80),
                strength: next(101),
                stretch: next(101),
                shine: next(101),
                seed: next(1000),
            };
            let out = rippled_glass(&img, roi, &p);
            assert_eq!((out.w, out.h), (w, h));
            let r = crate::ops::fx::painterly::brush::intersect(roi, img.rect());
            for y in 0..h {
                for x in 0..w {
                    let inside = x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
                    if !inside {
                        assert_eq!(out.get(x, y), img.get(x, y), "outside the selection");
                    }
                }
            }
        }
    }

    /// Writes the effect on the sample photo into `$GLASS_OUT` to look at
    /// (`cargo test render_samples -- --ignored`).
    #[test]
    #[ignore]
    fn render_samples() {
        let Ok(dir) = std::env::var("GLASS_OUT") else {
            return;
        };
        let img = crate::formats::load_bytes(
            include_bytes!("../../assets/sample.jpg"),
            Some(crate::formats::Format::Jpeg),
        )
        .unwrap();
        for (name, p) in [
            ("default", Params::default()),
            (
                "streaks",
                Params {
                    stretch: 90,
                    strength: 70,
                    ..Default::default()
                },
            ),
            (
                "hammered",
                Params {
                    stretch: 0,
                    strength: 60,
                    shine: 70,
                    ..Default::default()
                },
            ),
        ] {
            let out = rippled_glass(&img, img.rect(), &p);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
    }
}
