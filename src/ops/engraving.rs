//! UX-322: Effects › Paint & ink › Engrave: the picture as a line engraving,
//! as on a banknote or an old book plate.
//!
//! Parallel lines run across the picture at an angle, bending with its
//! tones as a burin follows a form; each line swells where the picture is
//! dark and thins to nothing where it is light, so the tone is made by the
//! lines alone. In the darks a second set crosses the first. The lines are
//! printed in an ink on paper.

use crate::core::{Image, Rect};
use crate::ops::develop::color::{par_each, par_fill};

/// The ink and paper of an engraving.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    Black,
    Sepia,
    /// The green of a banknote.
    Green,
    /// The blue of a security print.
    Blue,
}

/// Engrave's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Engraving {
    /// How far apart the lines are, 1..=100.
    pub spacing: u32,
    /// The lines' direction, degrees.
    pub angle: i32,
    /// How much the lines bend with the picture's tones, 0..=100.
    pub bend: u32,
    /// How much cross-hatching there is in the darks, 0..=100.
    pub hatching: u32,
    /// Lightens the picture before it is engraved, 0..=255.
    pub lightness: u32,
    pub ink: Ink,
}

impl Default for Engraving {
    fn default() -> Self {
        Engraving {
            spacing: 25,
            angle: 30,
            bend: 50,
            hatching: 50,
            lightness: 10,
            ink: Ink::Black,
        }
    }
}

