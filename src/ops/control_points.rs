//! Local control points (UX-363): points placed on the picture, each
//! adjusting brightness, contrast, color richness and structure (fine
//! detail) in the area around it, by distance and by how much a pixel's
//! color is like the color at the point, so that a point on a face
//! adjusts the face and not the wall behind it.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::wide_blurred;

/// A point and the size of its area.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    /// The radius where its effect has faded away, pixels.
    pub r: f32,
}

pub struct Params {
    /// Brightness change, -100..100 (about one stop at the ends).
    pub brightness: i32,
    /// Contrast change, -100..100.
    pub contrast: i32,
    /// Color richness change, -100..100.
    pub saturation: i32,
    /// Fine detail, -100..100: positive sharpens, negative smooths.
    pub structure: i32,
    /// How much only colors like the point's are affected, 0..100.
    pub color_match: u32,
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// The mean color of the picture around a point (a small disc).
fn reference(src: &Image, p: Point) -> [f32; 3] {
    let rad = (p.r * 0.12).clamp(1.0, 12.0) as i64;
    let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
    for dy in -rad..=rad {
        for dx in -rad..=rad {
            if dx * dx + dy * dy > rad * rad {
                continue;
            }
            let (x, y) = (p.x as i64 + dx, p.y as i64 + dy);
            if x < 0 || y < 0 || x >= src.w as i64 || y >= src.h as i64 {
                continue;
            }
            let c = src.get(x as usize, y as usize);
            for i in 0..3 {
                sum[i] += c[i] as f32 / 255.0;
            }
            n += 1.0;
        }
    }
    if n == 0.0 {
        [0.5; 3]
    } else {
        sum.map(|v| v / n)
    }
}

/// `src` with the adjustment made around each of `points`, inside `roi`.
pub fn control_points(src: &Image, roi: Rect, points: &[Point], p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() || points.is_empty() {
        return out;
    }
    let (w, h) = (src.w, src.h);
    let refs: Vec<[f32; 3]> = points.iter().map(|q| reference(src, *q)).collect();
    // The fine detail: the picture less its own blur, per channel.
    let detail: Option<[Vec<f32>; 3]> = (p.structure != 0).then(|| {
        std::array::from_fn(|ch| {
            let v: Vec<f32> = src.px.iter().map(|c| c[ch] as f32 / 255.0).collect();
            let b = wide_blurred(&v, w, h, 2.5);
            v.iter().zip(&b).map(|(a, b)| a - b).collect()
        })
    });
    let exposure = 2.0f32.powf(p.brightness as f32 / 100.0);
    let contrast = 1.0 + p.contrast as f32 / 100.0;
    let color = p.color_match.min(100) as f32 / 100.0;
    // The color distance that still counts as alike: wide with no matching,
    // narrow with a lot.
    let sigma = 0.45 - 0.36 * color;
    for y in roi.y..roi.y + roi.h {
        for x in roi.x..roi.x + roi.w {
            let i = y * w + x;
            let orig = src.px[i].map(|v| v as f32 / 255.0);
            let mut c = orig;
            for (q, rf) in points.iter().zip(&refs) {
                let d = ((x as f32 - q.x).powi(2) + (y as f32 - q.y).powi(2)).sqrt();
                let near = 1.0 - smoothstep(q.r * 0.35, q.r, d);
                if near <= 0.0 {
                    continue;
                }
                let dc = ((orig[0] - rf[0]).powi(2)
                    + (orig[1] - rf[1]).powi(2)
                    + (orig[2] - rf[2]).powi(2))
                .sqrt();
                let alike = (-(dc * dc) / (2.0 * sigma * sigma)).exp();
                let k = near * (1.0 - color + color * alike);
                if k <= 0.003 {
                    continue;
                }
                // Brightness, then contrast about the point's own lightness,
                // then color richness.
                let pivot = luma(*rf);
                let mut e: [f32; 3] = std::array::from_fn(|ch| c[ch] * exposure);
                e = std::array::from_fn(|ch| pivot + (e[ch] - pivot) * contrast);
                let l = luma(e);
                let sat = 1.0 + p.saturation as f32 / 100.0;
                e = std::array::from_fn(|ch| l + (e[ch] - l) * sat);
                if let Some(d) = &detail {
                    let amount = p.structure as f32 / 100.0 * 1.5;
                    e = std::array::from_fn(|ch| e[ch] + d[ch][i] * amount);
                }
                for ch in 0..3 {
                    c[ch] += (e[ch].clamp(0.0, 1.0) - c[ch]) * k;
                }
            }
            out.set(x, y, c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Left half warm gray, right half blue; the point is on the left.
    fn scene() -> Image {
        let mut img = Image::new(120, 60, [150, 140, 130]);
        for y in 0..60 {
            for x in 60..120 {
                img.set(x, y, [40, 70, 160]);
            }
        }
        img
    }

    fn whole(img: &Image) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        }
    }

    fn params(brightness: i32) -> Params {
        Params {
            brightness,
            contrast: 0,
            saturation: 0,
            structure: 0,
            color_match: 0,
        }
    }

    const PT: Point = Point {
        x: 30.0,
        y: 30.0,
        r: 40.0,
    };

    fn lum(c: [u8; 3]) -> f32 {
        0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32
    }

    /// Brightness acts at the point, fades with distance, and is nothing far
    /// away.
    #[test]
    fn the_effect_is_strongest_at_the_point_and_fades() {
        let img = scene();
        let out = control_points(&img, whole(&img), &[PT], &params(60));
        let gain = |x: usize, y: usize| lum(out.get(x, y)) - lum(img.get(x, y));
        assert!(gain(30, 30) > 25.0, "{}", gain(30, 30));
        assert!(gain(30, 30) > gain(55, 30), "fades");
        assert!(gain(55, 30) >= 0.0);
        assert_eq!(out.get(115, 5), img.get(115, 5), "far away");
        let dark = control_points(&img, whole(&img), &[PT], &params(-60));
        assert!(lum(dark.get(30, 30)) < lum(img.get(30, 30)) - 20.0);
    }

    /// With color matching the point adjusts what is like its color and
    /// leaves the unlike neighbor alone, even inside its radius.
    #[test]
    fn color_matching_leaves_unlike_colors_alone() {
        let img = scene();
        let big = Point {
            x: 50.0,
            y: 30.0,
            r: 60.0,
        };
        let mut p = params(60);
        let plain = control_points(&img, whole(&img), &[big], &p);
        p.color_match = 100;
        let matched = control_points(&img, whole(&img), &[big], &p);
        // (66, 30) is blue and within the radius.
        let g = |o: &Image| lum(o.get(66, 30)) - lum(img.get(66, 30));
        assert!(
            g(&plain) > 8.0,
            "without matching the blue brightens too: {}",
            g(&plain)
        );
        assert!(
            g(&matched) < 2.0,
            "with matching it does not: {}",
            g(&matched)
        );
        assert!(
            lum(matched.get(45, 30)) > lum(img.get(45, 30)) + 15.0,
            "the warm gray still does"
        );
    }

    /// Saturation, contrast and structure each work.
    #[test]
    fn saturation_contrast_and_structure() {
        let img = scene();
        let spread = |c: [u8; 3]| c.iter().max().unwrap() - c.iter().min().unwrap();
        let mut p = params(0);
        p.saturation = 80;
        let s = control_points(&img, whole(&img), &[PT], &p);
        assert!(spread(s.get(30, 30)) > spread(img.get(30, 30)) + 10);
        p.saturation = -100;
        let g = control_points(&img, whole(&img), &[PT], &p);
        assert!(spread(g.get(30, 30)) < 4, "{:?}", g.get(30, 30));
        // Contrast spreads values about the point's lightness: a textured
        // area gets more range.
        let mut tex = Image::new(80, 80, [128; 3]);
        for y in 0..80 {
            for x in 0..80 {
                let v = if (x + y) % 2 == 0 { 150 } else { 106 };
                tex.set(x, y, [v; 3]);
            }
        }
        let mut p = params(0);
        p.contrast = 100;
        let c = control_points(
            &tex,
            whole(&tex),
            &[Point {
                x: 40.0,
                y: 40.0,
                r: 50.0,
            }],
            &p,
        );
        let range = |img: &Image| {
            (0..80).map(|x| img.get(x, 40)[0] as i32).max().unwrap()
                - (0..80).map(|x| img.get(x, 40)[0] as i32).min().unwrap()
        };
        assert!(
            range(&c) > range(&tex) + 20,
            "{} {}",
            range(&c),
            range(&tex)
        );
        // Structure raises fine detail, and a negative one smooths it.
        let mut p = params(0);
        p.structure = 100;
        let sharp = control_points(
            &tex,
            whole(&tex),
            &[Point {
                x: 40.0,
                y: 40.0,
                r: 50.0,
            }],
            &p,
        );
        assert!(range(&sharp) > range(&tex));
        p.structure = -100;
        let soft = control_points(
            &tex,
            whole(&tex),
            &[Point {
                x: 40.0,
                y: 40.0,
                r: 50.0,
            }],
            &p,
        );
        assert!(range(&soft) < range(&tex));
    }

    /// Several points add up; no points or no change leave the picture; the
    /// area limits it.
    #[test]
    fn points_add_up_and_the_area_limits() {
        let img = scene();
        let a = Point {
            x: 20.0,
            y: 30.0,
            r: 20.0,
        };
        let b = Point {
            x: 100.0,
            y: 30.0,
            r: 20.0,
        };
        let out = control_points(&img, whole(&img), &[a, b], &params(60));
        assert!(lum(out.get(20, 30)) > lum(img.get(20, 30)) + 15.0);
        assert!(lum(out.get(100, 30)) > lum(img.get(100, 30)) + 5.0);
        assert_eq!(control_points(&img, whole(&img), &[], &params(60)), img);
        assert_eq!(control_points(&img, whole(&img), &[a], &params(0)), img);
        let part = Rect {
            x: 0,
            y: 0,
            w: 15,
            h: 60,
        };
        let half = control_points(&img, part, &[a], &params(60));
        assert_eq!(half.get(25, 30), img.get(25, 30), "outside the area");
    }

    /// A point at the edge or outside the picture does not break it.
    #[test]
    fn points_at_the_edge_work() {
        let img = scene();
        for (x, y) in [(0.0, 0.0), (119.0, 59.0), (-10.0, 30.0), (500.0, 500.0)] {
            let out = control_points(&img, whole(&img), &[Point { x, y, r: 30.0 }], &params(50));
            assert_eq!((out.w, out.h), (120, 60));
        }
    }
    /// It runs through the catalog as the panel and agents use it: points
    /// are needed and said so in words; the settings change the picture.
    #[test]
    fn it_runs_through_the_catalog() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let op = catalog::find("control_points").unwrap();
        let params = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };
        let img = scene();
        let e = catalog::run(op, &params(json!({})), &img, None, &Images::new()).unwrap_err();
        assert!(e.contains("point"), "{e}");
        let out = catalog::run(
            op,
            &params(json!({"spots": [[30, 30, 40]], "brightness": 60})),
            &img,
            None,
            &Images::new(),
        )
        .unwrap();
        assert!(lum(out.get(30, 30)) > lum(img.get(30, 30)) + 20.0);
        // A point written without the list around it works too (AS-77).
        let one = catalog::run(
            op,
            &params(json!({"spots": [30, 30, 40], "brightness": 60})),
            &img,
            None,
            &Images::new(),
        )
        .unwrap();
        assert_eq!(one, out);
        assert!(
            catalog::run(
                op,
                &params(json!({"spots": [[1, 2]]})),
                &img,
                None,
                &Images::new()
            )
            .is_err(),
            "a point needs a radius"
        );
    }
}
