//! UX-266, UX-267: Effects › Artistic › Pastel and Crayons: the picture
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

/// The paper's tooth at (x, y), 0..1 with a mean near a half: a fine
/// grain and a coarser one, about `g` pixels.
fn tooth(x: f32, y: f32, g: f32, s: u32) -> f32 {
    let a = noise(x / g, y / g, s ^ 0x7001);
    let b = noise(x / (g * 2.3) + 9.1, y / (g * 2.3), s ^ 0x7002);
    let speck = unit(hash(x as i64, y as i64, s ^ 0x7003)) - 0.5;
    (0.5 + 0.55 * a + 0.35 * b + 0.3 * speck).clamp(0.0, 1.0)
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

/// The direction the strokes take at every pixel: along the picture's
/// shapes where it has some, a slow noise field elsewhere. Unit vectors.
fn stroke_directions(c: &[Rgbf], w: usize, h: usize, r: f32, s: u32) -> Vec<[f32; 2]> {
    let l: Vec<f32> = c.iter().map(|&q| luma(q)).collect();
    let lb = blurred(&l, w, h, (r * 0.5).max(0.8));
    let g = |x: i64, y: i64| {
        lb[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    let mut jxx = vec![0.0f32; w * h];
    let mut jxy = vec![0.0f32; w * h];
    let mut jyy = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i64, y as i64);
            let gx = g(xi + 1, yi) - g(xi - 1, yi);
            let gy = g(xi, yi + 1) - g(xi, yi - 1);
            let i = y * w + x;
            jxx[i] = gx * gx;
            jxy[i] = gx * gy;
            jyy[i] = gy * gy;
        }
    }
    let sig = (r * 1.6).max(1.0);
    let (jxx, jxy, jyy) = (
        blurred(&jxx, w, h, sig),
        blurred(&jxy, w, h, sig),
        blurred(&jyy, w, h, sig),
    );
    (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            // Doubled angles, so that opposite directions agree.
            let (dx, dy) = (jxx[i] - jyy[i], 2.0 * jxy[i]);
            let mag = dx.hypot(dy);
            let total = jxx[i] + jyy[i] + 1e-9;
            let coh = mag / total;
            // How sure the picture is of its direction: strong gradients,
            // all pointing one way.
            let sure = (smooth(0.0004, 0.004, total) * smooth(0.1, 0.6, coh)).clamp(0.0, 1.0);
            // The edge runs across the gradient: turn by a quarter.
            let (ex, ey) = if mag > 1e-12 {
                (-dx / mag, -dy / mag)
            } else {
                (0.0, 0.0)
            };
            let na = fbm(x / (r * 14.0), y / (r * 14.0), 2, s ^ 0xd1) * 2.4;
            let (nx, ny) = ((2.0 * na).cos(), (2.0 * na).sin());
            let (vx, vy) = (ex * sure + nx * (1.0 - sure), ey * sure + ny * (1.0 - sure));
            let half = 0.5 * vy.atan2(vx);
            [half.cos(), half.sin()]
        })
        .collect()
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
    let dirs = stroke_directions(&c, w, h, r, s);
    // Colors are averaged along a stroke only with those near them.
    let soft = blur_color(&c, w, h, (r * 0.35).max(0.7));
    let fine = blur_color(&c, w, h, 1.0);
    let smudge = blur_color(&c, w, h, r * 1.1);
    let sigma_c = 0.07 + 0.3 * (1.0 - detail);
    let half_len = r * 2.4;
    let ds = (r * 0.3).max(1.0);
    let steps = (half_len / ds).ceil() as i32;
    let paper_color: Rgbf = [0.955, 0.94, 0.9];
    let g = (r * 0.28).max(1.1);
    let px: Vec<Rgbf> = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (fx, fy) = (x as f32, y as f32);
                let i = y * w + x;
                let c0 = soft[i];
                let (mut acc, mut wsum) = ([0.0f32; 3], 0.0f32);
                let (mut nacc, mut n2) = (0.0f32, 0.0f32);
                for side in [1.0f32, -1.0] {
                    let (mut px_, mut py_) = (fx, fy);
                    let (mut dx, mut dy) = (dirs[i][0] * side, dirs[i][1] * side);
                    let first = if side > 0.0 { 0 } else { 1 };
                    for k in first..=steps {
                        if k > 0 {
                            let j = (py_.round().clamp(0.0, (h - 1) as f32) as usize) * w
                                + px_.round().clamp(0.0, (w - 1) as f32) as usize;
                            let (mut ddx, mut ddy) = (dirs[j][0], dirs[j][1]);
                            if ddx * dx + ddy * dy < 0.0 {
                                ddx = -ddx;
                                ddy = -ddy;
                            }
                            dx = ddx;
                            dy = ddy;
                            px_ += dx * ds;
                            py_ += dy * ds;
                        }
                        let t = k as f32 * ds / half_len;
                        let wg = (-2.0 * t * t).exp();
                        let q = at(&soft, w, h, px_, py_);
                        let d2: f32 = (0..3).map(|c| (q[c] - c0[c]).powi(2)).sum();
                        let ws = wg * (-d2 / (2.0 * sigma_c * sigma_c)).exp();
                        for c in 0..3 {
                            acc[c] += q[c] * ws;
                        }
                        wsum += ws;
                        let nv =
                            unit(hash(px_.round() as i64, py_.round() as i64, s ^ 0x5eed)) - 0.5;
                        nacc += nv * wg;
                        n2 += wg * wg;
                    }
                }
                let strokes: Rgbf = std::array::from_fn(|k| acc[k] / wsum.max(1e-6));
                // Streaks along the strokes, about unit variance.
                let streak = nacc / n2.sqrt().max(1e-6) * 3.4;
                // The chalk's color: the strokes' mean, with the picture's
                // fine detail put back, lighter and softer than the paint.
                let det = luma(fine[i]) - luma(soft[i]);
                let mut chalk: Rgbf = std::array::from_fn(|k| strokes[k] + det * detail * 1.3);
                let lm = luma(chalk);
                for v in chalk.iter_mut() {
                    *v = (lm + (*v - lm) * 0.92).clamp(0.0, 1.0).powf(0.88) * 0.94 + 0.06;
                }
                // Pressure along the stroke, and the paper's tooth.
                let blotch = fbm(fx / (r * 3.0), fy / (r * 3.0), 2, s ^ 0xb1);
                let pressure = 0.5 + 0.2 * streak.clamp(-1.5, 1.5) + 0.25 * blotch;
                let t = tooth(fx, fy, g, s);
                let hold = pressure - paper * 1.5 * (t - 0.3) + 0.1 * (1.0 - paper);
                let cover = smooth(0.12, 0.45, hold);
                // A soft smudge under the grains, so the paper only peeks.
                let bare = lerp3(paper_color, smudge[i], 0.4);
                let under = lerp3(bare, lerp3(smudge[i], strokes, 0.4), 0.85 - 0.25 * paper);
                // Each stroke a little lighter or darker than the next.
                let tone = 1.0 + 0.1 * streak.clamp(-1.5, 1.5);
                let chalk = chalk.map(|q| (q * tone).clamp(0.0, 1.0));
                let mut v = lerp3(under, chalk, cover);
                let shade = 1.0 + paper * 0.12 * (t - 0.5);
                for q in v.iter_mut() {
                    *q = (*q * shade).clamp(0.0, 1.0);
                }
                v
            })
            .collect()
    });
    put(&mut out, roi, w, &px, &c, strength);
    out
}

