//! Collage: several pictures in the cells of a template on one canvas, each
//! on a layer of its own (so it can be moved, replaced or edited after), over
//! a background (docs/requirements/usability.md, UX-299).

use super::blend::BlendMode;
use super::layers::{Content, Layer, LayerData, Stack};
use crate::core::{Image, Mask, Rgb};

/// A template: its cells as fractions of the area inside the margin
/// (x, y, width, height).
pub struct Layout {
    pub name: &'static str,
    pub cells: &'static [[f32; 4]],
}

const fn grid_cell(cols: u32, rows: u32, c: u32, r: u32) -> [f32; 4] {
    [
        c as f32 / cols as f32,
        r as f32 / rows as f32,
        1.0 / cols as f32,
        1.0 / rows as f32,
    ]
}

pub const LAYOUTS: [Layout; 10] = [
    Layout {
        name: crate::i18n::n_("Two across"),
        cells: &[grid_cell(2, 1, 0, 0), grid_cell(2, 1, 1, 0)],
    },
    Layout {
        name: crate::i18n::n_("Two stacked"),
        cells: &[grid_cell(1, 2, 0, 0), grid_cell(1, 2, 0, 1)],
    },
    Layout {
        name: crate::i18n::n_("Three across"),
        cells: &[
            grid_cell(3, 1, 0, 0),
            grid_cell(3, 1, 1, 0),
            grid_cell(3, 1, 2, 0),
        ],
    },
    Layout {
        name: crate::i18n::n_("Three stacked"),
        cells: &[
            grid_cell(1, 3, 0, 0),
            grid_cell(1, 3, 0, 1),
            grid_cell(1, 3, 0, 2),
        ],
    },
    Layout {
        name: crate::i18n::n_("Four"),
        cells: &[
            grid_cell(2, 2, 0, 0),
            grid_cell(2, 2, 1, 0),
            grid_cell(2, 2, 0, 1),
            grid_cell(2, 2, 1, 1),
        ],
    },
    Layout {
        name: crate::i18n::n_("Six across"),
        cells: &[
            grid_cell(3, 2, 0, 0),
            grid_cell(3, 2, 1, 0),
            grid_cell(3, 2, 2, 0),
            grid_cell(3, 2, 0, 1),
            grid_cell(3, 2, 1, 1),
            grid_cell(3, 2, 2, 1),
        ],
    },
    Layout {
        name: crate::i18n::n_("Six down"),
        cells: &[
            grid_cell(2, 3, 0, 0),
            grid_cell(2, 3, 1, 0),
            grid_cell(2, 3, 0, 1),
            grid_cell(2, 3, 1, 1),
            grid_cell(2, 3, 0, 2),
            grid_cell(2, 3, 1, 2),
        ],
    },
    Layout {
        name: crate::i18n::n_("Nine"),
        cells: &[
            grid_cell(3, 3, 0, 0),
            grid_cell(3, 3, 1, 0),
            grid_cell(3, 3, 2, 0),
            grid_cell(3, 3, 0, 1),
            grid_cell(3, 3, 1, 1),
            grid_cell(3, 3, 2, 1),
            grid_cell(3, 3, 0, 2),
            grid_cell(3, 3, 1, 2),
            grid_cell(3, 3, 2, 2),
        ],
    },
    Layout {
        name: crate::i18n::n_("One large, two small"),
        cells: &[
            [0.0, 0.0, 0.6, 1.0],
            [0.6, 0.0, 0.4, 0.5],
            [0.6, 0.5, 0.4, 0.5],
        ],
    },
    Layout {
        name: crate::i18n::n_("One wide, two below"),
        cells: &[
            [0.0, 0.0, 1.0, 0.6],
            [0.0, 0.6, 0.5, 0.4],
            [0.5, 0.6, 0.5, 0.4],
        ],
    },
];

/// What to make.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub layout: usize,
    pub w: usize,
    pub h: usize,
    /// Between cells, and between the cells and the edge, pixels.
    pub gap: usize,
    pub margin: usize,
    /// The cells' corner radius, pixels.
    pub radius: usize,
    pub background: Rgb,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec {
            layout: 0,
            w: 1080,
            h: 1080,
            gap: 16,
            margin: 16,
            radius: 0,
            background: [255, 255, 255],
        }
    }
}

