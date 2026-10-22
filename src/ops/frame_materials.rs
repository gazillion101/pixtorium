//! UX-247: Frames' frame materials, drawn rather than tiled.
//!
//! Each frame keeps the colors of its built-in texture (bark, agate,
//! malachite…): the texture's pixels, sorted by brightness, become a
//! palette of 256 steps. The pattern is computed for the frame's own size:
//! wood grain and bark running along each side, frost, fibers, paper and
//! crumpled paper, agate bands, malachite swirls, marble veins, speckled
//! granite and worn stone. The pattern's values are ranked over the whole
//! frame, so the frame shows the palette's colors in the proportions the
//! texture had. Each side is its own piece (its own stretch of the
//! pattern), meeting the next at a mitered corner; the pattern's relief and
//! the frame's shape (Flat, Notched, Round) are shaded from the light's
//! side.

use crate::core::{Image, Mask, Rgb};
use crate::ops::frames::{FRAMES, Look, profile};
use crate::ops::fx::texture_fill::craquelure::{fbm, hash, noise, unit};
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pattern {
    Wood,
    Bark,
    Frost,
    Fibers,
    Paper,
    Crumpled,
    Agate,
    Malachite,
    Marble,
    Speckled,
    Worn,
}

/// UX-248: the wood frames, in their woods' colors from dark to light
/// (the darker grain to the lighter wood).
const WOODS: &[(&str, [Rgb; 4])] = &[
    (
        "oak",
        [
            [96, 64, 34],
            [150, 106, 62],
            [192, 148, 96],
            [222, 184, 132],
        ],
    ),
    (
        "walnut",
        [[42, 26, 17], [78, 50, 32], [112, 76, 49], [146, 106, 72]],
    ),
    (
        "cherry",
        [[92, 36, 20], [138, 64, 38], [174, 94, 60], [204, 130, 90]],
    ),
    (
        "maple",
        [
            [168, 128, 84],
            [206, 170, 122],
            [230, 202, 158],
            [245, 226, 192],
        ],
    ),
    (
        "mahogany",
        [[58, 20, 14], [102, 38, 26], [138, 58, 38], [168, 84, 58]],
    ),
    (
        "ebony",
        [[10, 9, 9], [24, 21, 20], [40, 36, 33], [66, 59, 53]],
    ),
    (
        "driftwood",
        [
            [112, 108, 100],
            [158, 153, 144],
            [196, 192, 182],
            [226, 223, 214],
        ],
    ),
];

fn pattern_of(name: &str) -> Pattern {
    match name {
        "pine" => Pattern::Wood,
        n if WOODS.iter().any(|w| w.0 == n) => Pattern::Wood,
        "bark_1" | "bark_2" => Pattern::Bark,
        "frost" | "ice" | "winter" => Pattern::Frost,
        "grass" | "grains" => Pattern::Fibers,
        "crinkle" | "crumple" => Pattern::Crumpled,
        "agate" | "amethyst" => Pattern::Agate,
        "malachite" => Pattern::Malachite,
        "marble" => Pattern::Marble,
        "granite" | "anthracite" => Pattern::Speckled,
        "clay" | "stone" => Pattern::Worn,
        _ => Pattern::Paper,
    }
}

/// The texture's colors from dark to light, 256 steps (each the mean of
/// its share of the pixels sorted by brightness).
fn palette(name: &str) -> Option<Vec<Rgb>> {
    if let Some((_, stops)) = WOODS.iter().find(|w| w.0 == name) {
        return Some(
            (0..256)
                .map(|i| {
                    let t = i as f32 / 255.0 * 3.0;
                    let k = (t as usize).min(2);
                    let f = t - k as f32;
                    let (a, b) = (stops[k], stops[k + 1]);
                    [0, 1, 2].map(|c| (a[c] as f32 + (b[c] as f32 - a[c] as f32) * f).round() as u8)
                })
                .collect(),
        );
    }
    let bytes = FRAMES.iter().find(|f| f.0 == name)?.2;
    let img = crate::formats::load_bytes(bytes, None).ok()?;
    let mut px: Vec<(u32, Rgb)> = img
        .px
        .iter()
        .map(|p| {
            (
                299 * p[0] as u32 + 587 * p[1] as u32 + 114 * p[2] as u32,
                *p,
            )
        })
        .collect();
    px.sort_unstable_by_key(|p| p.0);
    let n = px.len();
    Some(
        (0..256)
            .map(|i| {
                let (a, b) = (i * n / 256, ((i + 1) * n / 256).max(i * n / 256 + 1));
                let mut s = [0u32; 3];
                for (_, p) in &px[a..b] {
                    for c in 0..3 {
                        s[c] += p[c] as u32;
                    }
                }
                let k = (b - a) as u32;
                [(s[0] / k) as u8, (s[1] / k) as u8, (s[2] / k) as u8]
            })
            .collect(),
    )
}

