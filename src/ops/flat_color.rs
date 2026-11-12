//! UX-219: Effects › Artistic › Flat color: the picture as areas of flat
//! color, in two ways:
//!
//! - Matisse (Fauvist): few areas in bold, nearly pure colors, the hues
//!   pushed toward a strong palette, shadows violet and blue, no outlines
//!   (his cut-outs).
//! - Tarkay: more areas in rich jewel tones, each held by a dark contour.
//! - Warhol (silkscreen): four flat tones in bold, unnatural colors (warm
//!   and cool parts colored apart), the darkest printed in black slightly
//!   out of register.
//! - Mondrian: the picture as his rectangles: split again and again along
//!   the line that best divides its colors, each rectangle white, grey,
//!   black or one of his primaries by its mean, black bars along the splits.
//! - Lichtenstein (pop art): his primaries and black and white only; strong
//!   areas solid, lighter ones Ben-Day dots of the nearest primary on white
//!   (a 45-degree grid, the dots' size the tone), thick black outlines.
//! - Hokusai (ukiyo-e woodblock): the woodblock pigments, muted as printed
//!   (Prussian blue, indigo, ochre, vermilion, sage, the paper's white), a
//!   thin ink line around each area, blue areas graded darker toward their
//!   top (bokashi, as the printer wiped the block), on washi paper grain.
//!
//! The picture is smoothed keeping its edges, its colors gathered into a
//! few (k-means), the areas' edges smoothed by a majority filter and small
//! specks merged into their neighbors, so the shapes read as deliberate.
//! The work is done at a reduced size (the areas have no fine detail) and
//! scaled back.

use crate::core::{Image, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Matisse,
    Tarkay,
    Hokusai,
    Lichtenstein,
    Mondrian,
    Warhol,
}

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub style: Style,
    /// How many colors (3..24; 0: the style's own).
    pub colors: u32,
    /// How much the shapes are simplified (1..10).
    pub simplify: u32,
    /// Outline width (0..10; Tarkay only).
    pub outline: u32,
    /// How vivid the colors are (0..100).
    pub vivid: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            style: Style::Matisse,
            colors: 0,
            simplify: 4,
            outline: 3,
            vivid: 60,
            seed: 1,
        }
    }
}

