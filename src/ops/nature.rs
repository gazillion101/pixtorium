//! UX-320: Edit › Fill › Nature: natural surfaces made from nothing, seen
//! from above, in their own colors: Mountains (a relief map).
//!
//! Every surface is a pure function of its settings, its seed and the
//! picture's size: features are sized from the picture's short side, so a
//! phone photo and a scan get the same look.

use crate::core::{Image, Rect};
use crate::ops::develop::color::{par_each, par_fill};
use crate::ops::fx::texture_fill::craquelure::noise;

/// The colors a relief is painted in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Palette {
    Natural,
    Desert,
    /// The tints of a printed relief map.
    Map,
}

/// Mountains' settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mountains {
    /// How large the ranges are, 1..=100.
    pub size: u32,
    /// How broken the ridges are, 0..=100.
    pub roughness: u32,
    /// How much of the land is above the snow line, 0..=100 (0: none).
    pub snow: u32,
    /// How much of the land is under water, 0..=100 (0: none).
    pub sea: u32,
    /// How strong the hill shading is, 0..=100.
    pub relief: u32,
    pub palette: Palette,
    pub seed: u32,
}

impl Default for Mountains {
    fn default() -> Self {
        Mountains {
            size: 40,
            roughness: 50,
            snow: 25,
            sea: 0,
            relief: 50,
            palette: Palette::Natural,
            seed: 1,
        }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

/// A color along stops `(position, color)`, positions rising.
fn ramp(stops: &[(f32, [f32; 3])], t: f32) -> [f32; 3] {
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            return mix(ca, cb, (t - a) / (b - a).max(1e-6));
        }
    }
    stops[stops.len() - 1].1
}

/// Ridged noise: sharp crests where the noise crosses zero, each octave
/// stronger where the coarser ones already rose (so ridges branch from
/// ridges, as mountain ranges do). 0..1.
fn ridged(x: f32, y: f32, octaves: u32, gain: f32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut f, mut weight, mut norm) = (0f32, 1f32, 1f32, 1f32, 0f32);
    for o in 0..octaves {
        let n = noise(x * f, y * f, seed.wrapping_add(o * 131));
        let r = (1.0 - (n * 1.4).abs()).max(0.0);
        let r = r * r * weight;
        sum += r * amp;
        norm += amp;
        weight = (r * 2.0).clamp(0.0, 1.0);
        amp *= gain;
        f *= 2.0;
    }
    sum / norm.max(1e-6)
}

/// The value below which `share` (0..1) of `v` lies.
fn percentile(v: &[f32], share: f32) -> f32 {
    let mut s: Vec<f32> = v
        .iter()
        .step_by((v.len() / 40_000).max(1))
        .copied()
        .collect();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * share.clamp(0.0, 1.0)).round() as usize]
}

