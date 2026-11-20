//! UX-244: Effects › Artistic › Watercolor: the picture painted in
//! watercolor, in its own colors.
//!
//! - Washes: the picture flattened into areas that keep to its edges (Oil
//!   paint's edge-aware paint), sampled through a slowly wandering field so
//!   neighboring washes bleed into each other wet-in-wet (Wetness).
//! - Blooms: where a wet wash ran back into a drying one, a ragged blotch,
//!   lighter inside with a darker, cauliflower edge (more with Wetness).
//! - Dried edges: pigment gathers where a wash dried, so the edge of an area
//!   is darker than its middle (Edges).
//! - Granulation: pigment settles into the paper's grain, more in the deeper
//!   washes (Granulation).
//! - Paper: transparent pigment over white paper (the result is the paper's
//!   color times the pigment's transmission to the power of how much
//!   pigment there is), so the lightest areas are the paper itself, and the
//!   paper's tooth shows through (Paper).

use crate::core::{Image, Rect};
use crate::ops::fx::texture_fill::craquelure::{fbm, noise};

/// Watercolor's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// The washes' size in pixels; 0 takes it from the picture's size.
    pub size: u32,
    /// How wet: bleeding between washes and blooms, 0..=100.
    pub wetness: u32,
    /// How dark the dried edges of the washes are, 0..=100.
    pub edges: u32,
    /// How much pigment settles into the paper's grain, 0..=100.
    pub granulation: u32,
    /// How much the paper's texture shows, 0..=100.
    pub paper: u32,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            size: 0,
            wetness: 50,
            edges: 50,
            granulation: 50,
            paper: 50,
            seed: 1,
        }
    }
}