/// Wax crayon strokes of `roi` of `src`; pixels outside it are unchanged.
pub fn crayons(src: &Image, roi: Rect, p: &CrayonParams) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, r)) = prepared(src, roi, p.size, 220.0) else {
        return out;
    };
    let pressure = p.pressure.min(100) as f32 / 100.0;
    let paper = p.paper.min(100) as f32 / 100.0;
    let strength = p.strength.min(100) as f32 / 100.0;
    let len = 2.0 + p.length.clamp(1, 100) as f32 / 100.0 * 16.0;
    let s = p.seed;
    let sp = (r * 0.9).max(1.5);
    let colors = blur_color(&c, w, h, sp * 0.55);
    let paper_color: Rgbf = [0.975, 0.962, 0.93];
    let g = (sp * 0.2).max(1.1);
    let base = (p.angle.clamp(-90, 90) as f32).to_radians();
    let layers = [(0.0f32, 0u32), (0.55, 1), (-0.45, 2)];
    let px: Vec<Rgbf> = rows(h, |y| {
        (0..w)
            .map(|x| {
                let (fx, fy) = (x as f32, y as f32);
                let t = tooth(fx, fy, g, s);
                let mut v = paper_color;
                // The paper's own tooth, faintly.
                let shade = 1.0 + 0.05 * paper * (t - 0.5);
                v = v.map(|q| q * shade);
                for (da, li) in layers {
                    let a = base + da;
                    let (ca, sa) = (a.cos(), a.sin());
                    let wob = sp
                        * 0.9
                        * noise(
                            (fx * ca + fy * sa) / (sp * 14.0),
                            (-fx * sa + fy * ca) / (sp * 14.0),
                            s ^ (0x300 + li),
                        );
                    let u = -fx * sa + fy * ca + wob;
                    let along = fx * ca + fy * sa;
                    let line = (u / sp).floor();
                    let f = u / sp - line;
                    // Flat color across the stroke: the picture at the
                    // stroke's middle.
                    let shift = (line + 0.5) * sp - u;
                    let (cx, cy) = (fx - sa * shift, fy + ca * shift);
                    let col = at(&colors, w, h, cx, cy);
                    let lm = luma(col);
                    // The picture's ink: dark or colorful.
                    let mx = col[0].max(col[1]).max(col[2]);
                    let mn = col[0].min(col[1]).min(col[2]);
                    let ink = (1.0 - lm).max((mx - mn) * 1.2).clamp(0.0, 1.0);
                    let l = line as i64;
                    let off = unit(hash(l, li as i64, s ^ 0x41)) * 97.0;
                    let seg_len = sp * len * (0.7 + 0.6 * unit(hash(l, 7 + li as i64, s ^ 0x42)));
                    let v_ = along / seg_len + off;
                    let seg = v_.floor();
                    let fs = v_ - seg;
                    let sr = unit(hash(l * 7919 + seg as i64, li as i64, s ^ 0x43));
                    let pr = 0.65 + 0.35 * unit(hash(l * 7919 + seg as i64, li as i64, s ^ 0x44));
                    // How much of the picture is gone over, layer by layer.
                    let want = match li {
                        0 => 0.3 + pressure * (0.55 + 0.7 * ink),
                        1 => (ink - 0.45) * 1.6 * (0.3 + pressure),
                        _ => (ink - 0.7) * 2.0 * (0.3 + pressure),
                    };
                    if sr >= want {
                        continue;
                    }
                    // The stroke's section: round-ish, with a ragged edge
                    // that the tooth bites into.
                    let across = 1.0 - (2.0 * f - 1.0).abs();
                    let ends = smooth(0.0, 0.1, fs) * smooth(0.0, 0.1, 1.0 - fs);
                    let wax = pr * pressure.max(0.15) * 1.25 * across.sqrt().min(1.0) * ends
                        - paper * 0.8 * (t - 0.3)
                        - 0.18 * (1.0 - across).powi(2);
                    let cover = smooth(0.0, 0.55, wax) * 0.95;
                    // Saturated wax, a little darker where laid again.
                    let sat = 1.0 + 0.5 * pressure;
                    let wc: Rgbf = std::array::from_fn(|k| {
                        let q = (lm + (col[k] - lm) * sat).clamp(0.0, 1.0);
                        let dark = if li > 0 { 0.9 } else { 1.0 };
                        (q * dark * (0.97 + 0.06 * t)).clamp(0.0, 1.0)
                    });
                    v = lerp3(v, wc, cover);
                }
                v
            })
            .collect()
    });
    put(&mut out, roi, w, &px, &c, strength);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let img = Image::new(200, 200, [60, 90, 200]);
        let at = |angle| {
            let out = crayons(
                &img,
                img.rect(),
                &CrayonParams {
                    angle,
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
        assert!(ay > ax * 1.5, "{ax} {ay}");
        // Vertical strokes: the other way round.
        let (ax, ay) = at(90);
        assert!(ax > ay * 1.5, "{ax} {ay}");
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
