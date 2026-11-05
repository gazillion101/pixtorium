//! Path blur (UX-370): a blur along paths drawn on the picture, as a car's
//! or a water jet's streaks follow the way it moves. Near a path the picture
//! is blurred along the path's direction; the effect fades away with the
//! distance from it and is nothing beyond its reach.
//!
//! The paths make an orientation field on a coarse grid: every segment adds
//! its direction to the cells it reaches, weighted by how close the cell is.
//! Directions are added as doubled angles, so that a path drawn one way and
//! one drawn the other agree (a blur has no sense). Each pixel then averages
//! samples along the field's direction.

use crate::core::{Image, Rect};
use crate::ops::oil_paint::rows;
use crate::ops::retro_effects::bilinear;

/// The grid is one cell to this many pixels.
const CELL: usize = 4;
/// The most taps along the blur to either side.
const TAPS: f32 = 48.0;

pub struct Params {
    /// The paths: points in order, those of one path sharing a number.
    pub strokes: Vec<(f32, f32, u32)>,
    /// How long the blur is where it is strongest, % of a tenth of the
    /// picture's short side.
    pub length: u32,
    /// How far from a path it is felt, % of half the short side.
    pub reach: u32,
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The grid of the field: `(cos 2a, sin 2a, strength)` per cell.
struct Field {
    gw: usize,
    gh: usize,
    c: Vec<f32>,
    s: Vec<f32>,
    w: Vec<f32>,
}

fn field(p: &Params, w: usize, h: usize, reach: f32) -> Field {
    let (gw, gh) = (w.div_ceil(CELL) + 1, h.div_ceil(CELL) + 1);
    let mut f = Field {
        gw,
        gh,
        c: vec![0.0; gw * gh],
        s: vec![0.0; gw * gh],
        w: vec![0.0; gw * gh],
    };
    // Segments of each path.
    let mut segments: Vec<((f32, f32), (f32, f32))> = Vec::new();
    for pair in p.strokes.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a.2 == b.2 && (a.0 - b.0).hypot(a.1 - b.1) >= 1.0 {
            segments.push(((a.0, a.1), (b.0, b.1)));
        }
    }
    let cells = (reach / CELL as f32).ceil() as i64 + 1;
    for ((ax, ay), (bx, by)) in segments {
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        let angle2 = 2.0 * dy.atan2(dx);
        let (c2, s2) = (angle2.cos(), angle2.sin());
        // The cells the segment can reach.
        let (x0, x1) = (ax.min(bx), ax.max(bx));
        let (y0, y1) = (ay.min(by), ay.max(by));
        let gx0 = (((x0 - reach) / CELL as f32).floor() as i64).max(0);
        let gx1 = (((x1 + reach) / CELL as f32).ceil() as i64).min(gw as i64 - 1);
        let gy0 = (((y0 - reach) / CELL as f32).floor() as i64).max(0);
        let gy1 = (((y1 + reach) / CELL as f32).ceil() as i64).min(gh as i64 - 1);
        let _ = cells;
        for gy in gy0..=gy1 {
            for gx in gx0..=gx1 {
                let (px, py) = (gx as f32 * CELL as f32, gy as f32 * CELL as f32);
                let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
                let d = (px - (ax + t * dx)).hypot(py - (ay + t * dy));
                // Full on the path, nothing at the reach.
                let wt = 1.0 - smoothstep(0.0, reach, d);
                if wt > 0.0 {
                    let i = gy as usize * gw + gx as usize;
                    // Longer segments say more about the direction.
                    let weight = wt * len2.sqrt().min(CELL as f32 * 4.0);
                    f.c[i] += c2 * weight;
                    f.s[i] += s2 * weight;
                    f.w[i] = f.w[i].max(wt);
                }
            }
        }
    }
    f
}

