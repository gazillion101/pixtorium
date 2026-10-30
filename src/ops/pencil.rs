//! Effects › Hand drawing: the picture drawn by hand, in pencil.
//!
//! The edges are found as a difference of Gaussians (the lines of a
//! drawing: thin where the picture is faint, heavy where it is sharp),
//! drawn slightly wavering, in a darkened version of the color the picture
//! has there (or in graphite gray), over a pale wash of the picture's colors
//! on paper. Where the picture is dark, pencil hatching shades it.

use crate::core::{Image, Rect, Rgb};
use crate::ops::develop::color::{par_each, par_fill};
use crate::ops::develop::guided::box_mean;
use crate::ops::fx::texture_fill::craquelure::{fbm, hash, unit};

#[derive(Clone, Debug)]
pub struct Params {
    /// How coarse the drawing is: the width of its lines and the size of the
    /// details it keeps, 2..=15 (relative to a picture 1500 pixels wide).
    pub size: u32,
    /// How many lines, 0..=100: more takes in fainter edges.
    pub lines: u32,
    /// 0 draws in graphite gray, 100 in the picture's own colors, deepened.
    pub color: u32,
    /// How much of the picture's color shows as a wash on the paper, 0..=100.
    pub wash: u32,
    /// Pencil hatching in the dark parts, 0..=100.
    pub shading: u32,
    /// How much the hand wavers, 0..=100.
    pub wobble: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            size: 3,
            lines: 55,
            color: 70,
            wash: 40,
            shading: 25,
            wobble: 40,
            seed: 1,
        }
    }
}

const PAPER: [f32; 3] = [0.97, 0.955, 0.92];
const GRAPHITE: [f32; 3] = [0.16, 0.16, 0.18];

/// A Gaussian blur of a plane: an exact kernel while it is narrow, three
/// box passes beyond.
fn soften(v: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma > 6.0 {
        let r = (sigma - 0.5).round() as usize;
        let mut out = v.to_vec();
        for _ in 0..3 {
            out = box_mean(&out, w, h, r);
        }
        return out;
    }
    let r = (3.0 * sigma).ceil() as i64;
    let k: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|x| x / sum).collect();
    let mut mid = vec![0f32; w * h];
    par_each(&mut mid, |i, o| {
        let (x, y) = ((i % w) as i64, i / w);
        let mut acc = 0.0;
        for (j, kv) in k.iter().enumerate() {
            let sx = (x + j as i64 - r).clamp(0, w as i64 - 1) as usize;
            acc += kv * v[y * w + sx];
        }
        *o = acc;
    });
    let mut out = vec![0f32; w * h];
    par_each(&mut out, |i, o| {
        let (x, y) = (i % w, (i / w) as i64);
        let mut acc = 0.0;
        for (j, kv) in k.iter().enumerate() {
            let sy = (y + j as i64 - r).clamp(0, h as i64 - 1) as usize;
            acc += kv * mid[sy * w + x];
        }
        *o = acc;
    });
    out
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `plane` (w × h) at (x, y), bilinear, edges repeated.
fn at(plane: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    (plane[y0 * w + x0] * (1.0 - fx) + plane[y0 * w + x1] * fx) * (1.0 - fy)
        + (plane[y1 * w + x0] * (1.0 - fx) + plane[y1 * w + x1] * fx) * fy
}

