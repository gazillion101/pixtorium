//! Shapes drawn on a layer, as the Shape tool draws them: rectangles,
//! rounded rectangles, ellipses, lines and arrows between two points,
//! antialiased, with a stroke and an optional fill (docs/requirements/
//! shapes.md). Each pixel's coverage is found by sampling an inside test
//! at 4×4 points; pixels well away from every edge are not sampled.

use crate::core::{Image, Mask, Rect, Rgb};

/// What is drawn between the two points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Rectangle,
    Rounded,
    Ellipse,
    Line,
    Arrow,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Rectangle,
        Kind::Rounded,
        Kind::Ellipse,
        Kind::Line,
        Kind::Arrow,
    ];

    /// The catalog's name for the kind.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Rectangle => "rectangle",
            Kind::Rounded => "rounded",
            Kind::Ellipse => "ellipse",
            Kind::Line => "line",
            Kind::Arrow => "arrow",
        }
    }

    /// What the options bar and History call it.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Rectangle => crate::i18n::n_("Rectangle"),
            Kind::Rounded => crate::i18n::n_("Rounded rectangle"),
            Kind::Ellipse => crate::i18n::n_("Ellipse"),
            Kind::Line => crate::i18n::n_("Line"),
            Kind::Arrow => crate::i18n::n_("Arrow"),
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }

    /// A shape with an inside (it can be filled, and its stroke can be 0).
    pub fn closed(self) -> bool {
        matches!(self, Kind::Rectangle | Kind::Rounded | Kind::Ellipse)
    }
}

/// A shape to draw: the two points are the opposite corners of a closed
/// shape's box, or a line's start and end (the arrow's head is at `b`).
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    pub a: (f64, f64),
    pub b: (f64, f64),
    /// Stroke width in pixels; 0 is no stroke (closed kinds only: a line
    /// is at least a pixel wide).
    pub width: f64,
    pub color: Rgb,
    pub fill: Option<Rgb>,
    /// Corner radius of the rounded rectangle, pixels.
    pub radius: f64,
}

/// S-1: an arrow's head is about four widths long, at least 12 pixels.
pub fn head_length(width: f64) -> f64 {
    (4.0 * width).max(12.0)
}

/// Half the head's width at its base, for a head `len` long.
fn head_half_width(len: f64) -> f64 {
    len * 0.4
}

/// Drags shorter than this draw nothing (S-2).
pub const MIN_DRAG: f64 = 2.0;

const SAMPLES: usize = 4;