/// `src` blurred along the paths inside `roi`.
pub fn path_blur(src: &Image, roi: Rect, p: &Params) -> Image {
    let mut out = src.clone();
    let roi = crate::ops::fx::painterly::brush::intersect(roi, src.rect());
    if roi.is_empty() || p.strokes.len() < 2 || p.length == 0 {
        return out;
    }
    let (w, h) = (src.w, src.h);
    let short = w.min(h) as f32;
    let reach = (p.reach.clamp(1, 100) as f32 / 100.0 * short / 2.0).max(4.0);
    let longest = p.length.min(100) as f32 / 100.0 * short / 10.0;
    let f = field(p, w, h, reach);
    // The picture as planes, for sampling between pixels.
    let planes: [Vec<f32>; 3] =
        std::array::from_fn(|c| src.px.iter().map(|q| q[c] as f32).collect());
    let colors = rows(roi.h, |ry| {
        let y = roi.y + ry;
        (0..roi.w)
            .map(|rx| {
                let x = roi.x + rx;
                let (gx, gy) = (x as f32 / CELL as f32 + 0.5, y as f32 / CELL as f32 + 0.5);
                let at = |v: &[f32]| bilinear(v, f.gw, f.gh, gx, gy);
                let (c, s, wt) = (at(&f.c), at(&f.s), at(&f.w));
                let len = longest * wt;
                if len < 0.6 || c.hypot(s) < 1e-6 {
                    return src.px[y * w + x];
                }
                let angle = 0.5 * s.atan2(c);
                let (dx, dy) = (angle.cos(), angle.sin());
                let n = len.min(TAPS);
                let step = len / n.max(1.0);
                let (mut sum, mut cnt) = ([0.0f32; 3], 0.0f32);
                let mut t = -n;
                while t <= n + 1e-3 {
                    let (sx, sy) = (
                        x as f32 + 0.5 + dx * t * step,
                        y as f32 + 0.5 + dy * t * step,
                    );
                    for ch in 0..3 {
                        sum[ch] += bilinear(&planes[ch], w, h, sx, sy);
                    }
                    cnt += 1.0;
                    t += 1.0;
                }
                std::array::from_fn(|ch| (sum[ch] / cnt).round().clamp(0.0, 255.0) as u8)
            })
            .collect::<Vec<[u8; 3]>>()
    });
    for ry in 0..roi.h {
        for rx in 0..roi.w {
            out.set(roi.x + rx, roi.y + ry, colors[ry * roi.w + rx]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Black and white stripes in both directions at once: a checkerboard.
    fn checker(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let v = if (x / 3 + y / 3) % 2 == 0 { 230 } else { 20 };
                img.set(x, y, [v; 3]);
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

    fn params(strokes: Vec<(f32, f32, u32)>) -> Params {
        Params {
            strokes,
            length: 60,
            reach: 40,
        }
    }

    /// The contrast along a row (x) or a column (y) near a point.
    fn along(img: &Image, x: usize, y: usize, horizontal: bool) -> i32 {
        let v: Vec<i32> = (0..24)
            .map(|k| {
                (if horizontal {
                    img.get(x - 12 + k, y)[0]
                } else {
                    img.get(x, y - 12 + k)[0]
                }) as i32
            })
            .collect();
        v.iter().max().unwrap() - v.iter().min().unwrap()
    }

    /// Stripes that change along x (vertical bars) and along y (horizontal
    /// ones).
    fn bars(w: usize, h: usize, across_x: bool) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let k = if across_x { x } else { y };
                img.set(x, y, [if (k / 3) % 2 == 0 { 230 } else { 20 }; 3]);
            }
        }
        img
    }

    /// A horizontal path blurs horizontally: bars that change along the path
    /// lose their contrast, bars that change across it keep theirs.
    #[test]
    fn a_path_blurs_along_its_direction() {
        let path = params(vec![(30.0, 60.0, 1), (130.0, 60.0, 1)]);
        let vertical = bars(160, 120, true);
        let blurred = path_blur(&vertical, whole(&vertical), &path);
        assert!(
            along(&blurred, 80, 60, true) < along(&vertical, 80, 60, true) / 2,
            "along the path"
        );
        let horizontal = bars(160, 120, false);
        let kept = path_blur(&horizontal, whole(&horizontal), &path);
        assert!(
            along(&kept, 80, 60, false) > along(&horizontal, 80, 60, false) * 3 / 4,
            "across it"
        );
        // A vertical path does it the other way round.
        let up = params(vec![(80.0, 20.0, 1), (80.0, 100.0, 1)]);
        let a = path_blur(&horizontal, whole(&horizontal), &up);
        assert!(along(&a, 80, 60, false) < along(&horizontal, 80, 60, false) / 2);
        let b = path_blur(&vertical, whole(&vertical), &up);
        assert!(along(&b, 80, 60, true) > along(&vertical, 80, 60, true) * 3 / 4);
    }

    /// The direction of a path drawn from right to left is the same blur, and
    /// a diagonal one blurs on the diagonal.
    #[test]
    fn the_sense_of_the_path_does_not_matter() {
        let img = checker(160, 120);
        let a = path_blur(
            &img,
            whole(&img),
            &params(vec![(30.0, 60.0, 1), (130.0, 60.0, 1)]),
        );
        let b = path_blur(
            &img,
            whole(&img),
            &params(vec![(130.0, 60.0, 1), (30.0, 60.0, 1)]),
        );
        assert_eq!(a, b);
    }

    /// The blur fades with the distance from the path and is nothing beyond
    /// its reach.
    #[test]
    fn it_fades_and_stops_at_the_reach() {
        let img = checker(200, 160);
        let out = path_blur(
            &img,
            whole(&img),
            &params(vec![(20.0, 20.0, 1), (180.0, 20.0, 1)]),
        );
        let kept =
            |y: usize| along(&out, 100, y, true) as f32 / along(&img, 100, y, true).max(1) as f32;
        assert!(
            kept(22) < kept(45) && kept(45) <= kept(60),
            "{} {} {}",
            kept(22),
            kept(45),
            kept(60)
        );
        assert_eq!(out.get(100, 150), img.get(100, 150), "far away");
    }

    /// Separate paths do not join: two paths are two directions.
    #[test]
    fn separate_paths_stay_separate() {
        let img = checker(200, 160);
        let both = path_blur(
            &img,
            whole(&img),
            &params(vec![
                (20.0, 30.0, 1),
                (80.0, 30.0, 1),
                (120.0, 130.0, 2),
                (180.0, 130.0, 2),
            ]),
        );
        let one = path_blur(
            &img,
            whole(&img),
            &params(vec![(20.0, 30.0, 1), (80.0, 30.0, 1)]),
        );
        // Near the first path: the same either way.
        assert_eq!(both.get(50, 30), one.get(50, 30));
        // Near the second path: blurred in the first only when it is drawn.
        assert_ne!(both.get(150, 130), img.get(150, 130));
        assert_eq!(one.get(150, 130), img.get(150, 130));
    }

    /// No paths, one point, no length: nothing; the area limits it.
    #[test]
    fn nothing_to_do_and_the_area() {
        let img = checker(100, 80);
        assert_eq!(path_blur(&img, whole(&img), &params(vec![])), img);
        assert_eq!(
            path_blur(&img, whole(&img), &params(vec![(10.0, 10.0, 1)])),
            img
        );
        let mut p = params(vec![(10.0, 40.0, 1), (90.0, 40.0, 1)]);
        p.length = 0;
        assert_eq!(path_blur(&img, whole(&img), &p), img);
        p.length = 60;
        let part = Rect {
            x: 0,
            y: 0,
            w: 50,
            h: 80,
        };
        let half = path_blur(&img, part, &p);
        assert_eq!(half.get(70, 40), img.get(70, 40), "outside the area");
        assert_ne!(half.get(30, 40), img.get(30, 40));
    }

    /// Through the catalog, as the panel and agents use it.
    #[test]
    fn it_runs_through_the_catalog() {
        use crate::engine::catalog::{self, Images};
        use serde_json::{Map, Value, json};
        let op = catalog::find("path_blur").unwrap();
        let params = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };
        let img = checker(160, 120);
        let out = catalog::run(
            op,
            &params(json!({"strokes": [[30, 60, 1], [130, 60, 1]], "length": 60})),
            &img,
            None,
            &Images::new(),
        )
        .unwrap();
        assert_ne!(out, img);
        // No path is no change, not an error (a panel that has none yet).
        assert_eq!(
            catalog::run(op, &params(json!({})), &img, None, &Images::new()).unwrap(),
            img
        );
    }
}