/// The drawing of `roi` of `src`; pixels outside it are unchanged.
pub fn hand_drawing(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = Rect {
        x: roi.x.min(src.w),
        y: roi.y.min(src.h),
        w: roi.w.min(src.w.saturating_sub(roi.x)),
        h: roi.h.min(src.h.saturating_sub(roi.y)),
    };
    if roi.w < 4 || roi.h < 4 {
        return out;
    }
    let area = src.crop(roi);
    let (w, h) = (area.w, area.h);
    // Sizes follow the picture, so a phone photo and a scan look alike.
    let scale = (src.w.max(src.h) as f32 / 1500.0).max(0.5);
    let size = p.size.clamp(2, 15) as f32 / 3.0 * scale;
    let lines = p.lines.min(100) as f32 / 100.0;
    let color = p.color.min(100) as f32 / 100.0;
    let wash = p.wash.min(100) as f32 / 100.0;
    let shading = p.shading.min(100) as f32 / 100.0;
    let wobble = p.wobble.min(100) as f32 / 100.0;
    let seed = p.seed;

    let planes: [Vec<f32>; 3] =
        std::array::from_fn(|k| area.px.iter().map(|q| q[k] as f32 / 255.0).collect());
    let lum: Vec<f32> = (0..w * h)
        .map(|i| 0.299 * planes[0][i] + 0.587 * planes[1][i] + 0.114 * planes[2][i])
        .collect();

    // The lines: a difference of Gaussians of the lightness, sharpened into
    // a soft threshold (heavier where the edge is stronger).
    let sigma = (1.1 * size).max(0.9);
    let (a, b) = (soften(&lum, w, h, sigma), soften(&lum, w, h, sigma * 1.6));
    // The darker side of an edge is where the pencil goes. Edges are judged
    // against the picture's own: its strongest ones set the scale, so a soft
    // scan and a crisp photo both get their lines.
    let edge: Vec<f32> = (0..w * h).map(|i| (b[i] - a[i]).max(0.0)).collect();
    let top = {
        let mut hist = [0u32; 1024];
        let max = edge.iter().cloned().fold(1e-4f32, f32::max);
        for &e in &edge {
            hist[((e / max) * 1023.0) as usize] += 1;
        }
        let (mut acc, mut at) = (0u32, 1023usize);
        let target = (edge.len() as f32 * 0.08) as u32;
        while at > 0 {
            acc += hist[at];
            if acc >= target {
                break;
            }
            at -= 1;
        }
        (at as f32 / 1023.0 * max).max(1e-4)
    };
    // A lower threshold takes in fainter edges.
    let t0 = 0.06 + (1.0 - lines) * 0.9;
    let ink: Vec<f32> = edge
        .iter()
        .map(|&e| smooth(t0, t0 + 0.6, e / top))
        .collect();

    // The pencil's color: the picture's own, deepened; blurred so a line
    // takes the color around it rather than the noise of a pixel.
    let tone: [Vec<f32>; 3] =
        std::array::from_fn(|k| soften(&planes[k], w, h, (size * 1.5).max(1.0)));
    // The darkness to shade: a broad lightness.
    let broad = soften(&lum, w, h, size * 2.5);

    let jitter = wobble * 1.6 * size;
    let field = (size * 14.0).max(8.0);
    let gap = (size * 3.2).max(2.5);
    par_fill(&mut out, roi, |x, y| {
        let i = y * w + x;
        let (fx, fy) = (x as f32, y as f32);
        // The hand wavers: the line is read from a little way off.
        let (jx, jy) = if jitter > 0.0 {
            (
                jitter * fbm(fx / field, fy / field, 2, seed ^ 0x71),
                jitter * fbm(fx / field, fy / field, 2, seed ^ 0x93),
            )
        } else {
            (0.0, 0.0)
        };
        let line = at(&ink, w, h, fx + jx, fy + jy);
        // Pressure varies a little along the stroke.
        let press = 0.85 + 0.3 * fbm(fx / (field * 0.5), fy / (field * 0.5), 2, seed ^ 0x55);
        let line = (line * press).clamp(0.0, 1.0);

        // Hatching: strokes at 45 degrees, a second set across them in the
        // darkest parts, each stroke a little broken and uneven.
        let mut hatch = 0.0f32;
        if shading > 0.0 {
            let dark = 1.0 - broad[i];
            let stroke = |u: f32, jit: f32| {
                let cell = (u / gap).floor();
                let f = u / gap - cell;
                let wob = 0.5 + 0.35 * (unit(hash(cell as i64, 0, seed ^ jit as u32)) - 0.5);
                let width = 0.18;
                1.0 - smooth(width * 0.5, width, (f - wob).abs())
            };
            let first = smooth(0.3, 0.55, dark) * stroke(fx + fy + jx * 2.0, 7.0);
            let second = smooth(0.55, 0.8, dark) * stroke(fx - fy + jy * 2.0, 13.0);
            hatch = (first + second).min(1.0) * shading * 0.75;
        }
        let ink_here = (line + hatch * (1.0 - line)).clamp(0.0, 1.0);

        // Paper, with a wash of the picture's colors on it.
        let col = [tone[0][i], tone[1][i], tone[2][i]];
        let paper: [f32; 3] = std::array::from_fn(|k| {
            let washed = PAPER[k] * (1.0 - wash * 0.5) + (0.7 + 0.3 * col[k]) * wash * 0.5;
            // A fine grain of the paper.
            let g = (unit(hash(x as i64, y as i64, seed ^ 0x9e)) - 0.5) * 0.02;
            (washed + g).clamp(0.0, 1.0)
        });
        // The picture's hue there at the darkness of a pencil: the color of
        // the thing the line bounds, not a gray one.
        let top = col[0].max(col[1]).max(col[2]).max(0.02);
        let lead: [f32; 3] = std::array::from_fn(|k| {
            let hue = col[k] / top;
            let deep = (hue.powf(1.6) * 0.46).clamp(0.0, 1.0);
            GRAPHITE[k] * (1.0 - color) + deep * color
        });
        let px: Rgb = std::array::from_fn(|k| {
            let v = paper[k] * (1.0 - ink_here) + lead[k] * ink_here;
            (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        });
        Some(px)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Left half `a`, right half `b`, a clean vertical edge in the middle.
    fn step(a: Rgb, b: Rgb) -> Image {
        let mut img = Image::new(120, 90, a);
        for y in 0..90 {
            for x in 60..120 {
                img.set(x, y, b);
            }
        }
        img
    }

    fn plain() -> Params {
        Params {
            wobble: 0,
            shading: 0,
            wash: 0,
            ..Default::default()
        }
    }

    fn darkest(img: &Image, xs: std::ops::Range<usize>) -> Rgb {
        let mut best = [255; 3];
        for y in 10..80 {
            for x in xs.clone() {
                let p = img.get(x, y);
                if p.iter().map(|&v| v as u32).sum::<u32>()
                    < best.iter().map(|&v| v as u32).sum::<u32>()
                {
                    best = p;
                }
            }
        }
        best
    }

    #[test]
    fn a_flat_picture_is_paper() {
        let img = Image::new(80, 60, [120, 140, 200]);
        let out = hand_drawing(&img, img.rect(), &plain());
        for p in &out.px {
            assert!(p.iter().all(|&v| v > 225), "{p:?}");
        }
    }

    #[test]
    fn an_edge_is_drawn_as_a_line() {
        let img = step([230, 230, 230], [40, 40, 40]);
        let out = hand_drawing(&img, img.rect(), &plain());
        // A dark line at the edge, paper well away from it.
        assert!(darkest(&out, 50..70).iter().all(|&v| v < 110));
        assert!(out.get(10, 45).iter().all(|&v| v > 225));
    }

    #[test]
    fn the_line_takes_the_color_it_bounds() {
        let img = step([240, 240, 240], [200, 30, 30]);
        let colored = hand_drawing(&img, img.rect(), &plain());
        let gray = hand_drawing(
            &img,
            img.rect(),
            &Params {
                color: 0,
                ..plain()
            },
        );
        let (c, g) = (darkest(&colored, 50..70), darkest(&gray, 50..70));
        // Reddish in color; no hue in graphite.
        assert!(c[0] as i32 - c[2] as i32 > 25, "{c:?}");
        assert!((g[0] as i32 - g[2] as i32).abs() < 10, "{g:?}");
    }

    #[test]
    fn more_lines_means_more_ink() {
        // A faint edge beside a strong one.
        let mut img = step([230, 230, 230], [30, 30, 30]);
        for y in 0..90 {
            for x in 0..20 {
                img.set(x, y, [214, 214, 214]);
            }
        }
        let ink = |lines| {
            let out = hand_drawing(&img, img.rect(), &Params { lines, ..plain() });
            out.px.iter().filter(|p| p[0] < 170).count()
        };
        assert!(ink(100) >= ink(10));
    }

    #[test]
    fn outside_the_area_is_untouched_and_the_same_seed_repeats() {
        let img = step([230, 230, 230], [40, 40, 40]);
        let roi = Rect {
            x: 30,
            y: 20,
            w: 50,
            h: 40,
        };
        let a = hand_drawing(&img, roi, &Params::default());
        assert_eq!(a, hand_drawing(&img, roi, &Params::default()));
        for y in 0..img.h {
            for x in 0..img.w {
                if !roi.contains(x, y) {
                    assert_eq!(a.get(x, y), img.get(x, y));
                }
            }
        }
        assert_ne!(
            a,
            hand_drawing(
                &img,
                roi,
                &Params {
                    seed: 9,
                    ..Params::default()
                }
            )
        );
    }

    #[test]
    fn tiny_and_extreme_pictures_do_not_panic() {
        for (w, h) in [(1, 1), (3, 3), (5, 40), (40, 5)] {
            let img = Image::new(w, h, [10, 200, 90]);
            let _ = hand_drawing(&img, img.rect(), &Params::default());
            let _ = hand_drawing(
                &img,
                img.rect(),
                &Params {
                    size: 15,
                    lines: 100,
                    color: 100,
                    wash: 100,
                    shading: 100,
                    wobble: 100,
                    seed: 0,
                },
            );
        }
    }
}
