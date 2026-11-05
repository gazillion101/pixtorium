//! Depth blur (UX-361): a background blur that grows with distance from the
//! plane in focus, as a phone's portrait mode makes it. The depth comes from
//! a simple model of the scene (a ground that recedes up the picture, or a
//! subject in the middle with the rest behind it) or from a depth map, a
//! grayscale picture; no depth model runs here.
//!
//! The blur is a few blurred copies of the picture, each of a larger radius,
//! mixed per pixel by how far from focus that pixel's depth is. Bright
//! highlights weigh more in the blur, so that they bloom into the soft discs
//! a lens makes (bokeh).

use crate::core::{Image, Rect};
use crate::ops::oil_paint::wide_blurred;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// Far at the top, near at the bottom.
    Ground,
    /// A subject in the middle: the farther from the middle, the farther
    /// back.
    Center,
    /// From a grayscale picture.
    Map { white_is_near: bool },
    /// From a depth estimate (`Params::plane`), such as a model's.
    Model,
}

pub struct Params {
    pub depth: Depth,
    /// The depth map (for `Depth::Map`), any size.
    pub map: Option<Image>,
    /// The depth of every pixel, 0 near to 1 far, at the picture's size (for
    /// `Depth::Model`).
    pub plane: Option<Vec<f32>>,
    /// The depth in focus, 0 (near) to 100 (far).
    pub focus: u32,
    /// How much depth around the focus stays sharp, 0..100.
    pub range: u32,
    /// The biggest blur, 0..100 (percent of 1/20 of the picture's short side).
    pub amount: u32,
    /// How much highlights bloom, 0..100.
    pub bokeh: u32,
}

const LEVELS: usize = 6;

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The depth plane of the area `roi` of a picture of `w` x `h`: 0 near, 1 far.
fn depth_plane(p: &Params, w: usize, h: usize, roi: Rect) -> Vec<f32> {
    let map = p.map.as_ref().map(|m| {
        if (m.w, m.h) == (w, h) {
            m.clone()
        } else {
            crate::ops::transform::resize(m, w, h)
        }
    });
    let mut out = Vec::with_capacity(roi.w * roi.h);
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let d = match (p.depth, &map) {
                (Depth::Ground, _) => 1.0 - (y as f32 + 0.5) / h as f32,
                (Depth::Center, _) => {
                    let (dx, dy) = (
                        (x as f32 + 0.5) / w as f32 - 0.5,
                        (y as f32 + 0.5) / h as f32 - 0.5,
                    );
                    ((dx * dx * 1.2 + dy * dy).sqrt() * 1.6).clamp(0.0, 1.0)
                }
                (Depth::Map { white_is_near }, Some(m)) => {
                    let g = m.get(x, y);
                    let v =
                        (0.299 * g[0] as f32 + 0.587 * g[1] as f32 + 0.114 * g[2] as f32) / 255.0;
                    if white_is_near { 1.0 - v } else { v }
                }
                (Depth::Map { .. }, None) => 0.5,
                (Depth::Model, _) => p
                    .plane
                    .as_ref()
                    .and_then(|d| d.get(y * w + x))
                    .copied()
                    .unwrap_or(0.5),
            };
            out.push(d);
        }
    }
    out
}

