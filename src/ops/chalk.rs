//! UX-267, UX-268: Effects › Artistic › Pastel and Crayons: the picture
//! drawn with soft chalk, or with wax crayons, on textured paper.
//!
//! Both are deterministic: every grain comes from a seeded hash of the
//! pixel's coordinates.
//!
//! - Pastel: strokes that follow the picture's shapes (the picture's
//!   structure tensor gives their direction, a slow noise field where it has
//!   none), made by averaging the colors along each stroke without crossing
//!   the picture's edges (Detail). The chalk is lighter and softer than the
//!   picture; how much of it sticks depends on the pressure along the stroke
//!   and on the paper's tooth (Paper), so the paper shows through in broken
//!   grains, over a soft smudge of the same colors.
//! - Crayons: parallel strokes in one direction (Angle), one flat color
//!   across each stroke's width (Size), in broken lengths with tapering ends;
//!   dark and colorful areas are gone over again at other angles. How much
//!   wax there is follows the picture's ink and Pressure; the paper's tooth
//!   (Paper) breaks it up, and the paper shows between the strokes.
//!
//! Strength mixes the result with the picture.

use crate::core::{Image, Rect};
use crate::ops::fx::texture_fill::craquelure::{fbm, hash, noise, unit};
use crate::ops::oil_paint::{blurred, prepared, rows};

/// Pastel's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PastelParams {
    /// The strokes' width in pixels; 0 takes it from the picture's size.
    pub size: u32,
    /// How much of the picture's detail the chalk keeps, 0..=100.
    pub detail: u32,
    /// How much the paper's tooth shows through the chalk, 0..=100.
    pub paper: u32,
    /// How much of the result replaces the picture, 0..=100.
    pub strength: u32,
    pub seed: u32,
}

impl Default for PastelParams {
    fn default() -> Self {
        PastelParams {
            size: 0,
            detail: 50,
            paper: 50,
            strength: 100,
            seed: 1,
        }
    }
}

/// Crayons' settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrayonParams {
    /// The strokes' width in pixels; 0 takes it from the picture's size.
    pub size: u32,
    /// How long the strokes are, as a number of widths, 1..=100.
    pub length: u32,
    /// How hard the crayon is pressed (how much wax), 0..=100.
    pub pressure: u32,
    /// How much the paper's tooth breaks up the wax, 0..=100.
    pub paper: u32,
    /// The direction of the strokes, degrees from horizontal, -90..=90.
    pub angle: i32,
    /// How much of the result replaces the picture, 0..=100.
    pub strength: u32,
    pub seed: u32,
}

impl Default for CrayonParams {
    fn default() -> Self {
        CrayonParams {
            size: 0,
            length: 40,
            pressure: 60,
            paper: 50,
            angle: 45,
            strength: 100,
            seed: 1,
        }
    }
}

type Rgbf = [f32; 3];