/// Engraves `roi` of `src`; pixels outside it are unchanged.
pub fn engrave(src: &Image, roi: Rect, p: &Engraving) -> Image {
    use crate::ops::develop::guided::box_mean;
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w == 0 || roi.h == 0 {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    let short = src.w.min(src.h).max(1) as f32;
    // The distance between lines, in pixels: never under 3, so a line and
    // its gap both show.
    let gap = (short * (0.004 + 0.03 * p.spacing.clamp(1, 100) as f32 / 100.0)).max(3.0);
    let lift = p.lightness.min(255) as f32 / 255.0;
    // The picture's tone, 0 dark to 1 light, a little smoothed so the lines
    // do not shiver on noise.
    let mut tone = vec![0f32; w * h];
    par_each(&mut tone, |i, t| {
        let q = src.get(roi.x + i % w, roi.y + i / w);
        let l = (0.299 * q[0] as f32 + 0.587 * q[1] as f32 + 0.114 * q[2] as f32) / 255.0;
        *t = (l + lift * (1.0 - l)).clamp(0.0, 1.0);
    });
    let tone = box_mean(&tone, w, h, ((gap * 0.25) as usize).max(1));
    // The broad shapes the lines bend around.
    let broad = box_mean(&tone, w, h, ((gap * 4.0) as usize).max(2));
    let bend = p.bend.min(100) as f32 / 100.0 * 1.6;
    let hatch = p.hatching.min(100) as f32 / 100.0;
    let a = (p.angle as f32).to_radians();
    let (ca, sa) = (a.cos(), a.sin());
    // The crossing set, at 60 degrees to the first.
    let b = a + std::f32::consts::FRAC_PI_3;
    let (cb, sb) = (b.cos(), b.sin());
    let (ink, paper): ([f32; 3], [f32; 3]) = match p.ink {
        Ink::Black => ([20.0, 20.0, 24.0], [250.0, 248.0, 242.0]),
        Ink::Sepia => ([74.0, 44.0, 24.0], [244.0, 232.0, 210.0]),
        Ink::Green => ([34.0, 76.0, 56.0], [236.0, 240.0, 226.0]),
        Ink::Blue => ([30.0, 46.0, 108.0], [240.0, 242.0, 246.0]),
    };
    // How much of a line's width is ink at `t` across it (0 at its middle,
    // 0.5 between lines), for a line `width` (0..1 of the gap) wide, with
    // soft edges a pixel wide.
    let cover = |t: f32, width: f32| -> f32 {
        let d = (t - t.floor() - 0.5).abs() * 2.0; // 0 at the gap's middle, 1 at the line's middle
        let line = 1.0 - d; // 0 at the line's middle
        ((width * 0.5 - line * 0.5) * gap + 0.5).clamp(0.0, 1.0)
    };
    par_fill(&mut out, roi, |x, y| {
        let i = y * w + x;
        let (fx, fy) = (x as f32, y as f32);
        let t = tone[i];
        let shape = broad[i];
        // Across the lines, bent by the broad tone.
        let u = (fx * -sa + fy * ca) / gap + bend * (shape - 0.5) * 2.0;
        // Never quite solid: the lines show even in the deepest dark.
        let width = ((1.0 - t).powf(1.15) * 0.88).clamp(0.0, 1.0);
        let mut c = cover(u, width);
        // Cross-hatching where it is darker than mid-tone.
        if hatch > 0.0 && t < 0.4 {
            let v = (fx * -sb + fy * cb) / gap - bend * (shape - 0.5) * 1.5;
            let dark = ((0.4 - t) / 0.4).clamp(0.0, 1.0);
            c = c.max(cover(v, (dark * hatch * 0.8).min(0.8)));
        }
        Some(std::array::from_fn(|k| {
            (paper[k] + (ink[k] - paper[k]) * c)
                .round()
                .clamp(0.0, 255.0) as u8
        }))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ramp from black on the left to white on the right.
    fn ramp() -> Image {
        let mut img = Image::new(300, 120, [0; 3]);
        for y in 0..120 {
            for x in 0..300 {
                let v = (x * 255 / 299) as u8;
                img.set(x, y, [v, v, v]);
            }
        }
        img
    }

    fn inked(img: &Image, x0: usize, x1: usize) -> f32 {
        let mut n = 0;
        for y in 0..img.h {
            for x in x0..x1 {
                n += (img.get(x, y)[0] < 128) as usize;
            }
        }
        n as f32 / ((x1 - x0) * img.h) as f32
    }

    /// The tone is made by the lines: the dark end is mostly ink, the light
    /// end mostly paper, and the middle in between.
    #[test]
    fn darker_means_more_ink() {
        let out = engrave(&ramp(), ramp().rect(), &Engraving::default());
        let (dark, mid, light) = (
            inked(&out, 0, 40),
            inked(&out, 130, 170),
            inked(&out, 260, 300),
        );
        assert!(dark > mid && mid > light, "{dark} {mid} {light}");
        assert!(dark > 0.6 && light < 0.08, "{dark} {light}");
    }

    /// The picture is ink on paper: two colors and what lies between.
    #[test]
    fn it_is_ink_on_paper() {
        let out = engrave(
            &ramp(),
            ramp().rect(),
            &Engraving {
                ink: Ink::Sepia,
                ..Default::default()
            },
        );
        for q in &out.px {
            // Between the sepia ink and its paper: red above blue.
            assert!(q[0] >= q[2], "{q:?}");
        }
    }

    /// Without cross-hatching the darks have only one set of lines, so less
    /// ink than with it.
    #[test]
    fn hatching_adds_ink_in_the_darks() {
        let img = Image::new(200, 100, [40, 40, 40]);
        let with = engrave(&img, img.rect(), &Engraving::default());
        let without = engrave(
            &img,
            img.rect(),
            &Engraving {
                hatching: 0,
                ..Default::default()
            },
        );
        assert!(inked(&with, 0, 200) > inked(&without, 0, 200));
    }

    /// Lightness lightens the engraving: less ink.
    #[test]
    fn lightness_lightens() {
        let img = ramp();
        let plain = engrave(&img, img.rect(), &Engraving::default());
        let light = engrave(
            &img,
            img.rect(),
            &Engraving {
                lightness: 120,
                ..Default::default()
            },
        );
        assert!(inked(&light, 0, 300) < inked(&plain, 0, 300));
    }

    /// Only the area changes; tiny pictures are fine.
    #[test]
    fn only_the_area_changes() {
        let img = ramp();
        let roi = Rect {
            x: 50,
            y: 20,
            w: 100,
            h: 60,
        };
        let out = engrave(&img, roi, &Engraving::default());
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(out.get(x, y), img.get(x, y));
                }
            }
        }
        for (w, h) in [(1, 1), (2, 7)] {
            let img = Image::new(w, h, [90, 90, 90]);
            let _ = engrave(&img, img.rect(), &Engraving::default());
        }
    }

    #[test]
    #[ignore]
    fn render_samples() {
        let Ok(dir) = std::env::var("ENGRAVE_OUT") else {
            return;
        };
        let img = crate::formats::load_bytes(
            include_bytes!("../../assets/sample.jpg"),
            Some(crate::formats::Format::Jpeg),
        )
        .unwrap();
        for (name, p) in [
            ("engrave", Engraving::default()),
            (
                "engrave_green",
                Engraving {
                    ink: Ink::Green,
                    spacing: 15,
                    ..Default::default()
                },
            ),
            (
                "engrave_sepia",
                Engraving {
                    ink: Ink::Sepia,
                    bend: 90,
                    ..Default::default()
                },
            ),
        ] {
            let out = engrave(&img, img.rect(), &p);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
    }
}
