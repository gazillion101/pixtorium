//! UX-325: Vectorize. The picture traced into shapes of flat color whose
//! outlines are smooth curves (visioncortex's color clustering and path
//! fitting, as its vtracer does), written as SVG (File › Export, "SVG, as
//! traced shapes") or drawn back onto the picture (Effects › Stylize ›
//! Vectorize), so the look can be seen before it is exported.

use crate::core::{Image, Rect};
use visioncortex::color_clusters::{HIERARCHICAL_MAX, KeyingAction, Runner, RunnerConfig};
use visioncortex::{Color, ColorImage, CompoundPath, CompoundPathElement, PathSimplifyMode};

/// What the tracing keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// 1..100: how small a shape and how small a step of color is kept.
    pub detail: u8,
    /// 0..100: how round the outlines are (0 keeps every corner).
    pub smoothness: u8,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            detail: 60,
            smoothness: 70,
        }
    }
}

/// A shape: its outline (holes included) and its color.
pub struct Shape {
    pub path: CompoundPath,
    pub color: [u8; 3],
}

/// The longest side traced: a larger picture is traced from a copy this
/// size (tracing time grows fast with the size), its shapes scaled up.
pub const TRACE_SIDE: usize = 1000;

/// The picture traced into shapes, the lowest first (each drawn over the
/// ones before it), and the scale from the traced copy to the picture.
pub fn trace(img: &Image, p: &Params) -> (Vec<Shape>, f64) {
    let (w, h) = (img.w, img.h);
    if w == 0 || h == 0 {
        return (Vec::new(), 1.0);
    }
    let copy;
    let (src, scale) = if w.max(h) > TRACE_SIDE {
        let scale = w.max(h) as f64 / TRACE_SIDE as f64;
        let side = |v: usize| ((v as f64 / scale).round() as usize).max(1);
        copy = crate::ops::transform::resize(img, side(w), side(h));
        (&copy, scale)
    } else {
        (img, 1.0)
    };
    let detail = p.detail.clamp(1, 100) as f64 / 100.0;
    // Detail 100 keeps shapes of 3 x 3 pixels and steps of 12 levels;
    // detail 1, shapes of 12 x 12 and steps of 48 (vtracer's "poster" and
    // "photo" lie between).
    let speckle = (3.0 + (1.0 - detail) * 9.0).round() as usize;
    let layer_difference = (12.0 + (1.0 - detail) * 36.0).round() as i32;
    let corner = 30.0 + p.smoothness.min(100) as f64 * 1.5;
    let mut pixels = Vec::with_capacity(src.w * src.h * 4);
    for px in &src.px {
        pixels.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    let image = ColorImage {
        pixels,
        width: src.w,
        height: src.h,
    };
    let runner = Runner::new(
        RunnerConfig {
            diagonal: false,
            hierarchical: HIERARCHICAL_MAX,
            batch_size: 25600,
            good_min_area: speckle * speckle,
            good_max_area: src.w * src.h,
            // Colors are told apart to the last level (fewer levels merged
            // whole regions of a warm portrait into one).
            is_same_color_a: 0,
            is_same_color_b: 1,
            deepen_diff: layer_difference,
            hollow_neighbours: 1,
            key_color: Color::default(),
            keying_action: KeyingAction::Discard,
        },
        image,
    );
    let clusters = runner.run();
    let view = clusters.view();
    let shapes = view
        .clusters_output
        .iter()
        .rev()
        .map(|&i| {
            let c = view.get_cluster(i);
            let color = c.residue_color();
            Shape {
                path: c.to_compound_path(
                    &view,
                    false,
                    PathSimplifyMode::Spline,
                    corner.to_radians(),
                    4.0,
                    10,
                    45f64.to_radians(),
                ),
                color: [color.r, color.g, color.b],
            }
        })
        .collect();
    (shapes, scale)
}

/// The shapes as an SVG document of the picture's size.
pub fn svg(img: &Image, p: &Params) -> String {
    let (shapes, scale) = trace(img, p);
    let (vw, vh) = (img.w as f64 / scale, img.h as f64 / scale);
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n",
        img.w,
        img.h,
        (vw * 100.0).round() / 100.0,
        (vh * 100.0).round() / 100.0
    );
    for shape in shapes {
        let (d, offset) =
            shape
                .path
                .to_svg_string(true, visioncortex::PointF64::default(), Some(2));
        let [r, g, b] = shape.color;
        s.push_str(&format!(
            "<path d=\"{d}\" fill=\"#{r:02x}{g:02x}{b:02x}\" transform=\"translate({},{})\"/>\n",
            offset.x, offset.y
        ));
    }
    s.push_str("</svg>\n");
    s
}