fn luma(q: Rgbf) -> f32 {
    0.3 * q[0] + 0.59 * q[1] + 0.11 * q[2]
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp3(a: Rgbf, b: Rgbf, t: f32) -> Rgbf {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

/// `c` (w × h) at (x, y), bilinear, edges repeated.
fn at(c: &[Rgbf], w: usize, h: usize, x: f32, y: f32) -> Rgbf {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (a, b, cc, d) = (
        c[y0 * w + x0],
        c[y0 * w + x1],
        c[y1 * w + x0],
        c[y1 * w + x1],
    );
    std::array::from_fn(|k| {
        (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (cc[k] * (1.0 - fx) + d[k] * fx) * fy
    })
}

/// A color picture blurred by a Gaussian, channel by channel.
fn blur_color(c: &[Rgbf], w: usize, h: usize, sigma: f32) -> Vec<Rgbf> {
    let ch: Vec<Vec<f32>> = (0..3)
        .map(|k| {
            let v: Vec<f32> = c.iter().map(|q| q[k]).collect();
            blurred(&v, w, h, sigma)
        })
        .collect();
    (0..c.len())
        .map(|i| [ch[0][i], ch[1][i], ch[2][i]])
        .collect()
}

/// Writes `px` (colors 0..1, w × h) into `out` at `roi`, mixing with the
/// picture by `strength`.
fn put(out: &mut Image, roi: Rect, w: usize, px: &[Rgbf], src: &[Rgbf], strength: f32) {
    for (i, (q, o)) in px.iter().zip(src).enumerate() {
        let (x, y) = (roi.x + i % w, roi.y + i / w);
        let v = lerp3(*o, *q, strength);
        out.set(x, y, v.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8));
    }
}

/// The paper's relief at (x, y): a height 0..1 (mean near a half) of a
/// coarse and a fine grain with a few single-pixel pits, as laid paper has,
/// and the light on it, from the upper left, as a brightness around 1.
fn paper_relief(x: f32, y: f32, g: f32, s: u32) -> (f32, f32) {
    let height = |x: f32, y: f32| {
        let a = noise(x / g, y / g, s ^ 0x7101);
        let b = noise(x / (g * 2.6) + 3.7, y / (g * 2.6), s ^ 0x7102);
        let c = noise(x / (g * 0.5) + 8.1, y / (g * 0.5), s ^ 0x7103);
        (0.5 + 0.6 * a + 0.45 * b + 0.4 * c).clamp(0.0, 1.0)
    };
    let h0 = height(x, y);
    let (hx, hy) = (height(x + 0.8, y) - h0, height(x, y + 0.8) - h0);
    // The slope facing the light is bright, the far side dark.
    (h0, 1.0 - (hx * 0.7 + hy * 0.7) * 1.7)
}

/// Soft chalk strokes of `roi` of `src`; pixels outside it are unchanged.
pub fn pastel(src: &Image, roi: Rect, p: &PastelParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, r)) = prepared(src, roi, p.size, 170.0) else {
        return out;
    };
    let detail = p.detail.min(100) as f32 / 100.0;
    let paper = p.paper.min(100) as f32 / 100.0;
    let strength = p.strength.min(100) as f32 / 100.0;
    let s = p.seed;
    let soft = blur_color(&c, w, h, (r * 0.3).max(0.7));
    // Smeared along hatching strokes that lean one way and drift slowly,
    // not across the picture's edges (the colors must be near).
    let sigma_c = 0.05 + 0.25 * (1.0 - detail);
    let half = r * 2.1;
    let ds = (r * 0.45).max(1.0);
    let steps = (half / ds).ceil() as i32;
    let flow = r * 18.0;
    let g = (r * 0.4).max(1.3);
    let paper_color: Rgbf = [0.95, 0.93, 0.88];
    let px: Vec<Rgbf> = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (fx, fy) = (x as f32, y as f32);
                let i = y * w + x;
                let c0 = soft[i];
                let ang = -0.75 + fbm(fx / flow, fy / flow, 2, s ^ 0xd1) * 1.1;
                let (dx, dy) = (ang.cos(), ang.sin());
                let (mut acc, mut wsum) = ([0.0f32; 3], 0.0f32);
                for k in -steps..=steps {
                    let t = k as f32 * ds / half;
                    let q = at(
                        &soft,
                        w,
                        h,
                        fx + dx * k as f32 * ds,
                        fy + dy * k as f32 * ds,
                    );
                    let d2: f32 = (0..3).map(|j| (q[j] - c0[j]).powi(2)).sum();
                    let wt = (-2.0 * t * t).exp() * (-d2 / (2.0 * sigma_c * sigma_c)).exp();
                    for j in 0..3 {
                        acc[j] += q[j] * wt;
                    }
                    wsum += wt;
                }
                let smeared: Rgbf = std::array::from_fn(|j| acc[j] / wsum.max(1e-6));
                // The picture's fine detail, put back by Detail.
                let det = luma(c[i]) - luma(soft[i]);
                let base: Rgbf = std::array::from_fn(|j| smeared[j] + det * (0.5 + detail * 1.5));
                // As chalk: a little lighter and softer.
                let lm = luma(base);
                let chalk: Rgbf = std::array::from_fn(|j| {
                    ((lm + (base[j] - lm) * 1.15) * 0.95 + 0.05).clamp(0.0, 1.0)
                });
                // Pressure drifts along the strokes (noise stretched along
                // them); the chalk sticks to the peaks of the paper.
                let (u, v) = (fx * dx + fy * dy, -fx * dy + fy * dx);
                let press = 0.8
                    + 0.5 * noise(u / (r * 9.0), v / (r * 0.7), s ^ 0x77)
                    + 0.3 * fbm(fx / (r * 5.0), fy / (r * 5.0), 2, s ^ 0xb1);
                let (hgt, light) = paper_relief(fx, fy, g, s);
                let hold = press + paper * 1.25 * (hgt - 0.5);
                let m = smooth(0.42, 0.62, hold);
                let under = lerp3(paper_color, chalk, 0.12);
                let v = lerp3(under, chalk, m);
                // The relief, lit: more of it where the paper is rough.
                let shade = 1.0 + (light - 1.0) * (0.25 + 0.75 * paper) * (1.0 - 0.4 * m);
                v.map(|a| (a * shade).clamp(0.0, 1.0))
            })
            .collect()
    });
    put(&mut out, roi, w, &px, &c, strength);
    out
}