/// Canvas sizes to start from: name, width, height.
pub const SIZES: [(&str, usize, usize); 4] = [
    (crate::i18n::n_("Square"), 1080, 1080),
    (crate::i18n::n_("Portrait"), 1080, 1350),
    (crate::i18n::n_("Story"), 1080, 1920),
    (crate::i18n::n_("Landscape"), 1920, 1080),
];

/// The cells of `spec`, in pixels: (x, y, width, height). Each is at least
/// 1 × 1 and inside the canvas.
pub fn cells(spec: &Spec) -> Vec<(usize, usize, usize, usize)> {
    let layout = &LAYOUTS[spec.layout.min(LAYOUTS.len() - 1)];
    let half = spec.gap as f32 / 2.0;
    // The cells are cut from the area inside the margin, grown by half a gap
    // so that, shrunk by half a gap each, they keep the margin and leave a
    // whole gap between them.
    let edge = (spec.margin as f32 - half).max(0.0);
    let (ax, ay) = (edge, edge);
    let (aw, ah) = (
        (spec.w as f32 - 2.0 * edge).max(1.0),
        (spec.h as f32 - 2.0 * edge).max(1.0),
    );
    layout
        .cells
        .iter()
        .map(|c| {
            let x0 = (ax + c[0] * aw + half).round().max(0.0);
            let y0 = (ay + c[1] * ah + half).round().max(0.0);
            let x1 = (ax + (c[0] + c[2]) * aw - half).round().min(spec.w as f32);
            let y1 = (ay + (c[1] + c[3]) * ah - half).round().min(spec.h as f32);
            let (x0, y0) = (x0.min(spec.w as f32 - 1.0), y0.min(spec.h as f32 - 1.0));
            (
                x0 as usize,
                y0 as usize,
                ((x1 - x0).max(1.0)) as usize,
                ((y1 - y0).max(1.0)) as usize,
            )
        })
        .collect()
}

/// A layer for `pic` in the cell: scaled to cover it, centered, the extra cut
/// away, with the cell's rounded corners. `pic_alpha` is the picture's own
/// coverage (None: opaque); the layer's is the rounded cell's times it, and
/// the colors are scaled premultiplied so that transparent pixels do not
/// darken the edges.
fn cell_layer(
    name: &str,
    pic: &Image,
    pic_alpha: Option<&Mask>,
    cell: (usize, usize, usize, usize),
    spec: &Spec,
) -> Layer {
    let (cx, cy, cw, ch) = cell;
    let k = (cw as f32 / pic.w.max(1) as f32).max(ch as f32 / pic.h.max(1) as f32);
    let (sw, sh) = (
        ((pic.w as f32 * k).ceil() as usize).max(cw),
        ((pic.h as f32 * k).ceil() as usize).max(ch),
    );
    let alpha_in = pic_alpha.filter(|a| a.data.iter().any(|&v| v < 255));
    let (scaled, scaled_alpha) = match alpha_in {
        None => (crate::ops::transform::resize(pic, sw, sh), None),
        Some(a) => {
            // Premultiplied color and the coverage, each scaled once.
            let mut pre = pic.clone();
            for (p, &v) in pre.px.iter_mut().zip(&a.data) {
                *p = p.map(|c| (c as u32 * v as u32 / 255) as u8);
            }
            let cov = Image {
                w: a.w,
                h: a.h,
                px: a.data.iter().map(|&v| [v, v, v]).collect(),
            };
            (
                crate::ops::transform::resize(&pre, sw, sh),
                Some(crate::ops::transform::resize(&cov, sw, sh)),
            )
        }
    };
    let (ox, oy) = ((sw - cw) / 2, (sh - ch) / 2);
    let mut img = Image::new(spec.w, spec.h, spec.background);
    let mut alpha = Mask::empty(spec.w, spec.h);
    let r = (spec.radius as f32).min(cw.min(ch) as f32 / 2.0);
    for y in 0..ch {
        for x in 0..cw {
            // Coverage of the rounded rectangle at this pixel, anti-aliased.
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let qx = (px - cw as f32 / 2.0).abs() - (cw as f32 / 2.0 - r);
            let qy = (py - ch as f32 / 2.0).abs() - (ch as f32 / 2.0 - r);
            let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let cover = (0.5 - dist).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let i = (cy + y) * spec.w + cx + x;
            let src = (oy + y) * sw + ox + x;
            let (color, own) = match &scaled_alpha {
                None => (scaled.px[src], 1.0),
                Some(sa) => {
                    let a = sa.px[src][0] as f32 / 255.0;
                    let c = scaled.px[src];
                    // Back from premultiplied.
                    let un = |v: u8| {
                        if a > 0.0 {
                            ((v as f32 / a).round()).min(255.0) as u8
                        } else {
                            0
                        }
                    };
                    ([un(c[0]), un(c[1]), un(c[2])], a)
                }
            };
            img.px[i] = color;
            alpha.data[i] = (cover * own * 255.0).round() as u8;
        }
    }
    Layer::from(LayerData {
        styles: Vec::new(),
        id: 0,
        name: name.to_string(),
        visible: true,
        opacity: 100,
        blend: BlendMode::Normal,
        mask: None,
        content: Content::Pixels { img, alpha },
        text: None,
        lock: Default::default(),
        clipped: false,
        depth: 0,
        expanded: true,
        deep: None,
        light: None,
    })
}

