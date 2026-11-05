//! Graduated filter (UX-364): an adjustment that fades across the picture
//! along a line (a darker sky, a warmer foreground) or from a point out (a
//! spotlight or a vignette), in one step: the mask is the gradient and it
//! carries exposure, contrast, color richness, warmth and a color tint.

use crate::core::{Image, Rect, Rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Linear,
    Radial,
}

pub struct Params {
    pub shape: Shape,
    /// Linear: the direction in which the effect is strongest, degrees
    /// clockwise from up (0: strongest at the top, fading downward).
    pub angle: i32,
    /// Where the fade is half done, % of the way from the strongest edge
    /// (linear) or of the radius (radial).
    pub position: u32,
    /// How wide the fade is, %.
    pub feather: u32,
    /// Radial: the center, % of the width and height.
    pub center: (u32, u32),
    /// Radial: the effect outside the circle instead of inside it.
    pub invert: bool,
    /// Exposure change in stops times 100 (-200..200).
    pub exposure: i32,
    pub contrast: i32,
    pub saturation: i32,
    /// Cool (negative) to warm (positive).
    pub warmth: i32,
    pub tint: Rgb,
    /// How much of the tint, %.
    pub tint_amount: u32,
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The share of the effect at a pixel, 0..1.
fn mask(p: &Params, w: usize, h: usize, x: usize, y: usize) -> f32 {
    let pos = p.position.min(100) as f32 / 100.0;
    let half = (p.feather.min(100) as f32 / 100.0 / 2.0).max(0.002);
    let (fx, fy) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
    match p.shape {
        Shape::Linear => {
            let a = (p.angle as f32).to_radians();
            // Toward the strongest edge: angle 0 is up.
            let (dx, dy) = (a.sin(), -a.cos());
            let (px, py) = ((fx - 0.5) * w as f32, (fy - 0.5) * h as f32);
            let extent = (w as f32 * dx.abs() + h as f32 * dy.abs()).max(1.0);
            let s = 0.5 - (px * dx + py * dy) / extent;
            1.0 - smoothstep(pos - half, pos + half, s)
        }
        Shape::Radial => {
            let (cx, cy) = (
                p.center.0.min(100) as f32 / 100.0,
                p.center.1.min(100) as f32 / 100.0,
            );
            let (px, py) = ((fx - cx) * w as f32, (fy - cy) * h as f32);
            let reach = (w as f32).hypot(h as f32) / 2.0;
            let r = px.hypot(py) / reach.max(1.0);
            let inside = 1.0 - smoothstep(pos - half, pos + half, r);
            if p.invert { 1.0 - inside } else { inside }
        }
    }
}

fn to_linear(v: f32) -> f32 {
    v.powf(2.2)
}

fn to_srgb(v: f32) -> f32 {
    v.max(0.0).powf(1.0 / 2.2)
}

/// The adjusted color of one pixel (floats 0..1).
fn adjust(c: [f32; 3], p: &Params) -> [f32; 3] {
    let stops = p.exposure as f32 / 100.0;
    let gain = 2.0f32.powf(stops);
    let mut e: [f32; 3] = std::array::from_fn(|i| to_srgb(to_linear(c[i]) * gain));
    let k = 1.0 + p.contrast as f32 / 100.0;
    e = e.map(|v| 0.5 + (v - 0.5) * k);
    let l = 0.299 * e[0] + 0.587 * e[1] + 0.114 * e[2];
    let s = 1.0 + p.saturation as f32 / 100.0;
    e = e.map(|v| l + (v - l) * s);
    let t = p.warmth as f32 / 100.0 * 0.18;
    e = [e[0] * (1.0 + t), e[1], e[2] * (1.0 - t)];
    let a = p.tint_amount.min(100) as f32 / 100.0;
    if a > 0.0 {
        let col = p.tint.map(|v| v as f32 / 255.0);
        e = std::array::from_fn(|i| e[i] * (1.0 - a) + (e[i] * col[i] * 2.0).min(1.0) * a);
    }
    e.map(|v| v.clamp(0.0, 1.0))
}

/// `src` with the filter inside `roi`.
pub fn graduated(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let m = mask(p, src.w, src.h, x, y);
            if m <= 0.002 {
                continue;
            }
            let c = src.get(x, y).map(|v| v as f32 / 255.0);
            let a = adjust(c, p);
            out.set(
                x,
                y,
                std::array::from_fn(|i| {
                    ((c[i] + (a[i] - c[i]) * m).clamp(0.0, 1.0) * 255.0).round() as u8
                }),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(w: usize, h: usize) -> Image {
        Image::new(w, h, [140, 140, 140])
    }

    fn whole(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    fn base() -> Params {
        Params {
            shape: Shape::Linear,
            angle: 0,
            position: 50,
            feather: 40,
            center: (50, 50),
            invert: false,
            exposure: -100,
            contrast: 0,
            saturation: 0,
            warmth: 0,
            tint: [255, 128, 0],
            tint_amount: 0,
        }
    }

    /// Angle 0 darkens the top, fades through the middle, and leaves the
    /// bottom alone.
    #[test]
    fn a_linear_filter_fades_from_the_chosen_edge() {
        let img = gray(60, 100);
        let out = graduated(&img, whole(&img), &base());
        let v = |y: usize| out.get(30, y)[0];
        assert!(v(2) < 110, "darkest at the top: {}", v(2));
        assert!(
            v(2) < v(50) && v(50) < v(97),
            "{} {} {}",
            v(2),
            v(50),
            v(97)
        );
        assert_eq!(v(97), 140, "the far edge is untouched");
        // The middle of the fade is at the position: half the effect there.
        let mid = (140 - v(50)) as f32 / (140 - v(2)) as f32;
        assert!((0.3..0.7).contains(&mid), "{mid}");
    }

    /// The angle turns it: 180 darkens the bottom, 90 the right.
    #[test]
    fn the_angle_turns_the_filter() {
        let img = gray(100, 100);
        let mut p = base();
        p.angle = 180;
        let down = graduated(&img, whole(&img), &p);
        assert!(down.get(50, 97)[0] < down.get(50, 3)[0]);
        p.angle = 90;
        let right = graduated(&img, whole(&img), &p);
        assert!(right.get(97, 50)[0] < right.get(3, 50)[0]);
        assert_eq!(right.get(3, 50)[0], 140);
    }

    /// The position moves the fade and the feather widens it.
    #[test]
    fn position_and_feather() {
        let img = gray(60, 100);
        let mut p = base();
        p.position = 20;
        let high = graduated(&img, whole(&img), &p);
        p.position = 80;
        let low = graduated(&img, whole(&img), &p);
        assert!(
            low.get(30, 60)[0] < high.get(30, 60)[0],
            "a lower fade darkens more of the picture"
        );
        p.feather = 0;
        let hard = graduated(&img, whole(&img), &p);
        let step = (30..95)
            .filter(|&y| hard.get(30, y)[0] != hard.get(30, y - 1)[0])
            .count();
        assert!(step <= 4, "a hard edge changes at few rows: {step}");
    }

    /// A radial filter works from the center out; inverted, from the edge in.
    #[test]
    fn a_radial_filter_and_its_inverse() {
        let img = gray(100, 100);
        let mut p = base();
        p.shape = Shape::Radial;
        p.position = 30;
        p.feather = 30;
        p.exposure = 100;
        let spot = graduated(&img, whole(&img), &p);
        assert!(spot.get(50, 50)[0] > 170 && spot.get(2, 2)[0] == 140);
        p.invert = true;
        p.exposure = -100;
        let vignette = graduated(&img, whole(&img), &p);
        assert!(vignette.get(2, 2)[0] < 110 && vignette.get(50, 50)[0] == 140);
        // The center can move.
        p.invert = false;
        p.exposure = 100;
        p.center = (10, 10);
        let moved = graduated(&img, whole(&img), &p);
        assert!(moved.get(10, 10)[0] > 170 && moved.get(90, 90)[0] == 140);
    }

    /// Warmth, tint, color richness and contrast each change the color where
    /// the filter is strong, and only there.
    #[test]
    fn warmth_tint_saturation_and_contrast() {
        let img = Image::new(60, 100, [120, 140, 100]);
        let mut p = base();
        p.exposure = 0;
        p.warmth = 100;
        let warm = graduated(&img, whole(&img), &p).get(30, 2);
        assert!(warm[0] > 120 && warm[2] < 100, "{warm:?}");
        assert_eq!(
            graduated(&img, whole(&img), &p).get(30, 97),
            [120, 140, 100]
        );
        p.warmth = 0;
        p.tint_amount = 100;
        let tinted = graduated(&img, whole(&img), &p).get(30, 2);
        assert!(tinted[0] > tinted[2] + 40, "an orange tint: {tinted:?}");
        p.tint_amount = 0;
        p.saturation = -100;
        let g = graduated(&img, whole(&img), &p).get(30, 2);
        assert!((g[0] as i32 - g[2] as i32).abs() < 4, "{g:?}");
        p.saturation = 0;
        p.contrast = 100;
        let c = graduated(&img, whole(&img), &p).get(30, 2);
        assert!(c[1] > 140 || c[2] < 100);
    }

    /// No change at all is the same picture, and the area limits it.
    #[test]
    fn nothing_to_do_and_the_area() {
        let img = gray(60, 60);
        let mut p = base();
        p.exposure = 0;
        assert_eq!(graduated(&img, whole(&img), &p), img);
        p.exposure = -100;
        let part = Rect {
            x: 0,
            y: 30,
            w: 60,
            h: 30,
        };
        let out = graduated(&img, part, &p);
        assert_eq!(out.get(30, 2), img.get(30, 2), "outside the area");
    }

    /// It runs through the catalog as the panel and agents use it.
    #[test]
    fn it_runs_through_the_catalog() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let op = catalog::find("graduated_filter").unwrap();
        let params = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };
        let img = gray(60, 100);
        let out = catalog::run(
            op,
            &params(json!({"exposure": -100})),
            &img,
            None,
            &Images::new(),
        )
        .unwrap();
        assert!(out.get(30, 2)[0] < img.get(30, 2)[0]);
        let radial = catalog::run(
            op,
            &params(json!({"shape": "radial", "exposure": 100})),
            &img,
            None,
            &Images::new(),
        )
        .unwrap();
        assert!(radial.get(30, 50)[0] > 140);
    }
}