/// `c` (w × h) at (x, y), bilinear, edges repeated.
fn at(c: &[[f32; 3]], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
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

/// A smooth field `f(x, y)` over w × h, computed every `step` pixels and
/// read back bilinearly (the wandering and the blooms change over tens of
/// pixels, so this is the same at a fraction of the cost).
struct Field {
    gw: usize,
    gh: usize,
    step: f32,
    v: Vec<f32>,
}

impl Field {
    fn new(w: usize, h: usize, step: usize, f: impl Fn(f32, f32) -> f32) -> Field {
        let (gw, gh) = (w / step + 2, h / step + 2);
        let v = (0..gw * gh)
            .map(|i| f(((i % gw) * step) as f32, ((i / gw) * step) as f32))
            .collect();
        Field {
            gw,
            gh,
            step: step as f32,
            v,
        }
    }
    fn at(&self, x: f32, y: f32) -> f32 {
        let (gx, gy) = (x / self.step, y / self.step);
        let (x0, y0) = (
            (gx as usize).min(self.gw - 2),
            (gy as usize).min(self.gh - 2),
        );
        let (fx, fy) = (
            (gx - x0 as f32).clamp(0.0, 1.0),
            (gy - y0 as f32).clamp(0.0, 1.0),
        );
        let v = |x: usize, y: usize| self.v[y * self.gw + x];
        (v(x0, y0) * (1.0 - fx) + v(x0 + 1, y0) * fx) * (1.0 - fy)
            + (v(x0, y0 + 1) * (1.0 - fx) + v(x0 + 1, y0 + 1) * fx) * fy
    }
}

/// Paints `roi` of `src` in watercolor; pixels outside it are unchanged.
pub fn watercolor(src: &Image, roi: Rect, p: &Params) -> Image {
    watercolor_washed_at(src, roi, p, false)
}

/// [`watercolor`]; with `half_washes` its washes are made at half the size
/// and enlarged (Loose watercolor's are wide already: UX-416), the paper,
/// edges, blooms and grain at full size.
fn watercolor_washed_at(src: &Image, roi: Rect, p: &Params, half_washes: bool) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, r)) = crate::ops::oil_paint::prepared(src, roi, p.size, 150.0) else {
        return out;
    };
    let wet = p.wetness.min(100) as f32 / 100.0;
    let edges = p.edges.min(100) as f32 / 100.0;
    let gran = p.granulation.min(100) as f32 / 100.0;
    let paper = p.paper.min(100) as f32 / 100.0;
    let s = p.seed;
    // The washes: flattened, edge-aware.
    let washes = if half_washes {
        let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
        let (small, _) = crate::ops::oil_paint::brushed(&halved(&c, w, h), hw, hh, r / 2.0, s);
        enlarged_f(&small, hw, hh, w, h)
    } else {
        crate::ops::oil_paint::brushed(&c, w, h, r, s).0
    };
    // A broad copy, to find where a wash is lighter than its surroundings
    // (its middle) or darker (where it dried, at its edge).
    let luma = |q: [f32; 3]| 0.3 * q[0] + 0.59 * q[1] + 0.11 * q[2];
    let lw: Vec<f32> = washes.iter().map(|&q| luma(q)).collect();
    let broad = crate::ops::oil_paint::blurred(&lw, w, h, r * 0.8);
    let paper_color = [0.985f32, 0.975, 0.95];
    let scale = r / 8.0;
    let step = ((r / 3.0) as usize).clamp(1, 8);
    let wander_x = Field::new(w, h, step, |x, y| {
        fbm(x / (r * 5.0), y / (r * 5.0), 3, s ^ 0x11)
    });
    let wander_y = Field::new(w, h, step, |x, y| {
        fbm(x / (r * 5.0) + 4.3, y / (r * 5.0), 3, s ^ 0x22)
    });
    let blooms = Field::new(w, h, step, |x, y| {
        fbm(x / (r * 14.0), y / (r * 14.0), 4, s ^ 0xb100)
    });
    let row = |y: usize| -> Vec<[u8; 3]> {
        (0..w)
            .map(|x| {
                let (fx, fy) = (x as f32, y as f32);
                // Wet-in-wet: the colors bleed across the washes' edges
                // (taken through a wandering field); the lightness, which
                // carries the drawing, stays in place, only a little ragged,
                // so lines stay straight.
                let (wx, wy) = (wander_x.at(fx, fy), wander_y.at(fx, fy));
                let bled = at(
                    &washes,
                    w,
                    h,
                    fx + r * 1.2 * wet * wx,
                    fy + r * 1.2 * wet * wy,
                );
                let kept = at(
                    &washes,
                    w,
                    h,
                    fx + r * 0.12 * wet * wx,
                    fy + r * 0.12 * wet * wy,
                );
                let (lb, lk) = (luma(bled).max(1e-3), luma(kept));
                let col: [f32; 3] = std::array::from_fn(|k| (bled[k] * lk / lb).min(1.0));
                let i = y * w + x;
                // How much pigment: 1 gives the wash's own color.
                let mut amount = 1.0f32;
                // Dried edges: darker where the wash is darker than around it.
                let rim = ((broad[i] - lw[i]) * 6.0).clamp(0.0, 1.0);
                amount += edges * 0.9 * rim;
                // Blooms: ragged patches, paler inside, a dark cauliflower edge.
                // Only in wide, even washes (where the picture is plain).
                let even = (1.0 - (lw[i] - broad[i]).abs() * 12.0).clamp(0.0, 1.0);
                let b = blooms.at(fx, fy) + 0.2 * noise(fx / (r * 1.2), fy / (r * 1.2), s ^ 0xb1);
                let bloom_in = ((b - 0.3) * 5.0).clamp(0.0, 1.0) * even;
                let bloom_edge = (1.0 - ((b - 0.32).abs() * 28.0)).max(0.0) * even;
                amount *= 1.0 - 0.22 * wet * bloom_in;
                amount += 0.3 * wet * bloom_edge;
                // Granulation: pigment settling into the grain, more where deep.
                let grain = noise(
                    fx / (1.6 * scale.max(0.6)),
                    fy / (1.6 * scale.max(0.6)),
                    s ^ 0x6a,
                );
                amount *= 1.0 + gran * 0.5 * grain * (1.0 - luma(col)).clamp(0.2, 1.0);
                // The lightest areas: the paper itself.
                let l = luma(col);
                if l > 0.88 {
                    amount *= ((1.0 - l) / 0.12).clamp(0.0, 1.0);
                }
                // The paper's tooth.
                let tooth = 1.0
                    + paper
                        * 0.05
                        * noise(
                            fx / (3.0 * scale.max(0.5)),
                            fy / (3.0 * scale.max(0.5)),
                            s ^ 0x7e,
                        );
                std::array::from_fn(|k| {
                    // Transparent pigment: transmission to the power of amount.
                    let t = (col[k] / paper_color[k]).clamp(0.002, 1.0);
                    let v = paper_color[k] * t.powf(amount.max(0.0)) * tooth;
                    (v * 255.0).round().clamp(0.0, 255.0) as u8
                })
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows: Vec<Vec<[u8; 3]>> = {
        use rayon::prelude::*;
        (0..h).into_par_iter().map(row).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let rows: Vec<Vec<[u8; 3]>> = (0..h).map(row).collect();
    for (y, rr) in rows.iter().enumerate() {
        for (x, px) in rr.iter().enumerate() {
            out.set(roi.x + x, roi.y + y, *px);
        }
    }
    out
}

/// Loose watercolor's settings (UX-416).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LooseParams {
    /// The washes' size in pixels; 0 takes it from the picture's size.
    pub size: u32,
    /// How much of the detail dissolves into big shapes, 0..=100.
    pub looseness: u32,
    /// How much the straight drags of the brush smear the washes, 0..=100.
    pub strokes: u32,
    /// How pale: how much of the paper shows, 0..=100.
    pub lightness: u32,
    pub seed: u32,
}

impl Default for LooseParams {
    fn default() -> Self {
        LooseParams {
            size: 0,
            looseness: 50,
            strokes: 45,
            lightness: 35,
            seed: 1,
        }
    }
}

/// `c` (w × h) averaged over `len` pixels along x (`across`) or along y.
fn dragged(c: &[[f32; 3]], w: usize, h: usize, len: usize, across: bool) -> Vec<[f32; 3]> {
    let (n, lines) = if across { (w, h) } else { (h, w) };
    let half = (len / 2).max(1) as i64;
    let idx = |line: usize, i: usize| if across { line * w + i } else { i * w + line };
    let one = |line: usize| -> Vec<[f32; 3]> {
        let mut sum = vec![[0.0f32; 3]; n + 1];
        for i in 0..n {
            let q = c[idx(line, i)];
            sum[i + 1] = std::array::from_fn(|k| sum[i][k] + q[k]);
        }
        (0..n as i64)
            .map(|i| {
                let a = (i - half).max(0) as usize;
                let b = ((i + half + 1) as usize).min(n);
                let m = (b - a) as f32;
                std::array::from_fn(|k| (sum[b][k] - sum[a][k]) / m)
            })
            .collect()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let done: Vec<Vec<[f32; 3]>> = {
        use rayon::prelude::*;
        (0..lines).into_par_iter().map(one).collect()
    };
    #[cfg(target_arch = "wasm32")]
    let done: Vec<Vec<[f32; 3]>> = (0..lines).map(one).collect();
    let mut out = vec![[0.0f32; 3]; w * h];
    for (line, v) in done.iter().enumerate() {
        for (i, q) in v.iter().enumerate() {
            out[idx(line, i)] = *q;
        }
    }
    out
}

/// Above this many pixels Loose watercolor's washes and drags are made at
/// half size (UX-416).
const HALF_ABOVE: usize = 4_000_000;

/// `c` (w × h) at half the size, each pixel the mean of its 2 × 2.
fn halved(c: &[[f32; 3]], w: usize, h: usize) -> Vec<[f32; 3]> {
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = vec![[0.0f32; 3]; hw * hh];
    crate::ops::develop::color::par_each(&mut out, |i, o| {
        let (x, y) = (i % hw * 2, i / hw * 2);
        let (x1, y1) = ((x + 1).min(w - 1), (y + 1).min(h - 1));
        let q = [c[y * w + x], c[y * w + x1], c[y1 * w + x], c[y1 * w + x1]];
        *o = std::array::from_fn(|k| (q[0][k] + q[1][k] + q[2][k] + q[3][k]) / 4.0);
    });
    out
}

/// `area` (sw × sh) enlarged to w × h, bilinear.
fn enlarged(area: &Image, sw: usize, sh: usize, w: usize, h: usize) -> Image {
    let mut out = Image::new(w, h, [0; 3]);
    let fx = sw as f32 / w as f32;
    let fy = sh as f32 / h as f32;
    crate::ops::develop::color::par_each(&mut out.px, |i, o| {
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        let q = at_image(
            area,
            ((x + 0.5) * fx - 0.5).max(0.0),
            ((y + 0.5) * fy - 0.5).max(0.0),
        );
        *o = q;
    });
    out
}

/// `c` (sw × sh) enlarged to w × h, bilinear.
fn enlarged_f(c: &[[f32; 3]], sw: usize, sh: usize, w: usize, h: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; w * h];
    let (fx, fy) = (sw as f32 / w as f32, sh as f32 / h as f32);
    crate::ops::develop::color::par_each(&mut out, |i, o| {
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        *o = at(c, sw, sh, (x + 0.5) * fx - 0.5, (y + 0.5) * fy - 0.5);
    });
    out
}

fn at_image(a: &Image, x: f32, y: f32) -> [u8; 3] {
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(a.w - 1), (y0 + 1).min(a.h - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    std::array::from_fn(|k| {
        let p = |xx: usize, yy: usize| a.get(xx, yy)[k] as f32;
        let top = p(x0, y0) * (1.0 - tx) + p(x1, y0) * tx;
        let bottom = p(x0, y1) * (1.0 - tx) + p(x1, y1) * tx;
        (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8
    })
}

/// Loose watercolor's big washes and the drags of the brush across them,
/// as a picture (UX-416).
fn washes_and_drags(
    c: &[[f32; 3]],
    w: usize,
    h: usize,
    big: f32,
    loose: f32,
    strokes: f32,
    s: u32,
) -> Image {
    let (washes, _) = crate::ops::oil_paint::brushed(c, w, h, big, s);
    let soft: Vec<Vec<f32>> = (0..3)
        .map(|k| {
            let v: Vec<f32> = washes.iter().map(|q| q[k]).collect();
            crate::ops::oil_paint::blurred(&v, w, h, (big * 0.7 * loose).max(0.5))
        })
        .collect();
    let base: Vec<[f32; 3]> = washes
        .iter()
        .enumerate()
        .map(|(i, a)| std::array::from_fn(|k| a[k] + (soft[k][i] - a[k]) * 0.3 * loose))
        .collect();
    // The drags of the brush: bands up and down and across, each smearing
    // the washes along it.
    let len = (big * 10.0) as usize;
    let down = dragged(&base, w, h, len, false);
    let across = dragged(&base, w, h, len, true);
    let step = ((big / 3.0) as usize).clamp(1, 8);
    // A band fades in and out over a wide stretch of the noise: a steep
    // ramp gave each band straight, hard sides (owner, 2026-11-19).
    let band = |v: f32| {
        let t = (v / 0.35).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let bands_down = Field::new(w, h, step, |x, y| {
        band(fbm(x / (big * 2.5), y / (big * 18.0), 2, s ^ 0xd0))
    });
    let bands_across = Field::new(w, h, step, |x, y| {
        band(fbm(x / (big * 18.0), y / (big * 2.5), 2, s ^ 0xac))
    });
    let mut area = Image::new(w, h, [0; 3]);
    for (i, px) in area.px.iter_mut().enumerate() {
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        let a = strokes * bands_down.at(x, y);
        let b = strokes * 0.8 * bands_across.at(x, y);
        let q = base[i];
        let q: [f32; 3] = std::array::from_fn(|k| q[k] + (down[i][k] - q[k]) * a);
        *px = std::array::from_fn(|k| {
            let v = q[k] + (across[i][k] - q[k]) * b;
            (v * 255.0).round().clamp(0.0, 255.0) as u8
        });
    }
    area
}

/// Paints `roi` of `src` as a loose watercolor (UX-416): big washes with
/// the detail dissolved, straight drags of the brush across them, pigment
/// pooled unevenly, pale over the paper. Pixels outside `roi` are unchanged.
pub fn loose_watercolor(src: &Image, roi: Rect, p: &LooseParams) -> Image {
    loose_watercolor_at(src, roi, p, None)
}

/// [`loose_watercolor`]; `half` forces the washes at half size or not
/// (None: by the picture's size).
fn loose_watercolor_at(src: &Image, roi: Rect, p: &LooseParams, half: Option<bool>) -> Image {
    let mut out = src.clone();
    let Some((roi, w, h, c, r)) = crate::ops::oil_paint::prepared(src, roi, p.size, 150.0) else {
        return out;
    };
    let loose = p.looseness.min(100) as f32 / 100.0;
    let strokes = p.strokes.min(100) as f32 / 100.0;
    let light = p.lightness.min(100) as f32 / 100.0;
    let s = p.seed;
    // Big washes: the brush larger the looser, the detail dissolved.
    let big = r * (1.0 + 1.2 * loose);
    let half = half.unwrap_or(w * h > HALF_ABOVE);
    let area = if half {
        // UX-416: the washes and drags are tens of pixels wide; on a large
        // picture they are made on a copy half the size and enlarged (the
        // paper, edges and pooling below stay full size).
        let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
        let half = halved(&c, w, h);
        enlarged(
            &washes_and_drags(&half, hw, hh, big / 2.0, loose, strokes, s),
            hw,
            hh,
            w,
            h,
        )
    } else {
        washes_and_drags(&c, w, h, big, loose, strokes, s)
    };
    let step = ((big / 3.0) as usize).clamp(1, 8);
    let pools = Field::new(w, h, step, |x, y| {
        fbm(x / (big * 10.0), y / (big * 10.0), 3, s ^ 0x9001)
    });
    // Watercolor's paper, dried edges and wet bleeding over these washes.
    let wc = watercolor_washed_at(
        &area,
        area.rect(),
        &Params {
            size: (big * 0.5).round().max(2.0) as u32,
            wetness: 25,
            edges: 40,
            granulation: 30,
            paper: 50,
            seed: s,
        },
        half,
    );
    // Pale, and the pigment pooled: less of it overall, more or less of it
    // over wide areas (paper × transmission ^ amount), and even the darkest
    // wash lets some paper through.
    let paper_color = [0.985f32, 0.975, 0.95];
    for y in 0..h {
        for x in 0..w {
            let pool = 1.0 + 0.55 * pools.at(x as f32, y as f32);
            let amount = ((1.0 - 0.7 * light) * pool).max(0.05);
            let q = wc.get(x, y);
            let px: [u8; 3] = std::array::from_fn(|k| {
                let t = (q[k] as f32 / 255.0 / paper_color[k]).clamp(0.002, 1.0);
                // The darkest washes stay translucent: never all pigment.
                let v = paper_color[k] * (1.0 - (1.0 - t.powf(amount)) * (1.0 - 0.4 * light));
                (v * 255.0).round().clamp(0.0, 255.0) as u8
            });
            out.set(roi.x + x, roi.y + y, px);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dark disc on a light ground.
    fn disc() -> Image {
        let mut img = Image::new(160, 120, [250, 250, 250]);
        for y in 0..120 {
            for x in 0..160 {
                if (x as f32 - 80.0).hypot(y as f32 - 60.0) < 30.0 {
                    img.set(x, y, [40, 80, 160]);
                }
            }
        }
        img
    }

    /// The colors are the picture's own, the white ground is the paper,
    /// and the same seed paints the same.
    #[test]
    fn its_own_colors_on_white_paper() {
        let img = disc();
        let p = Params {
            wetness: 0,
            ..Default::default()
        };
        let out = watercolor(&img, img.rect(), &p);
        let mid = out.get(80, 60);
        assert!(mid[2] > mid[0] && mid[2] > 100, "{mid:?}");
        let ground = out.get(8, 8);
        assert!(ground.iter().all(|&v| v > 225), "{ground:?}");
        assert_eq!(out, watercolor(&img, img.rect(), &p));
    }

    /// Wet-in-wet bleeds the colors, not the drawing: a straight edge stays
    /// straight however wet.
    #[test]
    fn wetness_does_not_bend_the_picture() {
        let mut img = Image::new(240, 180, [235, 235, 235]);
        for y in 0..180 {
            for x in 0..120 {
                img.set(x, y, [60, 40, 30]);
            }
        }
        let p = Params {
            wetness: 100,
            granulation: 0,
            paper: 0,
            edges: 0,
            ..Default::default()
        };
        let out = watercolor(&img, img.rect(), &p);
        let luma = |q: [u8; 3]| q.iter().map(|&v| v as u32).sum::<u32>();
        // Along the edge, every row turns from dark to light within a few
        // pixels of x = 120.
        for y in (10..170).step_by(10) {
            let turn = (100..140).find(|&x| luma(out.get(x, y)) > 400).unwrap_or(0);
            assert!((114..=126).contains(&turn), "row {y}: the edge at {turn}");
        }
    }

    /// The dried edge of the disc is darker than its middle.
    #[test]
    fn the_edges_of_a_wash_are_darker() {
        let img = disc();
        let p = Params {
            wetness: 0,
            granulation: 0,
            paper: 0,
            edges: 100,
            ..Default::default()
        };
        let out = watercolor(&img, img.rect(), &p);
        let luma = |q: [u8; 3]| q.iter().map(|&v| v as u32).sum::<u32>();
        let edge = (0..360).step_by(30).map(|a| {
            let a = (a as f32).to_radians();
            luma(out.get(
                (80.0 + 27.0 * a.cos()) as usize,
                (60.0 + 27.0 * a.sin()) as usize,
            ))
        });
        let edge = edge.sum::<u32>() / 12;
        assert!(
            edge < luma(out.get(80, 60)),
            "{edge} vs {}",
            luma(out.get(80, 60))
        );
        let tiny = Image::new(1, 1, [9, 9, 9]);
        assert_eq!(watercolor(&tiny, tiny.rect(), &p).w, 1);
    }

    /// Loose watercolor (UX-416): paler than the picture, its fine detail
    /// dissolved, the same for the same seed, and nothing outside the area.
    #[test]
    fn loose_watercolor_is_pale_and_dissolves_detail() {
        let mut img = Image::new(200, 150, [90, 110, 150]);
        for y in 0..150 {
            for x in 0..200 {
                if (x / 3 + y / 3) % 2 == 0 {
                    img.set(x, y, [30, 40, 70]);
                }
            }
        }
        let roi = Rect {
            x: 0,
            y: 0,
            w: 160,
            h: 150,
        };
        let p = LooseParams {
            looseness: 80,
            lightness: 70,
            ..Default::default()
        };
        let out = loose_watercolor(&img, roi, &p);
        let luma = |q: [u8; 3]| q.iter().map(|&v| v as f32).sum::<f32>() / 3.0;
        let stats = |im: &Image| {
            let v: Vec<f32> = (20..130)
                .flat_map(|y| (20..140).map(move |x| (x, y)))
                .map(|(x, y)| luma(im.get(x, y)))
                .collect();
            let m = v.iter().sum::<f32>() / v.len() as f32;
            let var = v.iter().map(|a| (a - m) * (a - m)).sum::<f32>() / v.len() as f32;
            (m, var.sqrt())
        };
        let ((m0, sd0), (m1, sd1)) = (stats(&img), stats(&out));
        assert!(m1 > m0 + 40.0, "paler: {m0} -> {m1}");
        assert!(sd1 < sd0 * 0.4, "the checks dissolved: {sd0} -> {sd1}");
        assert_eq!(out, loose_watercolor(&img, roi, &p));
        for y in 0..150 {
            for x in 160..200 {
                assert_eq!(out.get(x, y), img.get(x, y));
            }
        }
        let tiny = Image::new(1, 1, [9, 9, 9]);
        assert_eq!(loose_watercolor(&tiny, tiny.rect(), &p).w, 1);
    }

    /// Lightness 0 leaves more pigment than Lightness 100.
    /// The drags of the brush fade in and out: their bands have no straight,
    /// hard sides (owner, 2026-11-19).
    #[test]
    fn the_drags_have_soft_sides() {
        // Horizontal stripes, so a drag down the picture changes it.
        let mut img = Image::new(320, 240, [0, 0, 0]);
        for y in 0..240 {
            for x in 0..320 {
                let v = if (y / 12) % 2 == 0 { 60 } else { 200 };
                img.set(x, y, [v, v, v]);
            }
        }
        let run = |strokes| {
            let p = LooseParams {
                size: 6,
                looseness: 50,
                strokes,
                lightness: 35,
                seed: 1,
            };
            loose_watercolor(&img, img.rect(), &p)
        };
        let (a, b) = (run(0), run(100));
        // How much the drags changed each pixel, and how sharply that
        // changes from one column to the next.
        let d = |x: usize, y: usize| a.get(x, y)[0] as f32 - b.get(x, y)[0] as f32;
        let mut jumps: Vec<f32> = Vec::new();
        for y in 0..240 {
            for x in 0..319 {
                jumps.push((d(x + 1, y) - d(x, y)).abs());
            }
        }
        jumps.sort_by(|p, q| p.total_cmp(q));
        // The steep ramp of 2026-11-18 left a 99th percentile of 41 here;
        // soft sides, about 21.
        let p99 = jumps[jumps.len() * 99 / 100];
        assert!(p99 < 30.0, "the drags have hard sides: {p99}");
    }

    #[test]
    fn lightness_shows_more_paper() {
        let img = disc();
        let at = |light| {
            let p = LooseParams {
                lightness: light,
                ..Default::default()
            };
            let q = loose_watercolor(&img, img.rect(), &p).get(80, 60);
            q.iter().map(|&v| v as u32).sum::<u32>()
        };
        assert!(at(100) > at(0) + 60, "{} vs {}", at(100), at(0));
    }

    /// UX-416: on a large picture the wide washes are made at half size and
    /// look as they do at full size (the paper and grain stay full size).
    #[test]
    fn loose_washes_at_half_size_look_the_same() {
        // Big shapes, an edge and some texture.
        let mut img = Image::new(480, 360, [0, 0, 0]);
        for y in 0..360 {
            for x in 0..480 {
                let sky = y < 150;
                let n = ((x * 7 + y * 13) % 17) as u8;
                img.set(
                    x,
                    y,
                    if sky {
                        [120 + n, 170 + n, 230]
                    } else if (x / 60 + y / 50) % 2 == 0 {
                        [200, 180 - n, 140]
                    } else {
                        [90 + n, 60, 40]
                    },
                );
            }
        }
        let p = LooseParams::default();
        let full = loose_watercolor_at(&img, img.rect(), &p, Some(false));
        let half = loose_watercolor_at(&img, img.rect(), &p, Some(true));
        let mean = full
            .px
            .iter()
            .zip(&half.px)
            .map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k]) as u32).max().unwrap())
            .sum::<u32>() as f64
            / full.px.len() as f64;
        assert!(mean < 5.0, "mean difference {mean}");
        // Small pictures keep the full-size path.
        assert_eq!(loose_watercolor(&img, img.rect(), &p), full);
    }
}