fn ridged(x: f32, y: f32, s: u32) -> f32 {
    1.0 - (noise(x, y, s) * 1.4).abs().min(1.0)
}

/// The pattern at `u` pixels along a side and `a` pixels across it (0 at
/// the outer edge), for a member `f` pixels wide; about 0..1, higher is
/// lighter. `s` is the side's seed.
fn value(p: Pattern, u: f32, a: f32, f: f32, s: u32) -> f32 {
    let (x, y) = (u / f, a / f);
    match p {
        Pattern::Wood => {
            // Growth rings cut lengthwise: long stripes that wander, and
            // fine fibers.
            let w = y * 5.0 + 0.45 * fbm(x * 0.18, y * 0.6, 4, s) + 0.04 * x;
            let ring = 0.5 + 0.5 * (w * TAU * 1.3).sin();
            let ring = ring.powf(3.0);
            let fiber = fbm(x * 0.4, y * 30.0, 3, s ^ 7);
            0.5 * ring + 0.5 * (0.5 + fiber)
        }
        Pattern::Bark => {
            // Ridges and furrows along the side, broken by cracks.
            let warp = 0.5 * fbm(x * 0.5, y * 0.5, 3, s ^ 3);
            let ridge = ridged(x * 0.5 + warp, y * 3.5 + warp, s);
            let crack = ridged(x * 1.5, y * 7.0 + warp * 2.0, s ^ 11).powi(6);
            0.6 * ridge.powf(1.5) + 0.25 * (0.5 + fbm(x * 3.0, y * 3.0, 3, s ^ 5)) - 0.3 * crack
        }
        Pattern::Frost => {
            // Crystals: crossing needles at three angles over a soft
            // ground.
            let mut needles: f32 = 0.0;
            for (k, ang) in [0.3f32, 1.35, 2.4].iter().enumerate() {
                let (sa, ca) = ang.sin_cos();
                let (rx, ry) = (x * ca - y * sa, x * sa + y * ca);
                needles = needles.max(ridged(rx * 0.7, ry * 9.0, s ^ (k as u32 * 31)).powi(8));
            }
            0.55 * needles + 0.45 * (0.5 + fbm(x * 2.0, y * 2.0, 4, s ^ 9))
        }
        Pattern::Fibers => {
            // Long thin strands along the side.
            let strand = 0.5 + noise(x * 0.25, y * 26.0 + 2.0 * fbm(x * 0.3, y, 2, s), s);
            0.65 * strand + 0.35 * (0.5 + fbm(x * 4.0, y * 4.0, 3, s ^ 13))
        }
        Pattern::Paper => {
            // Mottled pulp and a fine tooth.
            let mottle = fbm(x * 1.5, y * 1.5, 5, s);
            let tooth = unit(hash(u as i64, a as i64, s)) - 0.5;
            0.5 + mottle + 0.12 * tooth
        }
        Pattern::Crumpled => {
            // Creases at a few scales: the ridges of crumpled paper.
            let warp = 0.3 * fbm(x, y, 2, s ^ 17);
            let c = ridged(x * 1.2 + warp, y * 1.2, s) * 0.5
                + ridged(x * 2.6, y * 2.6 + warp, s ^ 1) * 0.3
                + ridged(x * 5.5, y * 5.5, s ^ 2) * 0.2;
            c.powf(1.6)
        }
        Pattern::Agate => {
            // Concentric bands that bend around the stone.
            let d = y * 2.5 + x * 0.3 + 1.6 * fbm(x * 0.45, y * 0.45, 4, s);
            let band = (d * TAU * 1.8).sin();
            let fine = (d * TAU * 7.0).sin() * 0.25;
            0.5 + 0.4 * band.signum() * band.abs().powf(0.6) + 0.1 * fine
        }
        Pattern::Malachite => {
            // Eyes of rings around scattered centers.
            let (cx, cy) = (x * 0.9, y * 0.9);
            let (ix, iy) = (cx.floor() as i64, cy.floor() as i64);
            let mut best = f32::MAX;
            for j in -1..=1 {
                for i in -1..=1 {
                    let h = hash(ix + i, iy + j, s);
                    let px = (ix + i) as f32 + unit(h);
                    let py = (iy + j) as f32 + unit(h.rotate_left(16));
                    best = best.min(((px - cx).powi(2) + (py - cy).powi(2)).sqrt());
                }
            }
            let d = best + 0.25 * fbm(x * 1.5, y * 1.5, 3, s ^ 3);
            0.5 + 0.5 * (d * TAU * 5.0).sin()
        }
        Pattern::Marble => {
            // A light ground with dark veins that wander.
            let ground = 0.6 + 0.5 * fbm(x * 0.7, y * 0.7, 5, s);
            let t = x * 0.35 + y * 0.5 + 1.8 * fbm(x * 0.45, y * 0.45, 5, s ^ 5);
            let vein = (1.0 - (t * TAU * 0.7).sin().abs()).powi(5);
            let fine = (1.0 - (t * TAU * 2.3 + 3.0 * fbm(x, y, 3, s ^ 6)).sin().abs()).powi(14);
            ground - 0.45 * vein - 0.2 * fine
        }
        Pattern::Speckled => {
            // Crystals of several minerals, a few pixels each.
            let g = fbm(x * 9.0, y * 9.0, 2, s);
            let speck = unit(hash((u / 2.0) as i64, (a / 2.0) as i64, s ^ 21));
            0.5 + 0.6 * g + 0.25 * (speck - 0.5) + 0.2 * fbm(x * 1.2, y * 1.2, 3, s ^ 4)
        }
        Pattern::Worn => {
            // A weathered surface with pits.
            let base = fbm(x * 1.4, y * 1.4, 5, s);
            let pit = ridged(x * 7.0, y * 7.0, s ^ 19).powi(10);
            0.5 + base - 0.35 * pit
        }
    }
}