/// One layer of crayon strokes at (x, y): `angle` radians, `width` across,
/// about `len` along. Returns how much wax this layer lays down there, 0..1:
/// whole strokes (some left out, some pressed harder, each in lengths with
/// crisp edges and ragged ends), and the stroke's middle line.
fn crayon_layer(x: f32, y: f32, angle: f32, width: f32, len: f32, fill: f32, s: u32) -> f32 {
    let (ca, sa) = (angle.cos(), angle.sin());
    let u = x * ca + y * sa;
    let v0 = -x * sa + y * ca;
    // A stroke wavers as the hand does.
    let v = v0 + width * 0.7 * noise(u / (width * 12.0), v0 / (width * 40.0), s ^ 0x3c);
    let line = (v / width).floor();
    let f = v / width - line;
    let li = line as i64;
    let off = unit(hash(li, 5, s ^ 0x41)) * 97.0;
    let seg_len = len * (0.6 + 0.8 * unit(hash(li, 9, s ^ 0x42)));
    let q = u / seg_len + off;
    let seg = q.floor();
    let t = q - seg;
    let sr = unit(hash(li * 7919 + seg as i64, 3, s ^ 0x43));
    if sr >= fill {
        return 0.0;
    }
    let press = 0.6 + 0.4 * unit(hash(li * 7919 + seg as i64, 4, s ^ 0x44));
    // Crisp sides, a little rounded; the ends fade out in the tooth.
    let across = smooth(0.0, 0.14, f) * smooth(1.0, 0.86, f);
    let ends = smooth(0.0, 0.12, t) * smooth(1.0, 0.8, t);
    across * ends * press
}