/// The collage: a background layer and one layer per picture that has a
/// cell (the pictures beyond the cells are left out, cells beyond the
/// pictures stay empty). `pics` are name, picture and its coverage where it
/// has some (a transparent PNG keeps its transparency, UX-299).
pub fn compose(pics: &[(&str, &Image, Option<&Mask>)], spec: &Spec) -> Stack {
    let mut layers = Stack::new(Image::new(spec.w, spec.h, spec.background)).layers;
    for ((name, pic, alpha), cell) in pics.iter().zip(cells(spec)) {
        layers.push(cell_layer(name, pic, *alpha, cell, spec));
    }
    let top = layers.len() - 1;
    Stack::from_layers(spec.w, spec.h, layers, top)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, c: Rgb) -> Image {
        Image::new(w, h, c)
    }

    #[test]
    fn every_template_has_cells_inside_the_canvas_that_do_not_overlap() {
        for (k, l) in LAYOUTS.iter().enumerate() {
            for (gap, margin) in [(0, 0), (16, 16), (40, 0), (10, 60)] {
                let spec = Spec {
                    layout: k,
                    gap,
                    margin,
                    w: 1000,
                    h: 700,
                    ..Spec::default()
                };
                let c = cells(&spec);
                assert_eq!(c.len(), l.cells.len(), "{}", l.name);
                for (i, &(x, y, w, h)) in c.iter().enumerate() {
                    assert!(
                        w >= 1 && h >= 1 && x + w <= 1000 && y + h <= 700,
                        "{} {i} {gap} {margin}",
                        l.name
                    );
                    for &(x2, y2, w2, h2) in &c[i + 1..] {
                        let apart = x + w <= x2 || x2 + w2 <= x || y + h <= y2 || y2 + h2 <= y;
                        assert!(apart, "{}: cells overlap with gap {gap}", l.name);
                    }
                }
            }
        }
        assert!(LAYOUTS.len() >= 10);
    }

    #[test]
    fn the_gap_and_the_margin_are_what_was_asked() {
        let spec = Spec {
            layout: 4,
            gap: 20,
            margin: 30,
            w: 1000,
            h: 800,
            ..Spec::default()
        };
        let c = cells(&spec);
        // Four cells: the margin at the edges, the gap between them.
        assert_eq!((c[0].0, c[0].1), (30, 30));
        assert_eq!(c[1].0 - (c[0].0 + c[0].2), 20, "gap across");
        assert_eq!(c[2].1 - (c[0].1 + c[0].3), 20, "gap down");
        assert_eq!(1000 - (c[1].0 + c[1].2), 30, "right margin");
        assert_eq!(800 - (c[3].1 + c[3].3), 30, "bottom margin");
    }

    #[test]
    fn each_picture_is_a_layer_in_its_cell_and_covers_it() {
        let red = solid(300, 100, [255, 0, 0]);
        let blue = solid(50, 200, [0, 0, 255]);
        let spec = Spec {
            layout: 0,
            w: 200,
            h: 100,
            gap: 0,
            margin: 0,
            ..Spec::default()
        };
        let st = compose(&[("red", &red, None), ("blue", &blue, None)], &spec);
        assert_eq!(st.layers.len(), 3, "background and two pictures");
        assert_eq!(st.layers[1].name, "red");
        let (cell0, cell1) = (cells(&spec)[0], cells(&spec)[1]);
        let Content::Pixels { img, alpha } = &st.layers[1].content else {
            panic!()
        };
        // Fully covers its cell (a wide picture cut at the sides), and nothing else.
        for y in 0..100 {
            for x in 0..200 {
                let inside =
                    x >= cell0.0 && x < cell0.0 + cell0.2 && y >= cell0.1 && y < cell0.1 + cell0.3;
                assert_eq!(alpha.data[y * 200 + x] == 255, inside, "{x},{y}");
                if inside {
                    assert_eq!(img.px[y * 200 + x], [255, 0, 0]);
                }
            }
        }
        let Content::Pixels { img, alpha } = &st.layers[2].content else {
            panic!()
        };
        assert_eq!(alpha.data[50 * 200 + cell1.0 + 5], 255);
        assert_eq!(img.px[50 * 200 + cell1.0 + 5], [0, 0, 255]);
    }

    #[test]
    fn extra_pictures_are_left_out_and_empty_cells_stay_empty() {
        let p = solid(40, 40, [9, 9, 9]);
        let spec = Spec {
            layout: 0,
            ..Spec::default()
        };
        assert_eq!(
            compose(&[("a", &p, None), ("b", &p, None), ("c", &p, None)], &spec)
                .layers
                .len(),
            3
        );
        assert_eq!(compose(&[("a", &p, None)], &spec).layers.len(), 2);
        assert_eq!(compose(&[], &spec).layers.len(), 1, "just the background");
    }

    #[test]
    fn rounded_corners_are_transparent_and_the_middle_is_not() {
        let p = solid(100, 100, [1, 2, 3]);
        let spec = Spec {
            layout: 0,
            w: 200,
            h: 100,
            gap: 0,
            margin: 0,
            radius: 30,
            ..Spec::default()
        };
        let st = compose(&[("a", &p, None)], &spec);
        let Content::Pixels { alpha, .. } = &st.layers[1].content else {
            panic!()
        };
        assert_eq!(alpha.data[0], 0, "the corner");
        assert_eq!(alpha.data[50 * 200 + 50], 255, "the middle");
        assert!(
            alpha.data.iter().any(|&a| a > 0 && a < 255),
            "an anti-aliased edge"
        );
    }

    #[test]
    fn the_background_is_its_own_layer() {
        let spec = Spec {
            background: [10, 20, 30],
            ..Spec::default()
        };
        let st = compose(&[], &spec);
        let Content::Pixels { img, .. } = &st.layers[0].content else {
            panic!()
        };
        assert_eq!(img.px[0], [10, 20, 30]);
        assert_eq!((st.w, st.h), (1080, 1080));
    }

    /// UX-299, #506: a picture with transparency keeps it: the layer's
    /// coverage is the cell's times the picture's, and the transparent
    /// pixels' colors do not bleed into the edge.
    #[test]
    fn a_transparent_picture_stays_transparent_in_its_cell() {
        let mut pic = solid(100, 100, [0, 0, 255]);
        let mut alpha = Mask::empty(100, 100);
        for y in 0..100 {
            for x in 0..50 {
                alpha.data[y * 100 + x] = 255;
            }
        }
        // The transparent half has red color data behind its zero coverage.
        for y in 0..100 {
            for x in 50..100 {
                pic.px[y * 100 + x] = [255, 0, 0];
            }
        }
        let spec = Spec {
            layout: 0,
            w: 200,
            h: 100,
            gap: 0,
            margin: 0,
            ..Spec::default()
        };
        let st = compose(&[("logo", &pic, Some(&alpha))], &spec);
        let Content::Pixels { img, alpha } = &st.layers[1].content else {
            panic!()
        };
        // The first cell is x 0..100: its left half is the logo, its right half is clear.
        assert_eq!(alpha.data[50 * 200 + 20], 255);
        assert_eq!(img.px[50 * 200 + 20], [0, 0, 255]);
        assert_eq!(
            alpha.data[50 * 200 + 80],
            0,
            "the transparent half is clear"
        );
        // At the edge between them no red bleeds into the blue.
        let edge = img.px[50 * 200 + 49];
        assert!(edge[0] < 40, "no red at the edge: {edge:?}");
        // A picture with no transparency is as it was.
        let st = compose(&[("a", &solid(10, 10, [1, 2, 3]), None)], &spec);
        let Content::Pixels { alpha, .. } = &st.layers[1].content else {
            panic!()
        };
        assert_eq!(alpha.data[50 * 200 + 50], 255);
    }
}