/// The outline of a shape as closed polygons (curves flattened).
fn polygons(path: &CompoundPath, scale: f64) -> Vec<Vec<(f64, f64)>> {
    path.iter()
        .filter_map(|e| {
            let pts: Vec<(f64, f64)> = match e {
                CompoundPathElement::PathI32(p) => {
                    p.path.iter().map(|q| (q.x as f64, q.y as f64)).collect()
                }
                CompoundPathElement::PathF64(p) => p.path.iter().map(|q| (q.x, q.y)).collect(),
                CompoundPathElement::Spline(s) => {
                    let mut v = Vec::new();
                    for c in s.get_control_points() {
                        let (p0, p1, p2, p3) = (c[0], c[1], c[2], c[3]);
                        for k in 0..8 {
                            let t = k as f64 / 8.0;
                            let u = 1.0 - t;
                            let (a, b, cc, d) =
                                (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                            v.push((
                                a * p0.x + b * p1.x + cc * p2.x + d * p3.x,
                                a * p0.y + b * p1.y + cc * p2.y + d * p3.y,
                            ));
                        }
                    }
                    v
                }
            };
            (pts.len() >= 3).then(|| {
                pts.into_iter()
                    .map(|(x, y)| (x * scale, y * scale))
                    .collect()
            })
        })
        .collect()
}

/// How much of each pixel `polys` cover (even-odd, so holes stay open),
/// in a box of the picture: 4 rows of samples a pixel, spans cut exactly
/// across.
fn coverage(polys: &[Vec<(f64, f64)>], w: usize, h: usize) -> (Rect, Vec<f32>) {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in polys {
        for &(x, y) in p {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    let bx = (x0.floor().max(0.0) as usize).min(w);
    let by = (y0.floor().max(0.0) as usize).min(h);
    let ex = (x1.ceil().max(0.0) as usize).min(w);
    let ey = (y1.ceil().max(0.0) as usize).min(h);
    let r = Rect {
        x: bx,
        y: by,
        w: ex.saturating_sub(bx),
        h: ey.saturating_sub(by),
    };
    let mut cov = vec![0f32; r.w * r.h];
    const SUB: usize = 4;
    let mut xs: Vec<f64> = Vec::new();
    for row in 0..r.h {
        for s in 0..SUB {
            let y = (r.y + row) as f64 + (s as f64 + 0.5) / SUB as f64;
            xs.clear();
            for p in polys {
                for i in 0..p.len() {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    if (a.1 <= y) != (b.1 <= y) {
                        xs.push(a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0));
                    }
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.as_chunks::<2>().0 {
                let (l, rr) = (
                    (pair[0] - r.x as f64).clamp(0.0, r.w as f64),
                    (pair[1] - r.x as f64).clamp(0.0, r.w as f64),
                );
                if rr <= l {
                    continue;
                }
                let line = &mut cov[row * r.w..(row + 1) * r.w];
                let (li, ri) = (l as usize, (rr as usize).min(r.w.saturating_sub(1)));
                let add = 1.0 / SUB as f32;
                if li == ri {
                    line[li] += (rr - l) as f32 * add;
                    continue;
                }
                line[li] += (li as f64 + 1.0 - l) as f32 * add;
                for v in &mut line[li + 1..ri] {
                    *v += add;
                }
                if ri < r.w {
                    line[ri] += (rr - ri as f64) as f32 * add;
                }
            }
        }
    }
    (r, cov)
}

/// Effects › Stylize › Vectorize: the traced shapes drawn back onto the
/// picture, inside `roi`.
pub fn vectorize(img: &Image, roi: Rect, p: &Params) -> Image {
    let (w, h) = (img.w, img.h);
    let mut drawn = img.clone();
    let (shapes, scale) = trace(img, p);
    for shape in shapes {
        let polys = polygons(&shape.path, scale);
        if polys.is_empty() {
            continue;
        }
        let (r, cov) = coverage(&polys, w, h);
        for y in 0..r.h {
            for x in 0..r.w {
                let a = cov[y * r.w + x].min(1.0);
                if a <= 0.0 {
                    continue;
                }
                let px = &mut drawn.px[(r.y + y) * w + r.x + x];
                for c in 0..3 {
                    px[c] =
                        (px[c] as f32 + (shape.color[c] as f32 - px[c] as f32) * a).round() as u8;
                }
            }
        }
    }
    let mut out = img.clone();
    for y in roi.y..(roi.y + roi.h).min(h) {
        let row = y * w;
        let end = (roi.x + roi.w).min(w);
        out.px[row + roi.x..row + end].copy_from_slice(&drawn.px[row + roi.x..row + end]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A red disc on blue, and a smaller yellow square in the corner.
    fn scene() -> Image {
        let mut img = Image::new(120, 90, [30, 60, 200]);
        for y in 0..90 {
            for x in 0..120 {
                let (dx, dy) = (x as f32 - 70.0, y as f32 - 45.0);
                if dx * dx + dy * dy < 30.0 * 30.0 {
                    img.set(x, y, [220, 30, 30]);
                }
                if x < 25 && y < 20 {
                    img.set(x, y, [240, 220, 20]);
                }
            }
        }
        img
    }

    /// The shapes are the scene's: three colors, the disc's outline a
    /// curve.
    #[test]
    fn the_scene_is_traced_into_its_shapes() {
        let (shapes, scale) = trace(&scene(), &Params::default());
        assert_eq!(scale, 1.0);
        assert!(shapes.len() >= 3 && shapes.len() < 12, "{}", shapes.len());
        let near = |c: [u8; 3], t: [u8; 3]| (0..3).all(|k| (c[k] as i32 - t[k] as i32).abs() < 30);
        for want in [[30, 60, 200], [220, 30, 30], [240, 220, 20]] {
            assert!(shapes.iter().any(|s| near(s.color, want)), "{want:?}");
        }
        let svg = svg(&scene(), &Params::default());
        assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"));
        assert!(svg.contains(" C") || svg.contains("C "), "curves");
        assert!(svg.contains("fill=\"#dc1e1e\"") || svg.contains("fill=\"#"));
    }

    /// Drawn back, the picture is the scene with smooth edges: the middle
    /// of each shape its color, the disc's edge a blend.
    #[test]
    fn drawn_back_it_is_the_scene() {
        let img = scene();
        let out = vectorize(&img, img.rect(), &Params::default());
        let d = |a: [u8; 3], b: [u8; 3]| {
            (0..3)
                .map(|k| (a[k] as i32 - b[k] as i32).abs())
                .max()
                .unwrap()
        };
        assert!(
            d(out.get(70, 45), [220, 30, 30]) < 20,
            "{:?}",
            out.get(70, 45)
        );
        assert!(
            d(out.get(110, 80), [30, 60, 200]) < 20,
            "{:?}",
            out.get(110, 80)
        );
        assert!(
            d(out.get(10, 10), [240, 220, 20]) < 20,
            "{:?}",
            out.get(10, 10)
        );
        let differing = out
            .px
            .iter()
            .zip(&img.px)
            .filter(|(a, b)| d(**a, **b) > 40)
            .count();
        assert!(differing < img.px.len() / 20, "{differing} pixels far off");
    }

    /// Outside the selection the picture stays.
    #[test]
    fn only_the_selection_changes() {
        let img = scene();
        let roi = Rect {
            x: 0,
            y: 0,
            w: 60,
            h: 90,
        };
        let out = vectorize(&img, roi, &Params::default());
        for y in 0..90 {
            for x in 60..120 {
                assert_eq!(out.get(x, y), img.get(x, y));
            }
        }
    }

    /// An even-odd fill: a square with a hole covers its ring only.
    #[test]
    fn holes_stay_open() {
        let outer = vec![(2.0, 2.0), (18.0, 2.0), (18.0, 18.0), (2.0, 18.0)];
        let inner = vec![(6.0, 6.0), (14.0, 6.0), (14.0, 14.0), (6.0, 14.0)];
        let (r, cov) = coverage(&[outer, inner], 20, 20);
        let at = |x: usize, y: usize| cov[(y - r.y) * r.w + x - r.x];
        assert!((at(3, 3) - 1.0).abs() < 1e-4);
        assert!(at(10, 10).abs() < 1e-4, "the hole");
        let total: f32 = cov.iter().sum();
        assert!((total - (256.0 - 64.0)).abs() < 0.5, "{total}");
    }

    /// File › Export: .svg is traced shapes; the triangles stay a choice.
    #[test]
    fn svg_files_are_traced_shapes() {
        use crate::formats::{Export, Format, export};
        assert_eq!(
            Format::from_path(std::path::Path::new("a.svg")),
            Some(Format::SvgShapes)
        );
        let stack = crate::engine::layers::Stack::new(scene());
        let e = Export {
            format: Format::SvgShapes,
            quality: 100,
            long_side: 0,
            strip_metadata: false,
            strip_location: false,
            mark: false,
            frame_ms: 0,
            sharpen: 0,
        };
        let s = String::from_utf8(export(&stack, &e).unwrap()).unwrap();
        assert!(s.starts_with("<svg") && s.contains("<path"), "{}", &s[..80]);
        assert!(!s.contains("<polygon"));
        assert!(!Format::SvgShapes.can_read());
    }

    /// A large picture is traced from a copy, its shapes scaled to it.
    #[test]
    fn a_large_picture_is_traced_from_a_copy() {
        let mut big = Image::new(2400, 1200, [30, 60, 200]);
        for y in 400..800 {
            for x in 1000..1400 {
                big.set(x, y, [220, 30, 30]);
            }
        }
        let (_, scale) = trace(&big, &Params::default());
        assert!((scale - 2.4).abs() < 0.01, "{scale}");
        let out = vectorize(&big, big.rect(), &Params::default());
        let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|k| (a[k] as i32 - b[k] as i32).abs() <= 3);
        assert!(
            near(out.get(1200, 600), [220, 30, 30]),
            "{:?}",
            out.get(1200, 600)
        );
        assert!(
            near(out.get(200, 200), [30, 60, 200]),
            "{:?}",
            out.get(200, 200)
        );
        let s = svg(&big, &Params::default());
        assert!(
            s.contains("width=\"2400\" height=\"1200\" viewBox=\"0 0 1000 500\""),
            "{}",
            &s[..160]
        );
    }

    #[test]
    fn empty_and_tiny_pictures() {
        let one = Image::new(1, 1, [9, 9, 9]);
        assert_eq!(vectorize(&one, one.rect(), &Params::default()), one);
        assert!(svg(&Image::new(0, 0, [0, 0, 0]), &Params::default()).starts_with("<svg"));
    }
}