/// Fills `roi` with mountains seen from above, as a shaded relief map.
pub fn mountains(src: &Image, roi: Rect, p: &Mountains) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.w == 0 || roi.h == 0 {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    let short = src.w.min(src.h).max(1) as f32;
    // The ranges' size in pixels, and as many octaves as show.
    let scale = short * (0.04 + 0.6 * p.size.clamp(1, 100) as f32 / 100.0);
    let octaves = ((scale / 1.5).log2().ceil() as u32).clamp(3, 10);
    let rough = p.roughness.min(100) as f32 / 100.0;
    let gain = 0.3 + 0.24 * rough;
    let s = p.seed;
    let mut height = vec![0f32; w * h];
    par_each(&mut height, |i, v| {
        let (x, y) = ((roi.x + i % w) as f32, (roi.y + i / w) as f32);
        let (u, t) = (x / scale, y / scale);
        // Bent coordinates, so ranges curve rather than run straight.
        let bend = 0.35 + 0.3 * rough;
        let wu = u + bend * noise(u * 0.6, t * 0.6, s ^ 0x51);
        let wt = t + bend * noise(u * 0.6 + 7.3, t * 0.6, s ^ 0x52);
        // The mountains' masses: smooth, rounded, peaked at their tops.
        let mass = 0.5
            + 0.55 * noise(wu, wt, s ^ 0x53)
            + 0.28 * noise(wu * 2.1, wt * 2.1, s ^ 0x54)
            + 0.12 * noise(wu * 4.3, wt * 4.3, s ^ 0x55);
        let mass = mass.clamp(0.0, 1.2).powf(1.6);
        // Ridges and gullies on them, sharper the higher the ground.
        let detail = ridged(
            wu * 2.0,
            wt * 2.0,
            octaves.saturating_sub(1).max(2),
            gain,
            s,
        );
        *v = mass * (0.62 + (0.3 + 0.6 * rough) * detail * (0.35 + mass));
    });
    // Heights from 0 to 1 over this picture, so Sea and Snow are shares of
    // the land.
    // (the full range: clipping would leave flat patches at the lowest and
    // highest ground).
    let (lo, hi) = height
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    par_each(&mut height, |_, v| {
        *v = ((*v - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0)
    });
    let sea = p.sea.min(100) as f32 / 100.0;
    let sea_level = if sea > 0.0 {
        percentile(&height, sea)
    } else {
        -1.0
    };
    let snow = p.snow.min(100) as f32 / 100.0;
    let snow_line = if snow > 0.0 {
        percentile(&height, 1.0 - snow)
    } else {
        2.0
    };
    let relief = p.relief.min(100) as f32 / 100.0;
    // Light from the upper left, well above the horizon.
    let light = {
        let (lx, ly, lz) = (-0.6f32, -0.6f32, 0.53f32);
        let n = (lx * lx + ly * ly + lz * lz).sqrt();
        (lx / n, ly / n, lz / n)
    };
    let (land, water, sand, rock, ice): (
        Vec<(f32, [f32; 3])>,
        [[f32; 3]; 2],
        [f32; 3],
        [f32; 3],
        [f32; 3],
    ) = match p.palette {
        Palette::Natural => (
            vec![
                (0.0, [72.0, 108.0, 50.0]),
                (0.35, [108.0, 120.0, 62.0]),
                (0.62, [128.0, 104.0, 74.0]),
                (0.85, [132.0, 126.0, 120.0]),
            ],
            [[84.0, 178.0, 186.0], [16.0, 48.0, 98.0]],
            [204.0, 192.0, 146.0],
            [118.0, 112.0, 106.0],
            [246.0, 248.0, 252.0],
        ),
        Palette::Desert => (
            vec![
                (0.0, [214.0, 178.0, 120.0]),
                (0.4, [198.0, 140.0, 86.0]),
                (0.7, [160.0, 98.0, 66.0]),
                (0.9, [128.0, 84.0, 66.0]),
            ],
            [[90.0, 170.0, 170.0], [24.0, 70.0, 100.0]],
            [226.0, 206.0, 160.0],
            [140.0, 92.0, 70.0],
            [244.0, 240.0, 236.0],
        ),
        Palette::Map => (
            vec![
                (0.0, [112.0, 168.0, 96.0]),
                (0.3, [196.0, 210.0, 130.0]),
                (0.55, [226.0, 200.0, 130.0]),
                (0.8, [196.0, 146.0, 96.0]),
                (1.0, [160.0, 112.0, 84.0]),
            ],
            [[170.0, 214.0, 236.0], [96.0, 156.0, 212.0]],
            [226.0, 220.0, 170.0],
            [170.0, 128.0, 100.0],
            [250.0, 250.0, 250.0],
        ),
    };
    let at = |x: isize, y: isize| {
        height[(y.clamp(0, h as isize - 1) as usize) * w + x.clamp(0, w as isize - 1) as usize]
    };
    par_fill(&mut out, roi, |x, y| {
        let (xi, yi) = (x as isize, y as isize);
        let v = at(xi, yi);
        // The slope, in heights per range: about 1 on a mountainside.
        let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5 * scale * 0.5;
        let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5 * scale * 0.5;
        let slope = (gx * gx + gy * gy).sqrt();
        let color = if v < sea_level {
            // Under water: lighter in the shallows.
            let depth = ((sea_level - v) / sea_level.max(1e-3) * 3.0).clamp(0.0, 1.0);
            mix(water[0], water[1], depth.sqrt())
        } else {
            let t =
                ((v - sea_level.max(0.0)) / (1.0 - sea_level.max(0.0)).max(1e-3)).clamp(0.0, 1.0);
            let mut c = ramp(&land, t);
            // Bare rock where it is steep.
            c = mix(c, rock, smooth(0.7, 1.6, slope) * 0.8);
            // A beach just above the water.
            if sea_level > 0.0 {
                c = mix(sand, c, smooth(0.0, 0.025, v - sea_level));
            }
            // Snow above the line, ragged at its edge, and none on the
            // steepest faces, where the rock shows.
            let (fx, fy) = ((roi.x + x) as f32, (roi.y + y) as f32);
            let ragged = 0.05 * noise(fx / (scale * 0.08), fy / (scale * 0.08), s ^ 0x5e);
            let lying =
                smooth(snow_line, snow_line + 0.05, v + ragged) * (1.0 - smooth(0.7, 1.5, slope));
            c = mix(c, ice, lying);
            // Hill shading: lit from the upper left; flat ground as it is.
            let n = {
                let l = (gx * gx + gy * gy + 1.0).sqrt();
                (-gx / l, -gy / l, 1.0 / l)
            };
            let lit = (n.0 * light.0 + n.1 * light.1 + n.2 * light.2) / light.2;
            let f = 1.0 + (lit.clamp(0.35, 1.6) - 1.0) * relief;
            c.map(|k| k * f)
        };
        Some(color.map(|k| k.round().clamp(0.0, 255.0) as u8))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas() -> Image {
        Image::new(240, 160, [128, 128, 128])
    }

    fn share(img: &Image, f: impl Fn([u8; 3]) -> bool) -> f32 {
        img.px.iter().filter(|&&q| f(q)).count() as f32 / img.px.len() as f32
    }

    /// The same settings give the same mountains; another seed others.
    #[test]
    fn mountains_follow_their_seed() {
        let img = canvas();
        let a = mountains(&img, img.rect(), &Mountains::default());
        assert_eq!(a, mountains(&img, img.rect(), &Mountains::default()));
        let b = mountains(
            &img,
            img.rect(),
            &Mountains {
                seed: 7,
                ..Default::default()
            },
        );
        assert_ne!(a, b);
        assert_ne!(a, img);
    }

    /// Snow covers about the share asked for; none when it is 0.
    #[test]
    fn snow_covers_its_share() {
        let img = canvas();
        let white = |q: [u8; 3]| q.iter().all(|&v| v > 200);
        let none = mountains(
            &img,
            img.rect(),
            &Mountains {
                snow: 0,
                relief: 0,
                ..Default::default()
            },
        );
        assert!(share(&none, white) < 0.01);
        let lots = mountains(
            &img,
            img.rect(),
            &Mountains {
                snow: 40,
                relief: 0,
                ..Default::default()
            },
        );
        let s = share(&lots, white);
        assert!((0.15..0.45).contains(&s), "{s}");
    }

    /// Sea covers about the share asked for, in blue.
    #[test]
    fn the_sea_covers_its_share() {
        let img = canvas();
        let blue = |q: [u8; 3]| q[2] as i32 > q[0] as i32 + 30;
        let dry = mountains(&img, img.rect(), &Mountains::default());
        assert!(share(&dry, blue) < 0.02, "{}", share(&dry, blue));
        let wet = mountains(
            &img,
            img.rect(),
            &Mountains {
                sea: 50,
                snow: 0,
                ..Default::default()
            },
        );
        let s = share(&wet, blue);
        assert!((0.38..0.6).contains(&s), "{s}");
    }

    /// Each palette paints differently.
    #[test]
    fn palettes_differ() {
        let img = canvas();
        let run = |palette| {
            mountains(
                &img,
                img.rect(),
                &Mountains {
                    palette,
                    ..Default::default()
                },
            )
        };
        let (n, d, m) = (
            run(Palette::Natural),
            run(Palette::Desert),
            run(Palette::Map),
        );
        assert!(n != d && d != m && n != m);
        // The desert is warmer than the natural green land.
        let warm = |img: &Image| {
            img.px
                .iter()
                .map(|q| q[0] as f32 - q[2] as f32)
                .sum::<f32>()
                / img.px.len() as f32
        };
        assert!(warm(&d) > warm(&n));
    }

    /// Relief shading lights slopes facing the upper left: with relief the
    /// picture has more contrast than without.
    #[test]
    fn relief_shades_the_slopes() {
        let img = canvas();
        let spread = |relief| {
            let m = mountains(
                &img,
                img.rect(),
                &Mountains {
                    relief,
                    snow: 0,
                    ..Default::default()
                },
            );
            let l: Vec<f32> =
                m.px.iter()
                    .map(|q| q.iter().map(|&v| v as f32).sum())
                    .collect();
            let mean = l.iter().sum::<f32>() / l.len() as f32;
            l.iter().map(|v| (v - mean).abs()).sum::<f32>() / l.len() as f32
        };
        assert!(spread(100) > spread(0) * 1.2);
    }

    /// Only the area is filled; tiny pictures are fine.
    #[test]
    fn only_the_area_is_filled() {
        let img = canvas();
        let roi = Rect {
            x: 30,
            y: 20,
            w: 100,
            h: 60,
        };
        let out = mountains(&img, roi, &Mountains::default());
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(out.get(x, y), img.get(x, y));
                }
            }
        }
        for (w, h) in [(1, 1), (2, 3), (7, 1)] {
            let img = Image::new(w, h, [0; 3]);
            let _ = mountains(&img, img.rect(), &Mountains::default());
        }
    }

    #[test]
    #[ignore]
    fn render_samples() {
        let Ok(dir) = std::env::var("NATURE_OUT") else {
            return;
        };
        let img = Image::new(1200, 800, [0; 3]);
        for (name, p) in [
            ("mountains", Mountains::default()),
            (
                "islands",
                Mountains {
                    sea: 45,
                    snow: 10,
                    ..Default::default()
                },
            ),
            (
                "desert",
                Mountains {
                    palette: Palette::Desert,
                    snow: 0,
                    ..Default::default()
                },
            ),
            (
                "map",
                Mountains {
                    palette: Palette::Map,
                    sea: 25,
                    ..Default::default()
                },
            ),
        ] {
            let out = mountains(&img, img.rect(), &p);
            let bytes = crate::formats::encode(&out, crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
    }
}
