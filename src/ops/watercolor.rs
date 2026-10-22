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
    let (washes, _) = crate::ops::oil_paint::brushed(&c, w, h, r, s);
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
}
