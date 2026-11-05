//! Relight (UX-367): the picture lit again from another direction. The shape
//! of the scene comes from a depth estimate (a model's, or a depth map): its
//! slope gives each pixel a surface direction, and a light from a chosen
//! direction brightens the surfaces that face it and darkens the ones that
//! turn away, in a chosen color.
//!
//! A single photograph's depth is approximate, so this is a relight of the
//! shading and the color of the light, not a physical re-rendering: it casts
//! no shadows.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::wide_blurred;

pub struct Params {
    /// The direction the light comes from, degrees clockwise from the top
    /// of the picture (0: from above, 90: from the right).
    pub angle: i32,
    /// How high the light is, 0 (grazing) to 90 (straight on, from the
    /// viewer).
    pub height: i32,
    /// How strongly the new light shows, 0..100.
    pub strength: u32,
    /// How much the depth's relief is made of (steepness of the surfaces),
    /// 0..100.
    pub relief: u32,
    /// The light's color.
    pub color: [u8; 3],
}

/// The steepest a surface is made, as the rise over the run (1 is 45 degrees).
const SLOPE_LIMIT: f32 = 0.9;

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// `src` relit inside `roi`, with `near` (the depth estimate at the
/// picture's size: 1 nearest, 0 farthest).
pub fn relight(src: &Image, roi: Rect, near: &[f32], p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() || near.len() != src.w * src.h || p.strength == 0 {
        return out;
    }
    let (w, h) = (src.w, src.h);
    // The estimate's edges are soft: a halo spreads past an object's outline.
    // The picture's own edges sharpen them (a guided filter), then the
    // estimate is smoothed so that its noise is not texture.
    let guide: Vec<f32> = src
        .px
        .iter()
        .map(|c| (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) / 255.0)
        .collect();
    let snapped = crate::ops::develop::guided::guided_gray(
        &guide,
        near,
        w,
        h,
        (w.min(h) / 40).clamp(2, 24),
        1e-3,
    );
    let calm = wide_blurred(&snapped, w, h, (w.min(h) as f32 / 120.0).max(1.0));
    let steep = 0.5 + p.relief.min(100) as f32 / 100.0 * 7.0;
    let (a, e) = (
        (p.angle as f32).to_radians(),
        (p.height.clamp(0, 90) as f32).to_radians(),
    );
    // To the light: x right, y down, z toward the viewer.
    let to_light = normalize([a.sin() * e.cos(), -a.cos() * e.cos(), e.sin().max(0.05)]);
    let flat = to_light[2].max(0.2);
    let strength = p.strength.min(100) as f32 / 100.0;
    let tint = p.color.map(|v| v as f32 / 255.0);
    let at = |x: i64, y: i64| {
        calm[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize]
    };
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let (xi, yi) = (x as i64, y as i64);
            // A nearer surface rises toward the viewer: the normal leans away
            // from where it rises.
            let (gx, gy) = (
                (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5 * w as f32 * 0.02,
                (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5 * h as f32 * 0.02,
            );
            // A jump of depth between an object and what is behind it is no
            // slope of a surface: the slope is limited, softly, so that
            // outlines do not light up.
            let mag = gx.hypot(gy).max(1e-6);
            let slope = SLOPE_LIMIT * (mag * steep / SLOPE_LIMIT).tanh();
            let n = normalize([-gx / mag * slope, -gy / mag * slope, 1.0]);
            let lit = (n[0] * to_light[0] + n[1] * to_light[1] + n[2] * to_light[2]).max(0.0);
            // Relative to a flat surface facing the viewer.
            let rel = lit / flat;
            // Where the depth jumps (the edge of an object against what is
            // behind it) there is no surface to light: the effect fades out.
            let on_a_surface = 1.0 / (1.0 + (mag * steep / (2.5 * SLOPE_LIMIT)).powi(3));
            let strength = strength * on_a_surface;
            let gain = 1.0 + (rel - 1.0) * strength;
            let c = src.get(x, y).map(|v| v as f32 / 255.0);
            // The light's color shows where the light falls.
            let cast = (lit * strength).min(1.0);
            let px: [u8; 3] = std::array::from_fn(|i| {
                let v = c[i] * gain.max(0.0) * (1.0 + (tint[i] - 1.0) * cast);
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            });
            out.set(x, y, px);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A smooth round bump in the middle of a flat gray picture, as a depth
    /// estimate: 1 at the top of the bump (nearest), 0 around it.
    fn bump(w: usize, h: usize) -> Vec<f32> {
        let (cx, cy, r) = (w as f32 / 2.0, h as f32 / 2.0, w.min(h) as f32 * 0.4);
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 - cx, (i / w) as f32 - cy);
                let d = (x * x + y * y).sqrt() / r;
                if d >= 1.0 { 0.0 } else { (1.0 - d * d).sqrt() }
            })
            .collect()
    }

    fn gray(w: usize, h: usize) -> Image {
        Image::new(w, h, [128; 3])
    }

    fn whole(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    fn lit_from(angle: i32) -> Params {
        Params {
            angle,
            height: 35,
            strength: 100,
            relief: 70,
            color: [255, 255, 255],
        }
    }

    fn lum(c: [u8; 3]) -> i32 {
        c[0] as i32 + c[1] as i32 + c[2] as i32
    }

    /// Light from the left brightens the left slope of a bump and darkens
    /// the right; from the right it is the other way round.
    #[test]
    fn the_surface_facing_the_light_is_brightened() {
        let (w, h) = (120, 120);
        let (img, depth) = (gray(w, h), bump(w, h));
        let left = relight(&img, whole(&img), &depth, &lit_from(270));
        assert!(
            lum(left.get(35, 60)) > lum(left.get(85, 60)) + 60,
            "{:?} {:?}",
            left.get(35, 60),
            left.get(85, 60)
        );
        let right = relight(&img, whole(&img), &depth, &lit_from(90));
        assert!(lum(right.get(85, 60)) > lum(right.get(35, 60)) + 60);
        // From above: the top slope.
        let top = relight(&img, whole(&img), &depth, &lit_from(0));
        assert!(lum(top.get(60, 35)) > lum(top.get(60, 85)) + 60);
        // The flat ground far from the bump is as it was.
        assert!(
            (lum(left.get(5, 5)) - lum(img.get(5, 5))).abs() <= 3,
            "{:?}",
            left.get(5, 5)
        );
    }

    /// No strength changes nothing, and strength scales the effect.
    #[test]
    fn strength_scales_the_effect() {
        let (w, h) = (100, 100);
        let (img, depth) = (gray(w, h), bump(w, h));
        let mut p = lit_from(270);
        p.strength = 0;
        assert_eq!(relight(&img, whole(&img), &depth, &p), img);
        p.strength = 40;
        let weak = relight(&img, whole(&img), &depth, &p);
        p.strength = 100;
        let strong = relight(&img, whole(&img), &depth, &p);
        let gap = |o: &Image| lum(o.get(30, 50)) - lum(o.get(70, 50));
        assert!(gap(&strong) > gap(&weak) && gap(&weak) > 10);
    }

    /// The relief makes the surfaces steeper, and the light's color tints the
    /// surfaces it falls on.
    #[test]
    fn relief_and_the_color_of_the_light() {
        let (w, h) = (100, 100);
        let (img, depth) = (gray(w, h), bump(w, h));
        let mut p = lit_from(270);
        p.relief = 10;
        let flat = relight(&img, whole(&img), &depth, &p);
        p.relief = 100;
        let steep = relight(&img, whole(&img), &depth, &p);
        let gap = |o: &Image| (lum(o.get(30, 50)) - lum(o.get(70, 50))).abs();
        assert!(gap(&steep) > gap(&flat));
        p.relief = 70;
        p.color = [255, 140, 60];
        let warm = relight(&img, whole(&img), &depth, &p).get(30, 50);
        assert!(warm[0] > warm[2] + 30, "an orange light: {warm:?}");
    }

    /// The area limits it; a depth of the wrong size is not used.
    #[test]
    fn the_area_and_a_wrong_depth() {
        let (w, h) = (100, 100);
        let (img, depth) = (gray(w, h), bump(w, h));
        let part = Rect {
            x: 0,
            y: 0,
            w: 50,
            h: 100,
        };
        let half = relight(&img, part, &depth, &lit_from(270));
        assert_eq!(half.get(70, 50), img.get(70, 50), "outside the area");
        assert_ne!(half.get(30, 50), img.get(30, 50));
        assert_eq!(
            relight(&img, whole(&img), &depth[..50], &lit_from(270)),
            img
        );
    }

    /// Through the catalog with a depth map as the source (a model needs no
    /// other image; the map does, in words).
    #[test]
    fn it_runs_through_the_catalog_with_a_depth_map() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let (w, h) = (100, 100);
        let img = gray(w, h);
        let mut map = Image::new(w, h, [0; 3]);
        for (i, d) in bump(w, h).iter().enumerate() {
            let v = (d * 255.0) as u8;
            map.set(i % w, i / w, [v; 3]);
        }
        let mut images = Images::new();
        images.insert("depth".into(), map);
        let op = catalog::find("relight").unwrap();
        let params = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };
        let lit = catalog::run(
            op,
            &params(
                json!({"source": "depth_map", "depth_map": "depth", "angle": -90, "height": 35}),
            ),
            &img,
            None,
            &images,
        )
        .unwrap();
        assert!(lum(lit.get(30, 50)) > lum(lit.get(70, 50)) + 40);
        // White far instead of near flips the surfaces: the light seems to come
        // from the other side.
        let flipped = catalog::run(
            op,
            &params(json!({"source": "depth_map", "depth_map": "depth", "white_is": "far", "angle": -90, "height": 35})),
            &img,
            None,
            &images,
        )
        .unwrap();
        assert!(lum(flipped.get(30, 50)) < lum(flipped.get(70, 50)));
        let e = catalog::run(
            op,
            &params(json!({"source": "depth_map"})),
            &img,
            None,
            &images,
        )
        .unwrap_err();
        assert!(e.contains("depth_map"), "{e}");
        assert_eq!(catalog::schema(op)["required"], json!([]));
    }
}