/// `src` with the blur by depth inside `roi`.
pub fn depth_blur(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() || p.amount == 0 {
        return out;
    }
    let (w, h) = (roi.w, roi.h);
    let depth = depth_plane(p, src.w, src.h, roi);
    let area = src.crop(roi);
    let widest = p.amount.min(100) as f32 / 100.0 * (src.w.min(src.h) as f32 / 20.0);
    let focus = p.focus.min(100) as f32 / 100.0;
    let half = p.range.min(100) as f32 / 200.0;
    // Highlights weigh more in the blur.
    let bokeh = p.bokeh.min(100) as f32 / 100.0 * 6.0;
    let weight: Vec<f32> = area
        .px
        .iter()
        .map(|c| {
            let l = (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) / 255.0;
            1.0 + bokeh * smoothstep(0.7, 1.0, l)
        })
        .collect();
    // The blurred copies: level 0 is the picture itself.
    let mut levels: Vec<[Vec<f32>; 4]> = Vec::new();
    for k in 0..LEVELS {
        let sigma = widest * k as f32 / (LEVELS - 1) as f32;
        let planes: [Vec<f32>; 4] = std::array::from_fn(|ch| {
            let v: Vec<f32> = if ch == 3 {
                weight.clone()
            } else {
                area.px
                    .iter()
                    .zip(&weight)
                    .map(|(c, wt)| c[ch] as f32 / 255.0 * wt)
                    .collect()
            };
            if sigma < 0.5 {
                v
            } else {
                wide_blurred(&v, w, h, sigma)
            }
        });
        levels.push(planes);
    }
    for i in 0..w * h {
        // How far from the focus this pixel is, past the sharp range.
        let away = ((depth[i] - focus).abs() - half).max(0.0) / (1.0 - half).max(0.05);
        let t = (away * 1.6).clamp(0.0, 1.0) * (LEVELS - 1) as f32;
        let (k0, f) = (t.floor() as usize, t.fract());
        let k1 = (k0 + 1).min(LEVELS - 1);
        let px: [u8; 3] = std::array::from_fn(|ch| {
            let at = |k: usize| levels[k][ch][i] / levels[k][3][i].max(1e-6);
            ((at(k0) * (1.0 - f) + at(k1) * f).clamp(0.0, 1.0) * 255.0).round() as u8
        });
        out.set(roi.x + i % w, roi.y + i / w, px);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Black and white vertical stripes, so blur shows as a loss of contrast.
    fn stripes(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let v = if (x / 2) % 2 == 0 { 230 } else { 20 };
                img.set(x, y, [v; 3]);
            }
        }
        img
    }

    fn contrast(img: &Image, y: usize) -> i32 {
        let row: Vec<i32> = (0..img.w).map(|x| img.get(x, y)[0] as i32).collect();
        row.iter().max().unwrap() - row.iter().min().unwrap()
    }

    fn params(depth: Depth, focus: u32) -> Params {
        Params {
            depth,
            map: None,
            plane: None,
            focus,
            range: 10,
            amount: 80,
            bokeh: 0,
        }
    }

    fn whole(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    /// The ground model: what is in focus stays sharp, and the blur grows
    /// away from it (here the far top is the most blurred).
    #[test]
    fn the_blur_grows_with_distance_from_the_focus() {
        let img = stripes(120, 100);
        // Focus on the near bottom (depth 0).
        let out = depth_blur(&img, whole(&img), &params(Depth::Ground, 0));
        let (near, mid, far) = (contrast(&out, 96), contrast(&out, 50), contrast(&out, 3));
        assert!(near >= 200, "the focus plane stays sharp: {near}");
        assert!(mid < near && far < mid, "{near} > {mid} > {far}");
        assert!(far < 120, "the far top is blurred: {far}");
    }

    /// Focus on the far distance and the near ground blurs instead.
    #[test]
    fn the_focus_can_be_set_far() {
        let img = stripes(120, 100);
        let out = depth_blur(&img, whole(&img), &params(Depth::Ground, 100));
        assert!(contrast(&out, 2) > contrast(&out, 97) + 60);
    }

    /// The center model keeps the middle sharp and blurs the corners.
    #[test]
    fn a_subject_in_the_middle_stays_sharp() {
        let img = stripes(120, 100);
        let out = depth_blur(&img, whole(&img), &params(Depth::Center, 0));
        assert!(
            contrast(&out, 50) > contrast(&out, 3),
            "{} {}",
            contrast(&out, 50),
            contrast(&out, 3)
        );
        let corner: i32 = (0..20).map(|x| out.get(x, 2)[0] as i32).max().unwrap()
            - (0..20).map(|x| out.get(x, 2)[0] as i32).min().unwrap();
        assert!(corner < 150);
    }

    /// A depth map: a white left half (near) and a black right half (far),
    /// focus near: the right half blurs; flipping which is near flips it.
    #[test]
    fn a_depth_map_decides_what_is_blurred() {
        let img = stripes(120, 60);
        let mut map = Image::new(120, 60, [0; 3]);
        for y in 0..60 {
            for x in 0..60 {
                map.set(x, y, [255; 3]);
            }
        }
        let mut p = params(
            Depth::Map {
                white_is_near: true,
            },
            0,
        );
        p.map = Some(map.clone());
        let out = depth_blur(&img, whole(&img), &p);
        let at = |img: &Image, x0: usize| {
            let v: Vec<i32> = (x0..x0 + 20).map(|x| img.get(x, 30)[0] as i32).collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        assert!(
            at(&out, 10) > at(&out, 90) + 80,
            "{} {}",
            at(&out, 10),
            at(&out, 90)
        );
        p.depth = Depth::Map {
            white_is_near: false,
        };
        let flipped = depth_blur(&img, whole(&img), &p);
        assert!(at(&flipped, 90) > at(&flipped, 10) + 80);
    }

    /// Bright points bloom into discs with bokeh, and the area limits the
    /// change; no amount changes nothing.
    #[test]
    fn highlights_bloom_and_the_area_limits() {
        let mut img = Image::new(80, 80, [10; 3]);
        img.set(40, 8, [255; 3]);
        let mut p = params(Depth::Ground, 0);
        p.bokeh = 0;
        let plain = depth_blur(&img, whole(&img), &p);
        p.bokeh = 100;
        let bloomed = depth_blur(&img, whole(&img), &p);
        assert!(
            bloomed.get(40, 8)[0] > plain.get(40, 8)[0],
            "the highlight holds its brightness"
        );
        let part = Rect {
            x: 0,
            y: 0,
            w: 40,
            h: 80,
        };
        let half = depth_blur(&img, part, &p);
        assert_eq!(half.get(60, 8), img.get(60, 8), "outside the area");
        p.amount = 0;
        assert_eq!(depth_blur(&img, whole(&img), &p), img);
    }
    /// A depth estimate (what a model gives) decides what is blurred as a
    /// depth map does: near stays sharp, far blurs.
    #[test]
    fn a_depth_estimate_decides_what_is_blurred() {
        let img = stripes(120, 60);
        // Far on the left, near on the right.
        let plane: Vec<f32> = (0..120 * 60)
            .map(|i| 1.0 - (i % 120) as f32 / 119.0)
            .collect();
        let mut p = params(Depth::Model, 0);
        p.plane = Some(plane);
        let out = depth_blur(&img, whole(&img), &p);
        let range = |img: &Image, x0: usize| {
            let v: Vec<i32> = (x0..x0 + 16).map(|x| img.get(x, 30)[0] as i32).collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        assert!(
            range(&out, 100) > range(&out, 4) + 80,
            "{} {}",
            range(&out, 100),
            range(&out, 4)
        );
        // Without an estimate nothing is known: the middle depth for all.
        p.plane = None;
        let none = depth_blur(&img, whole(&img), &p);
        assert_eq!(range(&none, 4), range(&none, 100));
    }

    /// Depth blur runs through the catalog: the models need no other image,
    /// the depth map source asks for one in words.
    #[test]
    fn it_runs_through_the_catalog() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let op = catalog::find("depth_blur").unwrap();
        let params = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };
        let img = stripes(80, 60);
        let mut images = Images::new();
        let mut map = Image::new(80, 60, [255; 3]);
        for y in 0..60 {
            for x in 40..80 {
                map.set(x, y, [0; 3]);
            }
        }
        images.insert("map".into(), map);
        for d in ["ground", "center"] {
            let out = catalog::run(op, &params(json!({"depth": d})), &img, None, &images).unwrap();
            assert_ne!(out, img, "{d}");
        }
        let e = catalog::run(
            op,
            &params(json!({"depth": "depth_map"})),
            &img,
            None,
            &images,
        )
        .unwrap_err();
        assert!(e.contains("depth_map"), "{e}");
        let out = catalog::run(
            op,
            &params(json!({"depth": "depth_map", "depth_map": "map"})),
            &img,
            None,
            &images,
        )
        .unwrap();
        assert_ne!(out, img);
        assert_eq!(catalog::schema(op)["required"], json!([]));
    }
}