fn to_hsv(c: [f32; 3]) -> [f32; 3] {
    let (r, g, b) = (c[0] / 255.0, c[1] / 255.0, c[2] / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    let h = if d < 1e-6 {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if mx == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h, if mx > 0.0 { d / mx } else { 0.0 }, mx]
}

fn from_hsv(c: [f32; 3]) -> [f32; 3] {
    let (h, s, v) = (
        c[0].rem_euclid(1.0) * 6.0,
        c[1].clamp(0.0, 1.0),
        c[2].clamp(0.0, 1.0),
    );
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [r * 255.0, g * 255.0, b * 255.0]
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    // Weighted toward how the eye sees difference.
    2.0 * (a[0] - b[0]).powi(2) + 4.0 * (a[1] - b[1]).powi(2) + 3.0 * (a[2] - b[2]).powi(2)
}

/// Edge-keeping smoothing (a small bilateral filter, a few times).
fn smooth(px: &[[f32; 3]], w: usize, h: usize, passes: usize) -> Vec<[f32; 3]> {
    let mut cur = px.to_vec();
    let r = 2i64;
    let sr2 = 2.0 * 28.0f32 * 28.0;
    for _ in 0..passes {
        let prev = cur.clone();
        let row = |y: usize| -> Vec<[f32; 3]> {
            (0..w)
                .map(|x| {
                    let c = prev[y * w + x];
                    let (mut s, mut wt) = ([0f32; 3], 0f32);
                    for dy in -r..=r {
                        for dx in -r..=r {
                            let (xx, yy) = (
                                (x as i64 + dx).clamp(0, w as i64 - 1) as usize,
                                (y as i64 + dy).clamp(0, h as i64 - 1) as usize,
                            );
                            let q = prev[yy * w + xx];
                            let d = (q[0] - c[0]).powi(2)
                                + (q[1] - c[1]).powi(2)
                                + (q[2] - c[2]).powi(2);
                            let k = (-d / sr2).exp() * (-((dx * dx + dy * dy) as f32) / 8.0).exp();
                            for i in 0..3 {
                                s[i] += q[i] * k;
                            }
                            wt += k;
                        }
                    }
                    s.map(|v| v / wt)
                })
                .collect()
        };
        #[cfg(not(target_arch = "wasm32"))]
        let rows: Vec<Vec<[f32; 3]>> = {
            use rayon::prelude::*;
            (0..h).into_par_iter().map(row).collect()
        };
        #[cfg(target_arch = "wasm32")]
        let rows: Vec<Vec<[f32; 3]>> = (0..h).map(row).collect();
        cur = rows.concat();
    }
    cur
}

/// `k` colors gathering the picture's (k-means, started from spread-out
/// samples).
fn kmeans(px: &[[f32; 3]], k: usize, seed: u32) -> Vec<[f32; 3]> {
    let sample: Vec<[f32; 3]> = px
        .iter()
        .step_by((px.len() / 6000).max(1))
        .copied()
        .collect();
    let mut c = vec![sample[(seed as usize) % sample.len()]];
    while c.len() < k {
        // The sample farthest from the chosen ones.
        let far = sample
            .iter()
            .max_by(|a, b| {
                let da = c.iter().map(|q| dist2(**a, *q)).fold(f32::MAX, f32::min);
                let db = c.iter().map(|q| dist2(**b, *q)).fold(f32::MAX, f32::min);
                da.total_cmp(&db)
            })
            .copied()
            .unwrap_or([0.0; 3]);
        c.push(far);
    }
    for _ in 0..12 {
        let mut acc = vec![[0f64; 4]; k];
        for p in &sample {
            let j = nearest(&c, *p);
            for i in 0..3 {
                acc[j][i] += p[i] as f64;
            }
            acc[j][3] += 1.0;
        }
        for (cc, a) in c.iter_mut().zip(&acc) {
            if a[3] > 0.0 {
                *cc = [a[0] / a[3], a[1] / a[3], a[2] / a[3]].map(|v| v as f32);
            }
        }
    }
    c
}

fn nearest(c: &[[f32; 3]], p: [f32; 3]) -> usize {
    (0..c.len())
        .min_by(|&a, &b| dist2(c[a], p).total_cmp(&dist2(c[b], p)))
        .unwrap_or(0)
}

/// The most common label around each pixel (radius `r`).
fn majority(lab: &[u8], w: usize, h: usize, k: usize, r: i64) -> Vec<u8> {
    let row = |y: usize| -> Vec<u8> {
        let mut count = vec![0u16; k];
        (0..w)
            .map(|x| {
                count.iter_mut().for_each(|c| *c = 0);
                for dy in -r..=r {
                    for dx in -r..=r {
                        if dx * dx + dy * dy > r * r {
                            continue;
                        }
                        let (xx, yy) = (
                            (x as i64 + dx).clamp(0, w as i64 - 1) as usize,
                            (y as i64 + dy).clamp(0, h as i64 - 1) as usize,
                        );
                        count[lab[yy * w + xx] as usize] += 1;
                    }
                }
                (0..k).max_by_key(|&j| count[j]).unwrap_or(0) as u8
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<u8>> = {
        use rayon::prelude::*;
        (0..h).into_par_iter().map(row).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<u8>> = (0..h).map(row).collect();
    rows.concat()
}

/// Areas smaller than `min` pixels take the label most common around them.
fn merge_specks(lab: &mut [u8], w: usize, h: usize, min: usize) {
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut part = Vec::new();
    for s in 0..w * h {
        if seen[s] {
            continue;
        }
        let l = lab[s];
        part.clear();
        stack.push(s);
        seen[s] = true;
        while let Some(i) = stack.pop() {
            part.push(i);
            let (x, y) = (i % w, i / w);
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < w && ny < h {
                    let j = ny * w + nx;
                    if !seen[j] && lab[j] == l {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if part.len() < min {
            let mut count = [0usize; 256];
            for &i in &part {
                let (x, y) = (i % w, i / w);
                for (nx, ny) in [
                    (x.wrapping_sub(1), y),
                    (x + 1, y),
                    (x, y.wrapping_sub(1)),
                    (x, y + 1),
                ] {
                    if nx < w && ny < h && lab[ny * w + nx] != l {
                        count[lab[ny * w + nx] as usize] += 1;
                    }
                }
            }
            if let Some(n) = (0..256).filter(|&j| count[j] > 0).max_by_key(|&j| count[j]) {
                for &i in &part {
                    lab[i] = n as u8;
                }
            }
        }
    }
}

/// The Fauvist palette's hues (red, orange, yellow, green, teal, blue,
/// violet, pink).
const FAUVE_HUES: [f32; 8] = [0.0, 0.07, 0.15, 0.3, 0.47, 0.61, 0.75, 0.9];

/// Tarkay's jewel hues (ruby, amber, emerald, teal, sapphire, purple,
/// magenta).
const JEWEL_HUES: [f32; 7] = [0.97, 0.09, 0.38, 0.5, 0.62, 0.77, 0.88];

/// `h` pulled by `k` (0..1) toward the nearest of `hues`.
fn snap(h: f32, hues: &[f32], k: f32) -> f32 {
    let near = hues
        .iter()
        .copied()
        .min_by(|a, b| {
            let da = (h - a).abs().min(1.0 - (h - a).abs());
            let db = (h - b).abs().min(1.0 - (h - b).abs());
            da.total_cmp(&db)
        })
        .unwrap_or(h);
    let mut dh = near - h;
    if dh > 0.5 {
        dh -= 1.0;
    } else if dh < -0.5 {
        dh += 1.0;
    }
    h + dh * k
}

/// A gathered color as the style paints it.
fn stylize(c: [f32; 3], p: &Params) -> [f32; 3] {
    let v = p.vivid.min(100) as f32 / 100.0;
    let mut hsv = to_hsv(c);
    match p.style {
        Style::Matisse => {
            // Hues pulled toward the strong palette, saturated, kept light
            // enough to glow; near-greys stay (white and black paper).
            if hsv[1] > 0.12 {
                let near = FAUVE_HUES
                    .iter()
                    .copied()
                    .min_by(|a, b| {
                        let da = (hsv[0] - a).abs().min(1.0 - (hsv[0] - a).abs());
                        let db = (hsv[0] - b).abs().min(1.0 - (hsv[0] - b).abs());
                        da.total_cmp(&db)
                    })
                    .unwrap_or(hsv[0]);
                let mut dh = near - hsv[0];
                if dh > 0.5 {
                    dh -= 1.0;
                } else if dh < -0.5 {
                    dh += 1.0;
                }
                hsv[0] += dh * (0.4 + 0.5 * v);
                // Olive and mustard (dull yellow-greens) become green.
                if (0.1..0.25).contains(&hsv[0]) && hsv[2] < 0.6 {
                    hsv[0] = 0.3;
                }
                hsv[1] = (hsv[1] + (1.0 - hsv[1]) * (0.5 + 0.4 * v)).min(1.0);
            }
            // Shadows go violet and blue, as the Fauves painted them;
            // everything stays luminous.
            if hsv[2] < 0.4 {
                let toward = 0.72;
                let mut dh = toward - hsv[0];
                if dh > 0.5 {
                    dh -= 1.0;
                } else if dh < -0.5 {
                    dh += 1.0;
                }
                hsv[0] += dh * 0.5;
                hsv[1] = hsv[1].max(0.6);
            }
            // Greys warm to pink and orange, as the Fauves' did.
            if hsv[1] <= 0.12 && hsv[2] > 0.3 {
                hsv[0] = if hsv[2] > 0.7 { 0.06 } else { 0.95 };
                hsv[1] = 0.35 + 0.25 * v;
            }
            hsv[2] = (0.45 + 0.6 * hsv[2]).min(1.0);
        }
        // Painted in the render loop (solid or Ben-Day dots).
        Style::Lichtenstein => {}
        // Painted by `mondrian` and `warhol`.
        Style::Mondrian | Style::Warhol => {}
        Style::Hokusai => {
            // The woodblock pigments, muted as printed; near-whites are the
            // paper.
            if hsv[1] < 0.15 && hsv[2] > 0.7 {
                return [236.0, 226.0, 204.0];
            }
            // Olive foliage is green, not brown.
            if (0.12..0.25).contains(&hsv[0]) && hsv[1] > 0.2 {
                hsv[0] = 0.27;
            }
            let pigments: [[f32; 3]; 8] = [
                [0.6, 0.72, 0.55],  // Prussian blue
                [0.63, 0.6, 0.32],  // indigo
                [0.58, 0.32, 0.82], // pale blue
                [0.1, 0.5, 0.75],   // ochre
                [0.02, 0.7, 0.72],  // vermilion
                [0.27, 0.35, 0.68], // sage green
                [0.3, 0.45, 0.48],  // deep green
                [0.08, 0.3, 0.45],  // brown
            ];
            let best = pigments
                .iter()
                .min_by(|a, b| {
                    let d = |q: &[f32; 3]| {
                        let dh = (hsv[0] - q[0]).abs().min(1.0 - (hsv[0] - q[0]).abs());
                        dh * dh * 4.0 * hsv[1].max(0.2)
                            + (hsv[1] - q[1]).powi(2) * 0.5
                            + (hsv[2] - q[2]).powi(2) * 1.5
                    };
                    d(a).total_cmp(&d(b))
                })
                .copied()
                .unwrap_or(hsv);
            let k = 0.55 + 0.35 * v;
            hsv[0] = snap(hsv[0], &[best[0]], k);
            hsv[1] = hsv[1] + (best[1] - hsv[1]) * k;
            hsv[2] = hsv[2] + (best[2] - hsv[2]) * k * 0.7;
        }
        Style::Tarkay => {
            // Rich jewel tones: olive becomes emerald, every hue drawn
            // toward a jewel, saturated and lighter.
            if (0.1..0.25).contains(&hsv[0]) && hsv[2] < 0.6 {
                hsv[0] = 0.38;
            }
            hsv[0] = snap(hsv[0], &JEWEL_HUES, 0.5 + 0.3 * v);
            hsv[1] = (hsv[1] * (1.4 + 0.8 * v) + 0.15).min(1.0);
            hsv[2] = (0.3 + 0.85 * hsv[2]).min(1.0);
        }
    }
    from_hsv(hsv)
}

/// Lichtenstein's primaries.
const PRIMARIES: [[f32; 3]; 3] = [
    [222.0, 32.0, 38.0],
    [250.0, 214.0, 30.0],
    [28.0, 78.0, 170.0],
];

/// A gathered color as Lichtenstein printed it: a primary (or black) and
/// how much of it: strong colors solid, lighter and softer ones as dots,
/// the darkest solid black, greys black dots.
fn ben_day(c: [f32; 3], p: &Params) -> ([f32; 3], f32) {
    let hsv = to_hsv(c);
    let black = [12.0, 12.0, 14.0];
    if hsv[2] < 0.22 {
        return (black, 1.0);
    }
    if hsv[1] < 0.15 {
        return (black, ((1.0 - hsv[2]) * 0.8).clamp(0.0, 0.7));
    }
    let hue = hsv[0];
    let prim = if !(0.09..0.93).contains(&hue) {
        PRIMARIES[0]
    } else if hue < 0.27 {
        PRIMARIES[1]
    } else {
        PRIMARIES[2]
    };
    let v = p.vivid.min(100) as f32 / 100.0;
    let strength = hsv[1] * (1.2 - 0.5 * hsv[2]) * (0.8 + 0.6 * v);
    // Dotted areas are clearly dotted (at least 30 % covered).
    (
        prim,
        if strength > 0.62 {
            1.0
        } else {
            (0.3 + strength * 0.9).clamp(0.3, 0.8)
        },
    )
}

/// How much a color leans one way, and the primary it becomes.
type Accent = (fn([f32; 3]) -> f32, [f32; 3]);

/// Mondrian's palette: white, light grey, black and his primaries.
fn mondrian_color(c: [f32; 3], v: f32) -> [f32; 3] {
    let hsv = to_hsv(c);
    // Black sparingly (he kept most cells white).
    if hsv[2] < 0.16 {
        return [18.0, 18.0, 20.0];
    }
    if hsv[1] > 0.55 - 0.2 * v && hsv[2] > 0.35 {
        let h = hsv[0];
        return if !(0.08..0.92).contains(&h) {
            [206.0, 30.0, 34.0]
        } else if h < 0.2 {
            [244.0, 206.0, 40.0]
        } else {
            [22.0, 58.0, 148.0]
        };
    }
    if hsv[2] < 0.5 {
        [196.0, 196.0, 192.0]
    } else {
        [244.0, 242.0, 236.0]
    }
}

/// The picture as Mondrian's rectangles: `w` x `h` colors split again and
/// again along the line that best divides them (down to `min` pixels a
/// side, `depth` times), each rectangle by its mean in his palette, black
/// bars of `line` pixels along the splits.
fn mondrian(
    px: &[[f32; 3]],
    w: usize,
    h: usize,
    min: usize,
    depth: usize,
    line: usize,
    vivid: f32,
) -> Vec<[f32; 3]> {
    // Sums for any rectangle's mean (summed-area tables).
    let mut sat = vec![[0f64; 3]; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = [0f64; 3];
        for x in 0..w {
            for k in 0..3 {
                row[k] += px[y * w + x][k] as f64;
                sat[(y + 1) * (w + 1) + x + 1][k] = sat[y * (w + 1) + x + 1][k] + row[k];
            }
        }
    }
    let mean = |x0: usize, y0: usize, x1: usize, y1: usize| -> [f32; 3] {
        let n = ((x1 - x0) * (y1 - y0)).max(1) as f64;
        std::array::from_fn(|k| {
            ((sat[y1 * (w + 1) + x1][k] - sat[y0 * (w + 1) + x1][k] - sat[y1 * (w + 1) + x0][k]
                + sat[y0 * (w + 1) + x0][k])
                / n) as f32
        })
    };
    let mut out = vec![[0f32; 3]; w * h];
    let mut lines: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut leaves: Vec<(usize, usize, usize, usize, [f32; 3])> = Vec::new();
    let mut stack = vec![(0usize, 0usize, w, h, 0usize)];
    while let Some((x0, y0, x1, y1, d)) = stack.pop() {
        let (rw, rh) = (x1 - x0, y1 - y0);
        // The best split: the line whose two sides' means differ most,
        // weighted toward balance.
        let mut best: Option<(f32, bool, usize)> = None;
        if d < depth {
            for vertical in [true, false] {
                let (len, lo) = if vertical { (rw, x0) } else { (rh, y0) };
                if len < 2 * min {
                    continue;
                }
                let step = (len / 24).max(1);
                let mut at = lo + min;
                while at + min <= lo + len {
                    let (a, b) = if vertical {
                        (mean(x0, y0, at, y1), mean(at, y0, x1, y1))
                    } else {
                        (mean(x0, y0, x1, at), mean(x0, at, x1, y1))
                    };
                    let diff = dist2(a, b).sqrt();
                    let f = (at - lo) as f32 / len as f32;
                    let score = diff * (f * (1.0 - f)).sqrt() * (len as f32).sqrt();
                    if best.is_none_or(|(s, _, _)| score > s) {
                        best = Some((score, vertical, at));
                    }
                    at += step;
                }
            }
        }
        match best.filter(|(s, _, _)| *s > 40.0) {
            Some((_, true, at)) => {
                lines.push((at, y0, at, y1));
                stack.push((x0, y0, at, y1, d + 1));
                stack.push((at, y0, x1, y1, d + 1));
            }
            Some((_, false, at)) => {
                lines.push((x0, at, x1, at));
                stack.push((x0, y0, x1, at, d + 1));
                stack.push((x0, at, x1, y1, d + 1));
            }
            None => leaves.push((x0, y0, x1, y1, mean(x0, y0, x1, y1))),
        }
    }
    // His palette by each rectangle's mean; then one red, one yellow and
    // one blue where the picture leans most that way (mid-sized ones), as
    // he always placed them.
    let mut colors: Vec<[f32; 3]> = leaves.iter().map(|l| mondrian_color(l.4, vivid)).collect();
    let total = (w * h) as f32;
    let fits = |l: &(usize, usize, usize, usize, [f32; 3])| {
        let a = ((l.2 - l.0) * (l.3 - l.1)) as f32 / total;
        (0.015..0.25).contains(&a)
    };
    let accents: [Accent; 3] = [
        (|c| c[2] - 0.5 * (c[0] + c[1]), [22.0, 58.0, 148.0]),
        (|c| c[0] - 0.5 * (c[1] + c[2]), [206.0, 30.0, 34.0]),
        (|c| 0.5 * (c[0] + c[1]) - c[2], [244.0, 206.0, 40.0]),
    ];
    let primaries = [
        [22.0, 58.0, 148.0],
        [206.0, 30.0, 34.0],
        [244.0, 206.0, 40.0],
    ];
    for (lean, color) in accents {
        if colors.contains(&color) {
            continue;
        }
        let best = (0..leaves.len())
            .filter(|&i| {
                fits(&leaves[i])
                    && !primaries.contains(&colors[i])
                    && colors[i] != [18.0, 18.0, 20.0]
            })
            .max_by(|&a, &b| lean(leaves[a].4).total_cmp(&lean(leaves[b].4)));
        if let Some(i) = best {
            colors[i] = color;
        }
    }
    for (l, c) in leaves.iter().zip(&colors) {
        for y in l.1..l.3 {
            for x in l.0..l.2 {
                out[y * w + x] = *c;
            }
        }
    }
    if line > 0 {
        let half = (line / 2) as i64;
        let black = [18.0, 18.0, 20.0];
        for (ax, ay, bx, by) in lines {
            for y in ay as i64 - half..=by as i64 + half {
                for x in ax as i64 - half..=bx as i64 + half {
                    if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                        out[y as usize * w + x as usize] = black;
                    }
                }
            }
        }
    }
    out
}

/// Warhol's silkscreen palettes: per part (warm, cool, neutral), three
/// tones light to dark (the darkest tone is black ink).
const WARHOL: [[[f32; 3]; 9]; 4] = [
    // Marilyn: pink skin, yellow hair, turquoise shadows.
    [
        [255.0, 150.0, 190.0],
        [240.0, 90.0, 150.0],
        [200.0, 40.0, 90.0],
        [70.0, 210.0, 210.0],
        [30.0, 150.0, 190.0],
        [40.0, 80.0, 160.0],
        [255.0, 225.0, 60.0],
        [250.0, 170.0, 40.0],
        [220.0, 90.0, 40.0],
    ],
    // Orange and violet.
    [
        [255.0, 190.0, 80.0],
        [250.0, 120.0, 40.0],
        [210.0, 50.0, 40.0],
        [190.0, 140.0, 240.0],
        [130.0, 80.0, 210.0],
        [80.0, 40.0, 150.0],
        [190.0, 240.0, 110.0],
        [110.0, 200.0, 90.0],
        [40.0, 140.0, 90.0],
    ],
    // Lime and red.
    [
        [255.0, 120.0, 100.0],
        [235.0, 50.0, 50.0],
        [170.0, 20.0, 40.0],
        [160.0, 250.0, 90.0],
        [70.0, 210.0, 110.0],
        [20.0, 140.0, 120.0],
        [255.0, 240.0, 120.0],
        [255.0, 160.0, 210.0],
        [150.0, 80.0, 200.0],
    ],
    // Blue and gold.
    [
        [255.0, 210.0, 90.0],
        [235.0, 160.0, 40.0],
        [180.0, 100.0, 30.0],
        [110.0, 180.0, 255.0],
        [50.0, 110.0, 230.0],
        [30.0, 50.0, 150.0],
        [240.0, 240.0, 235.0],
        [250.0, 120.0, 170.0],
        [200.0, 60.0, 120.0],
    ],
];

/// The picture as a Warhol silkscreen: four tones of its smoothed grey at
/// its own quantiles, each part (warm, cool, neutral) in the palette's
/// colors light to dark, the darkest black ink off register by `shift`.
fn warhol(px: &[[f32; 3]], w: usize, h: usize, seed: u32, shift: i64, vivid: f32) -> Vec<[f32; 3]> {
    let luma = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let mut ls: Vec<f32> = px.iter().map(|c| luma(*c)).collect();
    ls.sort_by(f32::total_cmp);
    let q = |f: f32| ls[((ls.len() - 1) as f32 * f) as usize];
    let (t1, t2, t3) = (q(0.22), q(0.5), q(0.76));
    let palette = &WARHOL[seed as usize % WARHOL.len()];
    let tone = |c: [f32; 3]| {
        let l = luma(c);
        if l < t1 {
            3
        } else if l < t2 {
            2
        } else if l < t3 {
            1
        } else {
            0
        }
    };
    let mut out = vec![[0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = px[y * w + x];
            let t = tone(c);
            let hsv = to_hsv(c);
            let part = if hsv[1] < 0.18 - 0.08 * vivid {
                2
            } else if !(0.15..0.85).contains(&hsv[0]) || hsv[0] < 0.2 {
                0
            } else {
                1
            };
            out[y * w + x] = if t == 3 {
                palette[part * 3 + 2]
            } else {
                palette[part * 3 + t]
            };
            // The black ink, printed a little off register.
            let (sx, sy) = (
                (x as i64 - shift).clamp(0, w as i64 - 1) as usize,
                (y as i64 - shift / 2).clamp(0, h as i64 - 1) as usize,
            );
            if tone(px[sy * w + sx]) == 3 {
                out[y * w + x] = [14.0, 12.0, 16.0];
            }
        }
    }
    out
}

/// Flat color over `roi` of `src`; pixels outside `roi` are unchanged.
pub fn flat_color(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() {
        return out;
    }
    let area = src.crop(roi);
    if p.style == Style::Warhol {
        let f = (area.w.max(area.h) as f32 / 1200.0).max(1.0);
        let (w, h) = (
            ((area.w as f32 / f).round() as usize).max(1),
            ((area.h as f32 / f).round() as usize).max(1),
        );
        let small = crate::ops::transform::resize(&area, w, h);
        let px: Vec<[f32; 3]> = small.px.iter().map(|q| q.map(|v| v as f32)).collect();
        let smooth_px = smooth(&px, w, h, 1 + p.simplify.clamp(1, 10) as usize / 2);
        let shift = if p.outline == 0 {
            // Outline 0 prints the ink in register.
            0
        } else {
            (w.max(h) as f32 / 300.0 * (0.5 + p.outline.min(10) as f32 / 4.0)).round() as i64
        };
        let painted = warhol(
            &smooth_px,
            w,
            h,
            p.seed,
            shift,
            p.vivid.min(100) as f32 / 100.0,
        );
        let mut img = Image::new(w, h, [0, 0, 0]);
        for (q, c) in img.px.iter_mut().zip(&painted) {
            *q = c.map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
        let img = if (w, h) != (area.w, area.h) {
            crate::ops::transform::resize(&img, area.w, area.h)
        } else {
            img
        };
        for y in 0..area.h {
            for x in 0..area.w {
                out.set(roi.x + x, roi.y + y, img.get(x, y));
            }
        }
        return out;
    }
    if p.style == Style::Mondrian {
        // Worked small: rectangles have no detail.
        let f = (area.w.max(area.h) as f32 / 600.0).max(1.0);
        let (w, h) = (
            ((area.w as f32 / f).round() as usize).max(1),
            ((area.h as f32 / f).round() as usize).max(1),
        );
        let small = crate::ops::transform::resize(&area, w, h);
        let px: Vec<[f32; 3]> = small.px.iter().map(|q| q.map(|v| v as f32)).collect();
        let simplify = p.simplify.clamp(1, 10) as usize;
        let depth = if p.colors > 0 {
            p.colors.clamp(3, 24) as usize
        } else {
            7
        };
        let min = (w.max(h) / (6 + 3 * (10 - simplify))).max(4);
        let line = if p.outline == 0 {
            // Outline 0 draws nothing.
            0
        } else {
            ((w.max(h) as f32 / 90.0) * (0.5 + p.outline.min(10) as f32 / 6.0))
                .round()
                .max(2.0) as usize
        };
        let painted = mondrian(&px, w, h, min, depth, line, p.vivid.min(100) as f32 / 100.0);
        let mut img = Image::new(w, h, [0, 0, 0]);
        for (q, c) in img.px.iter_mut().zip(&painted) {
            *q = c.map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
        // Scaled back without blurring the bars (nearest).
        for y in 0..area.h {
            for x in 0..area.w {
                let (sx, sy) = ((x * w / area.w).min(w - 1), (y * h / area.h).min(h - 1));
                out.set(roi.x + x, roi.y + y, img.get(sx, sy));
            }
        }
        return out;
    }
    // A working size: the areas have no fine detail.
    let long = area.w.max(area.h);
    let f = (long as f32 / 1200.0).max(1.0);
    let (w, h) = (
        ((area.w as f32 / f).round() as usize).max(1),
        ((area.h as f32 / f).round() as usize).max(1),
    );
    let small = if f > 1.0 {
        crate::ops::transform::resize(&area, w, h)
    } else {
        area.clone()
    };
    let px: Vec<[f32; 3]> = small.px.iter().map(|q| q.map(|v| v as f32)).collect();
    let simplify = p.simplify.clamp(1, 10) as usize;
    let smooth_px = smooth(&px, w, h, 1 + simplify / 2);
    let k = if p.colors > 0 {
        p.colors.clamp(3, 24) as usize
    } else {
        match p.style {
            Style::Matisse => 7,
            Style::Hokusai => 9,
            Style::Lichtenstein => 7,
            Style::Mondrian | Style::Warhol => 7,
            Style::Tarkay => 12,
        }
    };
    let k = k.min(smooth_px.len().max(1));
    let centers = kmeans(&smooth_px, k, p.seed);
    let mut lab: Vec<u8> = smooth_px
        .iter()
        .map(|q| nearest(&centers, *q) as u8)
        .collect();
    for _ in 0..2 {
        lab = majority(&lab, w, h, k, simplify as i64);
    }
    let min = (simplify * simplify * 6).max(4);
    merge_specks(&mut lab, w, h, min);
    let colors: Vec<[f32; 3]> = centers.iter().map(|c| stylize(*c, p)).collect();
    let mut flat = Image::new(w, h, [0, 0, 0]);
    let outline = p.outline.min(10) as i64;
    let line = if outline == 0 {
        // Outline 0 draws no outline in any style.
        0
    } else {
        match p.style {
            Style::Tarkay => outline,
            // A thin key-block line.
            Style::Hokusai => (outline / 2).max(1),
            // Thick black lines, as in the comic panels.
            Style::Lichtenstein => outline.max(2),
            Style::Mondrian | Style::Warhol => 0,
            Style::Matisse => 0,
        }
    };
    let ink = match p.style {
        Style::Hokusai => [30.0, 34.0, 52.0],
        Style::Lichtenstein => [12.0, 12.0, 14.0],
        _ => [40.0, 26.0, 36.0],
    };
    // Lichtenstein: each area as its primary and how much of it (solid at
    // 1, white at 0, Ben-Day dots between).
    let dots: Vec<([f32; 3], f32)> = colors.iter().map(|c| ben_day(*c, p)).collect();
    let spacing = (w.max(h) as f32 / 120.0).max(6.0);
    // Bokashi: each area's top and bottom, so a blue one is graded darker
    // toward its top.
    let mut span = vec![(usize::MAX, 0usize); k];
    for y in 0..h {
        for x in 0..w {
            let s = &mut span[lab[y * w + x] as usize];
            s.0 = s.0.min(y);
            s.1 = s.1.max(y);
        }
    }
    for y in 0..h {
        for x in 0..w {
            let l = lab[y * w + x];
            let mut c = colors[l as usize];
            if p.style == Style::Lichtenstein {
                let (prim, cover) = dots[l as usize];
                c = if cover >= 0.88 {
                    prim
                } else if cover <= 0.08 {
                    [250.0, 248.0, 242.0]
                } else {
                    // The nearest dot of a 45-degree grid.
                    let (u, v) = (
                        (x as f32 + y as f32) / std::f32::consts::SQRT_2,
                        (x as f32 - y as f32) / std::f32::consts::SQRT_2,
                    );
                    let (du, dv) = (
                        (u / spacing).rem_euclid(1.0) - 0.5,
                        (v / spacing).rem_euclid(1.0) - 0.5,
                    );
                    let d = (du * du + dv * dv).sqrt() * spacing;
                    let r = spacing * (cover / std::f32::consts::PI).sqrt();
                    let a = (r - d + 0.5).clamp(0.0, 1.0);
                    std::array::from_fn(|k| prim[k] * a + 250.0 * (1.0 - a))
                };
            }
            if p.style == Style::Hokusai {
                let hsv = to_hsv(c);
                let (top, bottom) = span[l as usize];
                if (0.5..0.7).contains(&hsv[0]) && hsv[1] > 0.2 && bottom > top + 8 {
                    let t = (y - top) as f32 / (bottom - top) as f32;
                    let g = 0.72 + 0.36 * t.min(0.7) / 0.7;
                    c = c.map(|v| v * g.min(1.05));
                }
                // Washi grain: long faint fibers.
                let fiber = crate::ops::fx::texture_fill::craquelure::fbm(
                    x as f32 / 40.0,
                    y as f32 / 3.0,
                    3,
                    p.seed ^ 0x77,
                );
                c = c.map(|v| v * (1.0 - 0.05 * fiber.abs()));
            }
            if line > 0 {
                // On a border of two areas (within the line's width).
                let r = (line as f32 / 2.0).ceil() as i64;
                let edge = (-r..=r).any(|dy| {
                    (-r..=r).any(|dx| {
                        let (xx, yy) = (
                            (x as i64 + dx).clamp(0, w as i64 - 1) as usize,
                            (y as i64 + dy).clamp(0, h as i64 - 1) as usize,
                        );
                        dx * dx + dy * dy <= r * r && lab[yy * w + xx] < l
                    })
                });
                if edge {
                    c = ink;
                }
            }
            flat.set(x, y, c.map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    let flat = if (w, h) != (area.w, area.h) {
        crate::ops::transform::resize(&flat, area.w, area.h)
    } else {
        flat
    };
    for y in 0..area.h {
        for x in 0..area.w {
            out.set(roi.x + x, roi.y + y, flat.get(x, y));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Image {
        let mut img = Image::new(160, 120, [0, 0, 0]);
        for y in 0..120 {
            for x in 0..160 {
                // A sky gradient, a field with noise, a dark tree.
                let n = ((x * 7 + y * 13) % 11) as u8;
                let c = if y < 60 {
                    [100 + (y as u8), 150, 220]
                } else {
                    [80 + n, 140 + n, 60]
                };
                img.set(x, y, c);
            }
        }
        for y in 30..100 {
            for x in 70..82 {
                img.set(x, y, [40, 30, 20]);
            }
        }
        img
    }

    fn distinct(img: &Image) -> usize {
        let mut v: Vec<[u8; 3]> = img.px.clone();
        v.sort();
        v.dedup();
        v.len()
    }

    /// Few flat colors (no gradient, no noise); the sky blue, the field
    /// green, the tree dark; outlines are dark lines between the areas.
    #[test]
    fn flat_areas_of_few_colors() {
        let img = scene();
        let f = flat_color(&img, img.rect(), &Params::default());
        assert!(distinct(&f) <= 7, "{}", distinct(&f));
        let (sky, field, tree) = (f.get(20, 20), f.get(20, 100), f.get(76, 60));
        assert!(sky[2] > sky[0], "{sky:?}");
        assert!(field[1] > field[2], "{field:?}");
        assert!(
            (tree[0] as u32 + tree[1] as u32 + tree[2] as u32) < 300,
            "{tree:?}"
        );
        let o = flat_color(
            &img,
            img.rect(),
            &Params {
                style: Style::Tarkay,
                ..Default::default()
            },
        );
        // The tree's edge is drawn.
        let line = (60..90).any(|x| {
            let p = o.get(x, 50);
            p[0] < 60 && p[1] < 50 && p[2] < 60
        });
        assert!(line);
        // The field's noise is gone: one color across it.
        let row: Vec<[u8; 3]> = (5..60).map(|x| o.get(x, 100)).collect();
        assert!(
            row.windows(2).filter(|w| w[0] != w[1]).count() <= 2,
            "{row:?}"
        );
    }

    /// Hokusai: a blue sky is graded darker toward its top, the shapes
    /// held by thin ink lines, near-whites the warm paper.
    #[test]
    fn hokusai_grades_the_sky_and_inks_the_shapes() {
        let mut img = Image::new(160, 120, [60, 110, 200]);
        for y in 60..120 {
            for x in 0..160 {
                img.set(x, y, [90, 150, 60]);
            }
        }
        for y in 30..100 {
            for x in 70..82 {
                img.set(x, y, [40, 30, 20]);
            }
        }
        let p = Params {
            style: Style::Hokusai,
            ..Default::default()
        };
        let o = flat_color(&img, img.rect(), &p);
        let sum = |q: [u8; 3]| q[0] as u32 + q[1] as u32 + q[2] as u32;
        let (high, low) = (o.get(30, 4), o.get(30, 50));
        assert!(high[2] > high[0] && low[2] > low[0], "{high:?} {low:?}");
        assert!(
            sum(high) + 30 < sum(low),
            "graded darker on top: {high:?} {low:?}"
        );
        let ink = (60..90).any(|x| {
            let q = o.get(x, 50);
            q[0] < 70 && q[1] < 70 && q[2] < 90
        });
        assert!(ink, "the tree is inked");
        let white = Image::new(60, 40, [250, 250, 248]);
        let paper = flat_color(&white, white.rect(), &p).get(30, 20);
        assert!(
            paper[0] > 200 && paper[0] > paper[2],
            "warm paper: {paper:?}"
        );
    }

    /// Lichtenstein: only his primaries, black and white; a soft area is
    /// dots of its primary on white; thick black outlines.
    #[test]
    fn lichtenstein_prints_in_primaries_and_dots() {
        let mut img = Image::new(200, 140, [230, 200, 190]);
        for y in 0..70 {
            for x in 0..100 {
                img.set(x, y, [210, 30, 40]);
            }
        }
        let o = flat_color(
            &img,
            img.rect(),
            &Params {
                style: Style::Lichtenstein,
                ..Default::default()
            },
        );
        // The strong red is solid red.
        let red = o.get(40, 30);
        assert!(red[0] > 180 && red[1] < 80, "{red:?}");
        // The pale pink is red dots on white: both appear in one row.
        let row: Vec<[u8; 3]> = (110..190).map(|x| o.get(x, 100)).collect();
        assert!(
            row.iter().any(|q| q[0] > 180 && q[1] < 100),
            "dots: {row:?}"
        );
        assert!(
            row.iter().any(|q| q.iter().all(|&v| v > 230)),
            "white ground"
        );
        // Below the diagonal (x < y) too: the grid does not break there.
        let low: Vec<[u8; 3]> = (5..60).map(|x| o.get(x, 120)).collect();
        assert!(
            low.iter().any(|q| q[0] > 180 && q[1] < 100),
            "dots below the diagonal: {low:?}"
        );
        // The edge between them is a black line.
        assert!(
            (90..110).any(|x| o.get(x, 30).iter().all(|&v| v < 40)),
            "outline"
        );
    }

    /// Mondrian: rectangles in his palette only (white, grey, black, red,
    /// yellow, blue) divided by black bars, the split falling on the
    /// picture's own edge.
    #[test]
    fn mondrian_divides_into_rectangles_of_his_palette() {
        let mut img = Image::new(240, 160, [235, 235, 230]);
        for y in 0..160 {
            for x in 0..90 {
                img.set(x, y, [200, 40, 40]);
            }
        }
        let o = flat_color(
            &img,
            img.rect(),
            &Params {
                style: Style::Mondrian,
                ..Default::default()
            },
        );
        let palette = [
            [244, 242, 236],
            [196, 196, 192],
            [18, 18, 20],
            [206, 30, 34],
            [244, 206, 40],
            [22, 58, 148],
        ];
        assert!(o.px.iter().all(|q| palette.contains(q)), "only his colors");
        assert_eq!(o.get(40, 80), [206, 30, 34], "the red side is red");
        assert_eq!(o.get(180, 80), [244, 242, 236], "the light side is white");
        assert!(
            (84..96).any(|x| o.get(x, 80) == [18, 18, 20]),
            "a black bar at the edge"
        );
        // His three primaries appear on a picture with structure.
        let photo = crate::engine::lessons::sample();
        let m = flat_color(
            &photo,
            photo.rect(),
            &Params {
                style: Style::Mondrian,
                ..Default::default()
            },
        );
        for c in [[206, 30, 34], [244, 206, 40], [22, 58, 148]] {
            assert!(m.px.contains(&c), "{c:?} placed");
        }
    }

    /// Warhol: a handful of flat colors of one palette and black ink; the
    /// seed picks another palette.
    #[test]
    fn warhol_prints_four_tones_in_bold_color() {
        // Under the working size, so no scaling blends the tones.
        let photo = crate::engine::lessons::sample().crop(Rect {
            x: 200,
            y: 100,
            w: 900,
            h: 600,
        });
        let p = Params {
            style: Style::Warhol,
            ..Default::default()
        };
        let o = flat_color(&photo, photo.rect(), &p);
        assert!(distinct(&o) <= 10, "flat tones: {}", distinct(&o));
        assert!(
            o.px.iter().filter(|q| q[0] < 20 && q[1] < 20).count() > o.px.len() / 20,
            "black ink"
        );
        let other = flat_color(&photo, photo.rect(), &Params { seed: 2, ..p });
        assert_ne!(o.get(600, 50), other.get(600, 50), "another palette");
    }

    /// Outline 0 draws no outline in any style; above 0 each style keeps
    /// its own line.
    #[test]
    fn outline_zero_draws_no_line() {
        // Two areas with a clear edge and no dark area of their own (so no
        // style paints its ink color for any other reason).
        let mut img = Image::new(240, 160, [230, 200, 190]);
        for y in 0..90 {
            for x in 0..120 {
                img.set(x, y, [210, 30, 40]);
            }
        }
        let render = |style: Style, outline: u32| -> Vec<[u8; 3]> {
            flat_color(
                &img,
                img.rect(),
                &Params {
                    style,
                    outline,
                    ..Default::default()
                },
            )
            .px
        };
        for (style, ink) in [
            // Hokusai's key-block line, Lichtenstein's black and Tarkay's
            // dark contour.
            (Style::Hokusai, [30, 34, 52]),
            (Style::Lichtenstein, [12, 12, 14]),
            (Style::Tarkay, [40, 26, 36]),
        ] {
            assert!(
                !render(style, 0).contains(&ink),
                "{style:?} draws no outline at 0"
            );
            assert!(
                render(style, 3).contains(&ink),
                "{style:?} draws its line above 0"
            );
        }
        // Mondrian's black is also one of his rectangle colors, but no
        // rectangle here is dark: black pixels are bars only.
        assert!(
            !render(Style::Mondrian, 0).contains(&[18, 18, 20]),
            "Mondrian draws no bars at 0"
        );
        assert!(
            render(Style::Mondrian, 3).contains(&[18, 18, 20]),
            "Mondrian draws bars above 0"
        );
    }

    /// Outline 0 prints Warhol's black ink in register; an outline above 0
    /// moves it off register, here two pixels right and one down.
    #[test]
    fn warhol_outline_zero_prints_in_register() {
        // A dark strip in a light field.
        let (w, h) = (600, 120);
        let mut img = Image::new(w, h, [250, 250, 250]);
        for y in 0..h {
            for x in 279..=320 {
                img.set(x, y, [0, 0, 0]);
            }
        }
        let mask = |outline: u32| -> Vec<bool> {
            let o = flat_color(
                &img,
                img.rect(),
                &Params {
                    style: Style::Warhol,
                    outline,
                    ..Default::default()
                },
            );
            let m: Vec<bool> = o.px.iter().map(|q| *q == [14, 12, 16]).collect();
            assert!(m.iter().any(|&b| b), "the darkest tone is inked");
            m
        };
        let m0 = mask(0);
        // The ink mask at outline 1 is the register one moved by its
        // setting. An ink already off by one at 0 (a floor above 0) would
        // not line up.
        let m1 = mask(1);
        for y in 1..h {
            for x in 2..w {
                assert_eq!(
                    m1[y * w + x],
                    m0[(y - 1) * w + x - 2],
                    "off register at ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn fauvist_colors_are_bold() {
        let img = scene();
        let f = flat_color(
            &img,
            img.rect(),
            &Params {
                vivid: 100,
                ..Default::default()
            },
        );
        let sky = to_hsv(f.get(20, 20).map(|v| v as f32));
        assert!(sky[1] > 0.6, "{sky:?}");
    }
}