/// Signed distance to a box with half-sizes `h` and rounded corners `r`,
/// centered at the origin (negative inside).
fn sd_round_box(p: (f64, f64), h: (f64, f64), r: f64) -> f64 {
    let r = r.min(h.0).min(h.1).max(0.0);
    let (qx, qy) = (p.0.abs() - h.0 + r, p.1.abs() - h.1 + r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

/// Approximate signed distance to an ellipse with half-axes `h`, centered
/// at the origin: exact on the axes, within a few percent elsewhere.
fn sd_ellipse(p: (f64, f64), h: (f64, f64)) -> f64 {
    let (a, b) = (h.0.max(1e-6), h.1.max(1e-6));
    let k0 = ((p.0 / a).powi(2) + (p.1 / b).powi(2)).sqrt();
    let k1 = ((p.0 / (a * a)).powi(2) + (p.1 / (b * b)).powi(2)).sqrt();
    if k1 < 1e-12 {
        return -a.min(b);
    }
    k0 * (k0 - 1.0) / k1
}

/// Signed distance to the segment `a`–`b` (zero on it).
fn d_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

/// Signed distance to the triangle `p0 p1 p2` (negative inside).
fn sd_triangle(p: (f64, f64), p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) -> f64 {
    let edge = |a: (f64, f64), b: (f64, f64)| -> (f64, f64) {
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let (vx, vy) = (p.0 - a.0, p.1 - a.1);
        let len2 = (ex * ex + ey * ey).max(1e-12);
        let t = ((vx * ex + vy * ey) / len2).clamp(0.0, 1.0);
        let (px, py) = (vx - ex * t, vy - ey * t);
        (px * px + py * py, vx * ey - vy * ex)
    };
    let (d0, s0) = edge(p0, p1);
    let (d1, s1) = edge(p1, p2);
    let (d2, s2) = edge(p2, p0);
    let orient = (p1.0 - p0.0) * (p2.1 - p0.1) - (p2.0 - p0.0) * (p1.1 - p0.1);
    let sign = if orient >= 0.0 { 1.0 } else { -1.0 };
    let inside = (s0 * sign) <= 0.0 && (s1 * sign) <= 0.0 && (s2 * sign) <= 0.0;
    let d = d0.min(d1).min(d2).sqrt();
    if inside { -d } else { d }
}

/// The signed distances to the shape's outer stroke edge, inner stroke
/// edge and path (negative inside each), at a point.
struct Edges {
    /// Of the stroke: outside the outer edge, inside the inner one.
    outer: f64,
    inner: f64,
    /// Of the path itself (the fill's edge).
    path: f64,
}

impl Shape {
    /// Stroke width as drawn: a line or an arrow is at least a pixel wide.
    fn stroke(&self) -> f64 {
        if self.kind.closed() {
            self.width.max(0.0)
        } else {
            self.width.max(1.0)
        }
    }

    /// The box the points span: center and half-sizes.
    fn box_of(&self) -> ((f64, f64), (f64, f64)) {
        let c = ((self.a.0 + self.b.0) / 2.0, (self.a.1 + self.b.1) / 2.0);
        let h = (
            (self.b.0 - self.a.0).abs() / 2.0,
            (self.b.1 - self.a.1).abs() / 2.0,
        );
        (c, h)
    }

    /// The arrow's head: tip, base center, length (shorter than the drag).
    fn head(&self) -> ((f64, f64), (f64, f64), f64) {
        let (dx, dy) = (self.b.0 - self.a.0, self.b.1 - self.a.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-9);
        let l = head_length(self.stroke()).min(len);
        let (ux, uy) = (dx / len, dy / len);
        let base = (self.b.0 - ux * l, self.b.1 - uy * l);
        (self.b, base, l)
    }

    fn edges(&self, p: (f64, f64)) -> Edges {
        let w2 = self.stroke() / 2.0;
        match self.kind {
            Kind::Rectangle | Kind::Rounded => {
                let (c, h) = self.box_of();
                let q = (p.0 - c.0, p.1 - c.1);
                let r = if self.kind == Kind::Rounded {
                    self.radius.max(0.0)
                } else {
                    0.0
                };
                let path = sd_round_box(q, h, r);
                Edges {
                    outer: path - w2,
                    inner: path + w2,
                    path,
                }
            }
            Kind::Ellipse => {
                let (c, h) = self.box_of();
                let q = (p.0 - c.0, p.1 - c.1);
                let path = sd_ellipse(q, h);
                let outer = sd_ellipse(q, (h.0 + w2, h.1 + w2));
                let inner = if h.0 > w2 && h.1 > w2 {
                    sd_ellipse(q, (h.0 - w2, h.1 - w2))
                } else {
                    f64::INFINITY
                };
                Edges { outer, inner, path }
            }
            Kind::Line => {
                let d = d_segment(p, self.a, self.b) - w2;
                Edges {
                    outer: d,
                    inner: f64::INFINITY,
                    path: f64::INFINITY,
                }
            }
            Kind::Arrow => {
                let (tip, base, l) = self.head();
                let hw = head_half_width(head_length(self.stroke())).min(l * 0.4 + w2);
                let (ux, uy) = (
                    (tip.0 - base.0) / l.max(1e-9),
                    (tip.1 - base.1) / l.max(1e-9),
                );
                let (nx, ny) = (-uy, ux);
                let p1 = (base.0 + nx * hw, base.1 + ny * hw);
                let p2 = (base.0 - nx * hw, base.1 - ny * hw);
                // The shaft ends inside the head so no seam shows.
                let shaft_end = (base.0 + ux * w2.min(l / 2.0), base.1 + uy * w2.min(l / 2.0));
                let shaft = d_segment(p, self.a, shaft_end) - w2;
                let head = sd_triangle(p, tip, p1, p2);
                Edges {
                    outer: shaft.min(head),
                    inner: f64::INFINITY,
                    path: f64::INFINITY,
                }
            }
        }
    }

    /// The pixels the shape may touch, within a `w`×`h` image.
    pub fn bounds(&self, w: usize, h: usize) -> Option<Rect> {
        let mut reach = self.stroke() / 2.0 + 1.5;
        if self.kind == Kind::Arrow {
            reach += head_half_width(head_length(self.stroke()));
        }
        let x0 = (self.a.0.min(self.b.0) - reach).floor().max(0.0);
        let y0 = (self.a.1.min(self.b.1) - reach).floor().max(0.0);
        let x1 = (self.a.0.max(self.b.0) + reach).ceil().min(w as f64);
        let y1 = (self.a.1.max(self.b.1) + reach).ceil().min(h as f64);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Rect {
            x: x0 as usize,
            y: y0 as usize,
            w: (x1 - x0) as usize,
            h: (y1 - y0) as usize,
        })
    }

    /// Too short a drag draws nothing (S-2).
    pub fn is_empty(&self) -> bool {
        let (dx, dy) = (self.b.0 - self.a.0, self.b.1 - self.a.1);
        (dx * dx + dy * dy).sqrt() < MIN_DRAG
    }

    /// Coverage of the stroke and of the fill at the pixel `(x, y)`, each
    /// 0..1, sampled where the pixel is near an edge.
    fn coverage(&self, x: usize, y: usize) -> (f64, f64) {
        let filled = self.fill.is_some() && self.kind.closed();
        let stroked = self.stroke() > 0.0;
        let center = (x as f64 + 0.5, y as f64 + 0.5);
        let e = self.edges(center);
        // Farther than this from every edge, the pixel is uniform.
        const FAR: f64 = 2.0;
        let near = |d: f64| d.abs() < FAR;
        if !(near(e.outer) || near(e.inner) || filled && near(e.path)) {
            let in_stroke = stroked && e.outer < 0.0 && e.inner > 0.0;
            let in_fill = filled && e.path < 0.0;
            return (
                if in_stroke { 1.0 } else { 0.0 },
                if in_fill { 1.0 } else { 0.0 },
            );
        }
        let (mut s, mut f) = (0usize, 0usize);
        for j in 0..SAMPLES {
            for i in 0..SAMPLES {
                let p = (
                    x as f64 + (i as f64 + 0.5) / SAMPLES as f64,
                    y as f64 + (j as f64 + 0.5) / SAMPLES as f64,
                );
                let e = self.edges(p);
                if stroked && e.outer <= 0.0 && e.inner > 0.0 {
                    s += 1;
                }
                if filled && e.path <= 0.0 {
                    f += 1;
                }
            }
        }
        let n = (SAMPLES * SAMPLES) as f64;
        (s as f64 / n, f as f64 / n)
    }

    /// Visits each pixel of `roi` the shape covers with its total coverage
    /// (0..1) and the color laid there.
    fn each_covered(
        &self,
        w: usize,
        h: usize,
        roi: Rect,
        mut visit: impl FnMut(usize, usize, f64, Rgb),
    ) {
        if self.is_empty() {
            return;
        }
        let Some(b) = self.bounds(w, h) else {
            return;
        };
        let x0 = b.x.max(roi.x);
        let y0 = b.y.max(roi.y);
        let x1 = (b.x + b.w).min(roi.x + roi.w).min(w);
        let y1 = (b.y + b.h).min(roi.y + roi.h).min(h);
        let fill = self.fill.unwrap_or([0, 0, 0]);
        for y in y0..y1 {
            for x in x0..x1 {
                let (s, f) = self.coverage(x, y);
                let c = s + f * (1.0 - s);
                if c <= 0.0 {
                    continue;
                }
                let mut laid = [0u8; 3];
                for k in 0..3 {
                    let v = (s * self.color[k] as f64 + f * (1.0 - s) * fill[k] as f64) / c;
                    laid[k] = v.round().clamp(0.0, 255.0) as u8;
                }
                visit(x, y, c, laid);
            }
        }
    }

    /// `src` with the shape drawn over it, inside `roi`.
    pub fn draw(&self, src: &Image, roi: Rect) -> Image {
        let mut out = src.clone();
        self.each_covered(src.w, src.h, roi, |x, y, c, laid| {
            let b = src.get(x, y);
            let mut px = [0u8; 3];
            for k in 0..3 {
                px[k] = (b[k] as f64 * (1.0 - c) + laid[k] as f64 * c)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            out.set(x, y, px);
        });
        out
    }

    /// How much of each pixel the shape covers, for a layer's transparency.
    pub fn cover(&self, w: usize, h: usize) -> Mask {
        let mut m = Mask::empty(w, h);
        self.each_covered(w, h, Rect { x: 0, y: 0, w, h }, |x, y, c, _| {
            m.set(x, y, (c * 255.0).round() as u8);
        });
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgb = [255, 0, 0];
    const BLUE: Rgb = [0, 0, 255];
    const GRAY: Rgb = [128, 128, 128];

    fn canvas() -> Image {
        Image::new(100, 80, GRAY)
    }

    fn shape(kind: Kind, a: (f64, f64), b: (f64, f64)) -> Shape {
        Shape {
            kind,
            a,
            b,
            width: 4.0,
            color: RED,
            fill: None,
            radius: 12.0,
        }
    }

    fn full(img: &Image) -> Rect {
        img.rect()
    }

    /// S-2: a rectangle's stroke sits on its edges; the inside is untouched.
    #[test]
    fn a_rectangle_stroke_colors_the_border_and_leaves_the_inside() {
        let src = canvas();
        let out = shape(Kind::Rectangle, (20.0, 20.0), (60.0, 50.0)).draw(&src, full(&src));
        assert_eq!(out.get(20, 35), RED, "on the left edge");
        assert_eq!(out.get(19, 35), RED, "the stroke is centered on the edge");
        assert_eq!(out.get(40, 20), RED, "on the top edge");
        assert_eq!(out.get(40, 35), GRAY, "the inside");
        assert_eq!(out.get(10, 10), GRAY, "outside");
        assert_eq!(out.get(40, 24), GRAY, "just inside the stroke");
    }

    /// A filled ellipse: the center is the fill, the box's corner is
    /// outside the ellipse.
    #[test]
    fn a_filled_ellipse_fills_its_center_and_misses_the_corner() {
        let src = canvas();
        let mut s = shape(Kind::Ellipse, (10.0, 10.0), (90.0, 70.0));
        s.fill = Some(BLUE);
        let out = s.draw(&src, full(&src));
        assert_eq!(out.get(50, 40), BLUE, "the center");
        assert_eq!(out.get(10, 10), GRAY, "the box's corner");
        assert_eq!(out.get(50, 10), RED, "the top of the stroke");
    }

    /// A line covers both its ends.
    #[test]
    fn a_line_covers_its_endpoints() {
        let src = canvas();
        let out = shape(Kind::Line, (10.0, 40.0), (90.0, 40.0)).draw(&src, full(&src));
        assert_eq!(out.get(10, 40), RED);
        assert_eq!(out.get(89, 40), RED);
        assert_eq!(out.get(50, 40), RED);
        assert_eq!(out.get(50, 30), GRAY);
    }

    /// An arrow's head is wider than its shaft and at the end of the drag.
    #[test]
    fn an_arrow_has_a_head_wider_than_its_shaft() {
        let src = canvas();
        let out = shape(Kind::Arrow, (10.0, 40.0), (90.0, 40.0)).draw(&src, full(&src));
        let width_at = |x: usize| (0..80).filter(|&y| out.get(x, y) != GRAY).count();
        let shaft = width_at(40);
        let head = width_at(76);
        assert!((4..=6).contains(&shaft), "shaft {shaft}");
        assert!(head > shaft + 4, "head {head} vs shaft {shaft}");
        assert_eq!(out.get(85, 40), RED, "the head reaches the end");
        assert_ne!(out.get(89, 40), GRAY, "the tip touches the end pixel");
        assert_eq!(out.get(95, 40), GRAY, "nothing past the end");
        assert_eq!(out.get(5, 40), GRAY, "nothing before the start");
    }

    /// Antialiasing: a diagonal edge has in-between values.
    #[test]
    fn a_diagonal_edge_is_antialiased() {
        let src = canvas();
        let out = shape(Kind::Line, (10.0, 10.0), (70.0, 70.0)).draw(&src, full(&src));
        let mut between = 0;
        for y in 0..80 {
            for x in 0..100 {
                let p = out.get(x, y);
                if p != GRAY && p != RED {
                    between += 1;
                }
            }
        }
        assert!(between > 50, "{between} in-between pixels");
        assert_eq!(out.get(40, 40), RED, "the middle of the line");
    }

    /// Width 0 with a fill: only the fill is drawn.
    #[test]
    fn width_zero_draws_only_the_fill() {
        let src = canvas();
        let mut s = shape(Kind::Rectangle, (20.0, 20.0), (60.0, 50.0));
        s.width = 0.0;
        s.fill = Some(BLUE);
        let out = s.draw(&src, full(&src));
        assert_eq!(out.get(40, 35), BLUE);
        assert_eq!(out.get(20, 35), BLUE, "the fill reaches the edge");
        assert_eq!(out.get(19, 35), GRAY, "nothing outside the edge");
        assert!(out.px.iter().all(|p| *p != RED), "no stroke color anywhere");
    }

    /// A rounded rectangle has its corners cut; a radius larger than the
    /// box makes it an ellipse-like shape without panicking.
    #[test]
    fn a_rounded_rectangle_cuts_its_corners() {
        let src = canvas();
        let mut s = shape(Kind::Rounded, (20.0, 20.0), (60.0, 50.0));
        s.fill = Some(BLUE);
        let out = s.draw(&src, full(&src));
        assert_eq!(out.get(20, 20), GRAY, "the corner is cut");
        assert_eq!(out.get(40, 20), RED, "the top edge is stroked");
        s.radius = 1000.0;
        let _ = s.draw(&src, full(&src));
    }

    /// A zero-size shape changes nothing and covers nothing.
    #[test]
    fn a_zero_size_shape_changes_nothing() {
        let src = canvas();
        for kind in Kind::ALL {
            let mut s = shape(kind, (30.0, 30.0), (30.0, 30.0));
            s.fill = Some(BLUE);
            assert_eq!(s.draw(&src, full(&src)), src, "{kind:?}");
            assert!(s.cover(100, 80).data.iter().all(|c| *c == 0), "{kind:?}");
        }
        assert!(shape(Kind::Line, (0.0, 0.0), (1.0, 1.0)).is_empty());
        assert!(!shape(Kind::Line, (0.0, 0.0), (2.0, 0.0)).is_empty());
    }

    /// The coverage mask matches the colors laid: where the shape is fully
    /// on, 255; where it is off, 0; in between on the antialiased edge.
    #[test]
    fn cover_follows_the_drawing() {
        let src = canvas();
        let s = shape(Kind::Ellipse, (10.0, 10.0), (90.0, 70.0));
        let out = s.draw(&src, full(&src));
        let cover = s.cover(100, 80);
        for y in 0..80 {
            for x in 0..100 {
                let c = cover.get(x, y);
                let p = out.get(x, y);
                if c == 0 {
                    assert_eq!(p, GRAY, "({x}, {y})");
                } else if c == 255 {
                    assert_eq!(p, RED, "({x}, {y})");
                }
            }
        }
        assert!(cover.data.iter().any(|c| *c > 0 && *c < 255), "soft edge");
    }

    /// Only the region of interest is drawn into.
    #[test]
    fn drawing_stays_in_the_roi() {
        let src = canvas();
        let roi = Rect {
            x: 0,
            y: 0,
            w: 50,
            h: 80,
        };
        let out = shape(Kind::Line, (10.0, 40.0), (90.0, 40.0)).draw(&src, roi);
        assert_eq!(out.get(30, 40), RED);
        assert_eq!(out.get(70, 40), GRAY);
    }

    /// Points outside the picture are fine.
    #[test]
    fn shapes_may_leave_the_picture() {
        let src = canvas();
        let out = shape(Kind::Rectangle, (-20.0, -20.0), (150.0, 120.0)).draw(&src, full(&src));
        assert_eq!(out, src);
        let out = shape(Kind::Arrow, (-50.0, 40.0), (50.0, 40.0)).draw(&src, full(&src));
        assert_eq!(out.get(10, 40), RED);
    }

    #[test]
    fn kinds_have_names_and_titles() {
        for k in Kind::ALL {
            assert_eq!(Kind::from_name(k.name()), Some(k));
        }
        assert_eq!(Kind::Rounded.title(), "Rounded rectangle");
        assert_eq!(Kind::from_name("star"), None);
        assert!(Kind::Ellipse.closed() && !Kind::Arrow.closed());
        assert_eq!(head_length(4.0), 16.0);
        assert_eq!(head_length(1.0), 12.0);
    }
}