/// Paints frame `name`, `f` pixels wide, over the edge of the w x h layer
/// (top row first), mitered at the corners and shaded by `look`.
/// Returns false for a name with no texture.
pub fn paint(img: &mut Image, alpha: &mut Mask, f: usize, name: &str, look: &Look) -> bool {
    let (Some(pal), true) = (palette(name), f > 0) else {
        return false;
    };
    let (ww, hh) = (img.w, img.h);
    let pat = pattern_of(name);
    let ff = f as f32;
    // Which side a pixel belongs to (0 top, 1 right, 2 bottom, 3 left), how
    // far it is along that side and across it from the outer edge.
    let place = |x: usize, y: usize| -> Option<(usize, usize, usize)> {
        let d = [y, ww - 1 - x, hh - 1 - y, x];
        let (s, &a) = d.iter().enumerate().min_by_key(|e| *e.1)?;
        (a < f).then_some((s, [x, y, ww - 1 - x, hh - 1 - y][s], a))
    };
    // The pattern over the frame, row by row.
    let row = |y: usize| -> Vec<f32> {
        (0..ww)
            .map(|x| match place(x, y) {
                Some((s, u, a)) => value(pat, u as f32, a as f32, ff, 0x51ed + 977 * s as u32),
                None => f32::NAN,
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<f32>> = (0..hh).into_par_iter().map(row).collect();
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<f32>> = (0..hh).map(row).collect();
    // Ranked: the palette's colors in the texture's proportions.
    let mut hist = vec![0u32; 1024];
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for v in rows.iter().flatten().filter(|v| !v.is_nan()) {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    let bin = |v: f32| (((v - lo) / (hi - lo).max(1e-6)) * 1023.0) as usize;
    for v in rows.iter().flatten().filter(|v| !v.is_nan()) {
        hist[bin(*v)] += 1;
    }
    let total: u32 = hist.iter().sum();
    let mut cdf = vec![0f32; 1024];
    let mut run = 0u32;
    for (i, h) in hist.iter().enumerate() {
        cdf[i] = (run as f32 + 0.5 * *h as f32) / total.max(1) as f32;
        run += h;
    }
    let l = look.light;
    // The sides facing the light: their outer edge is lit.
    let faces = |s: usize| match s {
        0 => matches!(l, 0 | 1),
        1 => matches!(l, 1 | 2),
        2 => matches!(l, 2 | 3),
        _ => matches!(l, 0 | 3),
    };
    // The light's direction, for the pattern's relief.
    let (lx, ly): (f32, f32) = match l {
        0 => (-1.0, -1.0),
        1 => (1.0, -1.0),
        2 => (1.0, 1.0),
        3 => (-1.0, 1.0),
        _ => (0.0, -1.0),
    };
    let at = |x: usize, y: usize| rows[y][x];
    let relief = 550.0 / (hi - lo).max(1e-3) / ff.sqrt().max(1.0);
    for y in 0..hh {
        for x in 0..ww {
            let Some((s, _, a)) = place(x, y) else {
                continue;
            };
            let v = at(x, y);
            let c = pal[(cdf[bin(v)] * 255.0).round().clamp(0.0, 255.0) as usize];
            let p = if faces(s) { f - 1 - a } else { a };
            let mut d = profile(f as i64, p as i64, look.shape) as f32 * 0.6;
            // The relief: brighter where the pattern rises toward the light.
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(ww - 1));
            let (y0, y1) = (y.saturating_sub(1), (y + 1).min(hh - 1));
            let (gx, gy) = (at(x1, y) - at(x0, y), at(x, y1) - at(x, y0));
            if gx.is_finite() && gy.is_finite() {
                d += (-(gx * lx + gy * ly) * relief).clamp(-30.0, 30.0);
            }
            img.set(
                x,
                y,
                c.map(|v| (v as f32 + d).round().clamp(0.0, 255.0) as u8),
            );
            alpha.set(x, y, 255);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        Look {
            shape: 0,
            light: 0,
            mat_color: [255, 255, 255],
        }
    }

    #[test]
    fn every_frame_has_a_palette_and_a_pattern() {
        for name in FRAMES.iter().map(|f| f.0).chain(WOODS.iter().map(|w| w.0)) {
            let p = palette(name).unwrap();
            assert_eq!(p.len(), 256, "{name}");
            let lum = |c: Rgb| c[0] as u32 + c[1] as u32 + c[2] as u32;
            assert!(lum(p[0]) <= lum(p[255]), "{name}: dark to light");
        }
    }

    /// The frame keeps its texture's colors: the mean color of a drawn
    /// frame is near the texture's.
    #[test]
    fn a_frame_keeps_its_textures_colors() {
        for name in ["malachite", "amethyst", "bark_1", "marble"] {
            let bytes = FRAMES.iter().find(|f| f.0 == name).unwrap().2;
            let tex = crate::formats::load_bytes(bytes, None).unwrap();
            let mean = |px: &mut dyn Iterator<Item = Rgb>| {
                let (mut s, mut n) = ([0f64; 3], 0.0);
                for p in px {
                    for c in 0..3 {
                        s[c] += p[c] as f64;
                    }
                    n += 1.0;
                }
                s.map(|v| v / n)
            };
            let want = mean(&mut tex.px.iter().copied());
            let mut img = Image::new(300, 200, [0, 0, 0]);
            let mut alpha = Mask::empty(300, 200);
            assert!(paint(&mut img, &mut alpha, 30, name, &look()));
            let got = mean(
                &mut (0..img.px.len())
                    .filter(|i| alpha.data[*i] != 0)
                    .map(|i| img.px[i]),
            );
            for c in 0..3 {
                assert!(
                    (got[c] - want[c]).abs() < 22.0,
                    "{name}: {got:?} vs {want:?}"
                );
            }
        }
    }

    #[test]
    fn the_frame_covers_the_edge_and_leaves_the_middle() {
        let mut img = Image::new(100, 80, [0, 0, 0]);
        let mut alpha = Mask::empty(100, 80);
        assert!(paint(&mut img, &mut alpha, 10, "pine", &look()));
        assert_eq!(alpha.get(0, 0), 255);
        assert_eq!(alpha.get(9, 40), 255);
        assert_eq!(alpha.get(90, 79), 255);
        assert_eq!(alpha.get(10, 10), 0);
        assert_eq!(alpha.get(50, 40), 0);
        assert!(!paint(&mut img, &mut alpha, 10, "no such frame", &look()));
    }

    /// UX-248: a wood frame is in its wood's colors: walnut darker than
    /// maple, cherry redder than oak.
    #[test]
    fn wood_frames_are_in_their_woods_colors() {
        let mean = |name: &str| {
            let mut img = Image::new(200, 150, [0, 0, 0]);
            let mut alpha = Mask::empty(200, 150);
            assert!(paint(&mut img, &mut alpha, 20, name, &look()), "{name}");
            let px: Vec<Rgb> = (0..img.px.len())
                .filter(|i| alpha.data[*i] != 0)
                .map(|i| img.px[i])
                .collect();
            [0, 1, 2].map(|c| px.iter().map(|p| p[c] as f32).sum::<f32>() / px.len() as f32)
        };
        let lum = |c: [f32; 3]| c[0] + c[1] + c[2];
        assert!(lum(mean("walnut")) < lum(mean("maple")));
        assert!(lum(mean("ebony")) < lum(mean("walnut")));
        let (cherry, oak) = (mean("cherry"), mean("oak"));
        assert!(cherry[0] / cherry[1] > oak[0] / oak[1]);
    }

    /// Each side is its own piece: the top and the left side differ.
    #[test]
    fn sides_are_separate_pieces() {
        let v = |s: u32| {
            (0..50)
                .map(|u| value(Pattern::Wood, u as f32, 5.0, 20.0, s))
                .collect::<Vec<_>>()
        };
        assert_ne!(v(0x51ed), v(0x51ed + 977));
    }
}
