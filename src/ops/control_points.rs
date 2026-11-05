//! Local control points (UX-363): points placed on the picture, each
//! adjusting brightness, contrast, color richness and structure (fine
//! detail) in the area around it, by distance and by how much a pixel's
//! color is like the color at the point, so that a point on a face
//! adjusts the face and not the wall behind it.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::wide_blurred;

/// What a point changes, each -100 to 100.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Adjust {
    /// Brightness (about one stop at the ends).
    pub brightness: i32,
    pub contrast: i32,
    /// Color richness.
    pub saturation: i32,
    /// Fine detail: positive sharpens, negative smooths.
    pub structure: i32,
}

/// A point, the size of its area and what it changes.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    /// The radius where its effect has faded away, pixels.
    pub r: f32,
    pub adjust: Adjust,
}

pub struct Params {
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
    let detail: Option<[Vec<f32>; 3]> = points.iter().any(|q| q.adjust.structure != 0).then(|| {
        std::array::from_fn(|ch| {
            let v: Vec<f32> = src.px.iter().map(|c| c[ch] as f32 / 255.0).collect();
            let b = wide_blurred(&v, w, h, 2.5);
            v.iter().zip(&b).map(|(a, b)| a - b).collect()
        })
    });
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
                let a = q.adjust;
                let exposure = 2.0f32.powf(a.brightness as f32 / 100.0);
                let contrast = 1.0 + a.contrast as f32 / 100.0;
                let pivot = luma(*rf);
                let mut e: [f32; 3] = std::array::from_fn(|ch| c[ch] * exposure);
                e = std::array::from_fn(|ch| pivot + (e[ch] - pivot) * contrast);
                let l = luma(e);
                let sat = 1.0 + a.saturation as f32 / 100.0;
                e = std::array::from_fn(|ch| l + (e[ch] - l) * sat);
                if let (Some(d), true) = (&detail, a.structure != 0) {
                    let amount = a.structure as f32 / 100.0 * 1.5;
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

    fn adj(brightness: i32) -> Adjust {
        Adjust {
            brightness,
            ..Adjust::default()
        }
    }

    fn at(x: f32, y: f32, r: f32, adjust: Adjust) -> Point {
        Point { x, y, r, adjust }
    }

    fn plain() -> Params {
        Params { color_match: 0 }
    }

    fn lum(c: [u8; 3]) -> f32 {
        0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32
    }

    /// Brightness acts at the point, fades with distance, and is nothing far
    /// away.
    #[test]
    fn the_effect_is_strongest_at_the_point_and_fades() {
        let img = scene();
        let out = control_points(
            &img,
            whole(&img),
            &[at(30.0, 30.0, 40.0, adj(60))],
            &plain(),
        );
        let gain = |x: usize, y: usize| lum(out.get(x, y)) - lum(img.get(x, y));
        assert!(gain(30, 30) > 25.0, "{}", gain(30, 30));
        assert!(gain(30, 30) > gain(55, 30), "fades");
        assert!(gain(55, 30) >= 0.0);
        assert_eq!(out.get(115, 5), img.get(115, 5), "far away");
        let dark = control_points(
            &img,
            whole(&img),
            &[at(30.0, 30.0, 40.0, adj(-60))],
            &plain(),
        );
        assert!(lum(dark.get(30, 30)) < lum(img.get(30, 30)) - 20.0);
    }

    /// With color matching the point adjusts what is like its color and
    /// leaves the unlike neighbor alone, even inside its radius.
    #[test]
    fn color_matching_leaves_unlike_colors_alone() {
        let img = scene();
        let big = at(50.0, 30.0, 60.0, adj(60));
        let without = control_points(&img, whole(&img), &[big], &plain());
        let matched = control_points(&img, whole(&img), &[big], &Params { color_match: 100 });
        // (66, 30) is blue and within the radius.
        let g = |o: &Image| lum(o.get(66, 30)) - lum(img.get(66, 30));
        assert!(
            g(&without) > 8.0,
            "without matching the blue brightens too: {}",
            g(&without)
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

    /// Each point has settings of its own: one brightens, one darkens, one
    /// adds color, in one step.
    #[test]
    fn each_point_has_its_own_settings() {
        let img = Image::new(150, 60, [120, 120, 120]);
        let pts = [
            at(25.0, 30.0, 20.0, adj(80)),
            at(75.0, 30.0, 20.0, adj(-80)),
            at(
                125.0,
                30.0,
                20.0,
                Adjust {
                    saturation: 100,
                    ..Adjust::default()
                },
            ),
        ];
        let out = control_points(&img, whole(&img), &pts, &plain());
        assert!(lum(out.get(25, 30)) > 140.0, "{:?}", out.get(25, 30));
        assert!(lum(out.get(75, 30)) < 100.0, "{:?}", out.get(75, 30));
        let c = out.get(125, 30);
        assert_eq!(c[0], c[2], "a gray picture has no color to enrich: {c:?}");
        // A saturated point does enrich color.
        let mut warm = Image::new(150, 60, [150, 110, 90]);
        warm.set(0, 0, [0, 0, 0]);
        let rich = control_points(&warm, whole(&warm), &[pts[2]], &plain());
        let spread = |c: [u8; 3]| c.iter().max().unwrap() - c.iter().min().unwrap();
        assert!(spread(rich.get(125, 30)) > spread(warm.get(125, 30)) + 10);
        assert_eq!(
            rich.get(25, 30),
            warm.get(25, 30),
            "the other points' places are untouched"
        );
    }

    /// Saturation, contrast and structure each work.
    #[test]
    fn saturation_contrast_and_structure() {
        let img = scene();
        let spread = |c: [u8; 3]| c.iter().max().unwrap() - c.iter().min().unwrap();
        let pt = |a: Adjust| at(30.0, 30.0, 40.0, a);
        let s = control_points(
            &img,
            whole(&img),
            &[pt(Adjust {
                saturation: 80,
                ..Adjust::default()
            })],
            &plain(),
        );
        assert!(spread(s.get(30, 30)) > spread(img.get(30, 30)) + 10);
        let g = control_points(
            &img,
            whole(&img),
            &[pt(Adjust {
                saturation: -100,
                ..Adjust::default()
            })],
            &plain(),
        );
        assert!(spread(g.get(30, 30)) < 4, "{:?}", g.get(30, 30));
        let mut tex = Image::new(80, 80, [128; 3]);
        for y in 0..80 {
            for x in 0..80 {
                let v = if (x + y) % 2 == 0 { 150 } else { 106 };
                tex.set(x, y, [v; 3]);
            }
        }
        let mid = |a: Adjust| at(40.0, 40.0, 50.0, a);
        let range = |img: &Image| {
            (0..80).map(|x| img.get(x, 40)[0] as i32).max().unwrap()
                - (0..80).map(|x| img.get(x, 40)[0] as i32).min().unwrap()
        };
        let c = control_points(
            &tex,
            whole(&tex),
            &[mid(Adjust {
                contrast: 100,
                ..Adjust::default()
            })],
            &plain(),
        );
        assert!(
            range(&c) > range(&tex) + 20,
            "{} {}",
            range(&c),
            range(&tex)
        );
        let sharp = control_points(
            &tex,
            whole(&tex),
            &[mid(Adjust {
                structure: 100,
                ..Adjust::default()
            })],
            &plain(),
        );
        assert!(range(&sharp) > range(&tex));
        let soft = control_points(
            &tex,
            whole(&tex),
            &[mid(Adjust {
                structure: -100,
                ..Adjust::default()
            })],
            &plain(),
        );
        assert!(range(&soft) < range(&tex));
    }

    /// No points or no change leave the picture; the area limits it.
    #[test]
    fn nothing_to_do_and_the_area() {
        let img = scene();
        let a = at(20.0, 30.0, 20.0, adj(60));
        assert_eq!(control_points(&img, whole(&img), &[], &plain()), img);
        assert_eq!(
            control_points(&img, whole(&img), &[at(20.0, 30.0, 20.0, adj(0))], &plain()),
            img
        );
        let part = Rect {
            x: 0,
            y: 0,
            w: 15,
            h: 60,
        };
        let half = control_points(&img, part, &[a], &plain());
        assert_eq!(half.get(25, 30), img.get(25, 30), "outside the area");
    }

    /// A point at the edge or outside the picture does not break it.
    #[test]
    fn points_at_the_edge_work() {
        let img = scene();
        for (x, y) in [(0.0, 0.0), (119.0, 59.0), (-10.0, 30.0), (500.0, 500.0)] {
            let out = control_points(&img, whole(&img), &[at(x, y, 30.0, adj(50))], &plain());
            assert_eq!((out.w, out.h), (120, 60));
        }
    }

    /// Through the catalog, as the panel and agents use it: points carry their
    /// own settings in `adjustments` (a point without an entry takes the
    /// step's own settings), and a point is needed.
    #[test]
    fn it_runs_through_the_catalog() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let op = catalog::find("control_points").unwrap();
        let params = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };
        let img = Image::new(150, 60, [120; 3]);
        let run = |v: Value| catalog::run(op, &params(v), &img, None, &Images::new());
        assert!(run(json!({})).unwrap_err().contains("point"));
        // The step's own settings serve a point with none of its own.
        let shared = run(json!({"spots": [[25, 30, 20], [75, 30, 20]], "brightness": 60})).unwrap();
        assert!(lum(shared.get(25, 30)) > 135.0 && lum(shared.get(75, 30)) > 135.0);
        // Each point's own settings: [brightness, contrast, saturation, structure].
        let own = run(
            json!({"spots": [[25, 30, 20], [75, 30, 20]], "brightness": 60,
                              "adjustments": [[80, 0, 0, 0], [-80, 0, 0, 0]]}),
        )
        .unwrap();
        assert!(lum(own.get(25, 30)) > 140.0 && lum(own.get(75, 30)) < 100.0);
        // Fewer entries than points: the rest take the step's settings.
        let some = run(
            json!({"spots": [[25, 30, 20], [75, 30, 20]], "brightness": 60,
                               "adjustments": [[-80, 0, 0, 0]]}),
        )
        .unwrap();
        assert!(lum(some.get(25, 30)) < 100.0 && lum(some.get(75, 30)) > 135.0);
        // A point without a radius is refused; one written without the list.
        assert!(run(json!({"spots": [[1, 2]]})).is_err());
        let one = run(json!({"spots": [25, 30, 20], "adjustments": [80, 0, 0, 0]})).unwrap();
        assert!(lum(one.get(25, 30)) > 140.0);
    }
}