/// Wax crayon strokes of `roi` of `src`; pixels outside it are unchanged.
/// The same colors and the same lit paper as Pastel, but laid down as
/// separate, firm strokes: flat, saturated, with crisp sides and the paper
/// showing between them, gone over at another angle where the picture is
/// dark or colorful.
pub fn crayons(src: &Image, roi: Rect, p: &CrayonParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, r)) = prepared(src, roi, p.size, 200.0) else {
        return out;
    };
    let pressure = p.pressure.min(100) as f32 / 100.0;
    let paper = p.paper.min(100) as f32 / 100.0;
    let strength = p.strength.min(100) as f32 / 100.0;
    let width = (r * 0.5).max(1.8);
    // Strokes of 5 to 20 widths.
    let len = width * (5.0 + p.length.clamp(1, 100) as f32 / 100.0 * 15.0);
    let s = p.seed;
    let colors = blur_color(&c, w, h, (r * 0.3).max(0.7));
    let fine = blur_color(&c, w, h, 0.6);
    let base = (p.angle.clamp(-90, 90) as f32).to_radians();
    let g = (r * 0.36).max(1.2);
    let paper_color: Rgbf = [0.965, 0.95, 0.915];
    let px: Vec<Rgbf> = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (fx, fy) = (x as f32, y as f32);
                let i = y * w + x;
                let col = colors[i];
                // Flat, saturated wax; a little of the picture's detail.
                let det = luma(fine[i]) - luma(col);
                let lm = luma(col) + det * 0.8;
                let sat = 1.3 + 0.5 * pressure;
                let wax: Rgbf = std::array::from_fn(|j| {
                    (lm + (col[j] - luma(col)) * sat).clamp(0.0, 1.0) * 0.97 + 0.02
                });
                let mx = wax[0].max(wax[1]).max(wax[2]);
                let mn = wax[0].min(wax[1]).min(wax[2]);
                let ink = ((1.0 - lm).max((mx - mn) * 1.2)).clamp(0.0, 1.0);
                // How much of the picture is gone over: most of the base,
                // and the dark and colorful parts again and again.
                let fill = 0.6 + 0.3 * pressure + 0.2 * ink;
                let l0 = crayon_layer(fx, fy, base, width, len, fill, s);
                let l1 = crayon_layer(
                    fx,
                    fy,
                    base + 0.7,
                    width,
                    len,
                    ((ink - 0.25) * 1.8).clamp(0.0, 1.0) * (0.4 + pressure),
                    s ^ 0x1111,
                );
                let l2 = crayon_layer(
                    fx,
                    fy,
                    base - 0.6,
                    width * 0.8,
                    len,
                    ((ink - 0.55) * 2.0).clamp(0.0, 1.0) * (0.4 + pressure),
                    s ^ 0x2222,
                );
                let cover = l0.max(l1 * 0.95).max(l2 * 0.9);
                let (hgt, light) = paper_relief(fx, fy, g, s);
                // Wax sticks to the peaks of the paper, in small chunks.
                let hold = cover * (0.85 + 0.5 * pressure) + paper * 1.3 * (hgt - 0.5) - 0.12;
                let m = smooth(0.34, 0.5, hold);
                // Layers laid again are a little darker.
                let dark = 1.0 - 0.08 * (l1 + l2).min(1.0);
                let wax = wax.map(|a| a * dark);
                let under = lerp3(paper_color, wax, 0.4);
                let v = lerp3(under, wax, m);
                let shade = 1.0 + (light - 1.0) * (0.1 + 0.9 * paper) * (1.0 - 0.3 * m);
                v.map(|a| (a * shade).clamp(0.0, 1.0))
            })
            .collect()
    });
    put(&mut out, roi, w, &px, &c, strength);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the effects on the sample photo as PNG crops into
    /// `$CHALK_OUT`, to look at (`cargo test render_samples -- --ignored`).
    #[test]
    #[ignore]
    fn render_samples() {
        let Ok(dir) = std::env::var("CHALK_OUT") else {
            return;
        };
        let img = crate::formats::load_bytes(
            include_bytes!("../../assets/sample.jpg"),
            Some(crate::formats::Format::Jpeg),
        )
        .unwrap();
        let crop = Rect {
            x: 420,
            y: 330,
            w: 520,
            h: 360,
        };
        let save = |name: &str, im: &Image| {
            let bytes =
                crate::formats::encode(&im.crop(crop), crate::formats::Format::Png).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        };
        save("orig_c", &img);
        save(
            "pastel_c",
            &pastel(&img, img.rect(), &PastelParams::default()),
        );
        save(
            "crayons_c",
            &crayons(&img, img.rect(), &CrayonParams::default()),
        );
    }

    /// A blue disc on a light ground.
    fn disc() -> Image {
        let mut img = Image::new(160, 120, [245, 245, 245]);
        for y in 0..120 {
            for x in 0..160 {
                if (x as f32 - 80.0).hypot(y as f32 - 60.0) < 35.0 {
                    img.set(x, y, [40, 80, 170]);
                }
            }
        }
        img
    }

    fn mean(img: &Image) -> f32 {
        img.px
            .iter()
            .map(|q| q.iter().map(|&v| v as f32).sum::<f32>())
            .sum::<f32>()
            / (img.px.len() * 3) as f32
    }

    /// How much neighboring pixels differ: the grain.
    fn grain(img: &Image, area: Rect) -> f32 {
        let mut sum = 0.0;
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w - 1 {
                sum += (img.get(x, y)[1] as f32 - img.get(x + 1, y)[1] as f32).abs();
            }
        }
        sum / (area.w * area.h) as f32
    }

    #[test]
    fn both_are_deterministic_and_the_seed_changes_the_grain() {
        let img = disc();
        let (pa, cr) = (PastelParams::default(), CrayonParams::default());
        assert_eq!(pastel(&img, img.rect(), &pa), pastel(&img, img.rect(), &pa));
        assert_eq!(
            crayons(&img, img.rect(), &cr),
            crayons(&img, img.rect(), &cr)
        );
        let other = PastelParams { seed: 2, ..pa };
        assert_ne!(
            pastel(&img, img.rect(), &pa),
            pastel(&img, img.rect(), &other)
        );
        let other = CrayonParams { seed: 2, ..cr };
        assert_ne!(
            crayons(&img, img.rect(), &cr),
            crayons(&img, img.rect(), &other)
        );
    }

    #[test]
    fn strength_zero_leaves_the_picture_and_the_area_is_kept_to() {
        let img = disc();
        let pa = PastelParams {
            strength: 0,
            ..Default::default()
        };
        let cr = CrayonParams {
            strength: 0,
            ..Default::default()
        };
        assert_eq!(pastel(&img, img.rect(), &pa), img);
        assert_eq!(crayons(&img, img.rect(), &cr), img);
        // Outside the area nothing changes; inside something does.
        let area = Rect {
            x: 20,
            y: 20,
            w: 60,
            h: 50,
        };
        for out in [
            pastel(&img, area, &PastelParams::default()),
            crayons(&img, area, &CrayonParams::default()),
        ] {
            let mut inside = 0;
            for y in 0..img.h {
                for x in 0..img.w {
                    let in_area = (20..80).contains(&x) && (20..70).contains(&y);
                    if in_area {
                        inside += (out.get(x, y) != img.get(x, y)) as usize;
                    } else {
                        assert_eq!(out.get(x, y), img.get(x, y), "({x}, {y})");
                    }
                }
            }
            assert!(inside > 1000, "{inside}");
        }
        let tiny = Image::new(1, 1, [9, 9, 9]);
        assert_eq!(pastel(&tiny, tiny.rect(), &PastelParams::default()).w, 1);
        assert_eq!(crayons(&tiny, tiny.rect(), &CrayonParams::default()).w, 1);
    }

    /// The disc stays blue, and the light ground stays light.
    #[test]
    fn the_picture_still_reads() {
        let img = disc();
        for out in [
            pastel(&img, img.rect(), &PastelParams::default()),
            crayons(&img, img.rect(), &CrayonParams::default()),
        ] {
            let mut blue = 0;
            let mut light = 0;
            for y in 50..70 {
                for x in 70..90 {
                    let q = out.get(x, y);
                    blue += (q[2] as i32 > q[0] as i32 + 20) as usize;
                }
            }
            for y in 5..25 {
                for x in 5..25 {
                    light += (out.get(x, y).iter().all(|&v| v > 200)) as usize;
                }
            }
            assert!(blue > 250, "{blue} of 400 are blue");
            assert!(light > 250, "{light} of 400 are light");
        }
    }

    /// The paper's tooth: more paper setting, more grain in the chalk.
    #[test]
    fn the_paper_shows_through_pastel_more_when_asked() {
        let img = disc();
        let at = Rect {
            x: 60,
            y: 40,
            w: 40,
            h: 40,
        };
        let smooth = pastel(
            &img,
            img.rect(),
            &PastelParams {
                paper: 0,
                ..Default::default()
            },
        );
        let rough = pastel(
            &img,
            img.rect(),
            &PastelParams {
                paper: 100,
                ..Default::default()
            },
        );
        assert!(
            grain(&rough, at) > grain(&smooth, at) + 1.0,
            "{} vs {}",
            grain(&rough, at),
            grain(&smooth, at)
        );
    }

    /// Crayons hatch in the direction asked: along it neighbors are alike,
    /// across it they differ.
    #[test]
    fn crayons_hatch_in_their_direction() {
        // A light picture: one pass of strokes, none gone over crosswise.
        let img = Image::new(200, 200, [200, 215, 235]);
        let at = |angle| {
            let out = crayons(
                &img,
                img.rect(),
                &CrayonParams {
                    angle,
                    paper: 0,
                    ..Default::default()
                },
            );
            let (mut along_x, mut along_y) = (0.0f32, 0.0f32);
            for y in 20..180 {
                for x in 20..180 {
                    let g = |x, y| out.get(x, y)[0] as f32;
                    along_x += (g(x, y) - g(x + 1, y)).abs();
                    along_y += (g(x, y) - g(x, y + 1)).abs();
                }
            }
            (along_x, along_y)
        };
        // Horizontal strokes: steps down, hardly any across.
        let (ax, ay) = at(0);
        assert!(ay > ax * 1.3, "{ax} {ay}");
        // Vertical strokes: the other way round.
        let (ax, ay) = at(90);
        assert!(ax > ay * 1.3, "{ax} {ay}");
    }

    /// Pressing harder puts more wax, so the picture is covered more and
    /// the white paper less; a white page stays white paper.
    #[test]
    fn pressure_puts_more_wax() {
        let img = disc();
        let at = |pressure| {
            mean(&crayons(
                &img,
                img.rect(),
                &CrayonParams {
                    pressure,
                    ..Default::default()
                },
            ))
        };
        assert!(at(100) < at(10), "{} {}", at(100), at(10));
        let white = Image::new(100, 100, [255, 255, 255]);
        let out = crayons(&white, white.rect(), &CrayonParams::default());
        assert!(mean(&out) > 215.0, "{}", mean(&out));
    }

    #[test]
    fn the_stroke_size_sets_the_hatching() {
        let img = Image::new(240, 240, [60, 90, 200]);
        let count = |size| {
            let out = crayons(
                &img,
                img.rect(),
                &CrayonParams {
                    size,
                    angle: 0,
                    paper: 0,
                    ..Default::default()
                },
            );
            // Strokes down a column.
            let mut turns = 0;
            for y in 20..219 {
                let (a, b) = (out.get(120, y)[0] as i32, out.get(120, y + 1)[0] as i32);
                turns += ((a - b).abs() > 40) as usize;
            }
            turns
        };
        assert!(count(4) > count(16), "{} {}", count(4), count(16));
    }
}
