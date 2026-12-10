//! The image view: display and zoom, drawing selections, the brush, the
//! eyedropper, the Rubber drag and fragment placement.

use eframe::egui::{
    self, Color32, Pos2, Rect, Sense, Shape as EShape, Stroke, TextureId, Vec2, pos2, vec2,
};

use super::crop::{CropBox, Grip};
use super::doc::Doc;
use super::marquee::{Combine, Selection};
use super::tools::{Brush, Tool, Tools};
use crate::core::{Mask, Rgb};
use crate::ops::transform::{Affine, Shape as TShape, center_of};

/// Selection outlines move ("marching ants"): four 8×8 tile patterns (45°
/// stripes, 4 px black / 4 px white, each shifted 2 rows from the last)
/// shown in turn every 200 ms, drawn through the outline.
pub const MARCH_MS: u64 = 200;

/// Pattern pixel of tile `phase` at (x, y): black when `(x + y − 2·phase) mod 8 < 4`.
pub fn tile_black(x: i64, y: i64, phase: usize) -> bool {
    (x + y - 2 * phase as i64).rem_euclid(8) < 4
}

/// Current pattern phase (0..=3), or 0 when "Animate selection" is off.
pub fn march_phase(time: f64, animate: bool) -> usize {
    if animate {
        ((time * 1000.0 / MARCH_MS as f64) as usize) & 3
    } else {
        0
    }
}

/// A shape being drawn, in image coordinates.
#[derive(Clone, Debug)]
pub enum Shape {
    Rect(Pos2, Pos2),
    Ellipse(Pos2, Pos2),
    Polygon(Vec<Pos2>),
    Lasso(Vec<Pos2>),
}

impl Shape {
    /// Rasterize with the selection rules (see `crate::selection`).
    pub fn to_mask(&self, w: usize, h: usize) -> Mask {
        use crate::selection as s;
        let ip = |p: Pos2| (p.x.round() as i32, p.y.round() as i32);
        match self {
            Shape::Rect(a, b) => s::rasterize_rect(w, h, ip(*a), ip(*b)),
            Shape::Ellipse(a, b) => {
                let r = Rect::from_two_pos(*a, *b);
                let c = ip(r.center());
                s::rasterize_ellipse(
                    w,
                    h,
                    c.0,
                    c.1,
                    (r.width() / 2.0) as i32,
                    (r.height() / 2.0) as i32,
                )
            }
            Shape::Polygon(v) | Shape::Lasso(v) => {
                s::rasterize_polygon(w, h, &v.iter().map(|p| ip(*p)).collect::<Vec<_>>())
            }
        }
    }

    pub fn is_degenerate(&self) -> bool {
        match self {
            Shape::Rect(a, b) | Shape::Ellipse(a, b) => {
                (a.x - b.x).abs() < 1.0 || (a.y - b.y).abs() < 1.0
            }
            Shape::Polygon(v) | Shape::Lasso(v) => v.len() < 3,
        }
    }

    /// Outline points for display while drawing.
    fn outline(&self) -> Vec<Pos2> {
        let rect_pts = |r: Rect| {
            vec![
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ]
        };
        match self {
            Shape::Rect(a, b) => rect_pts(Rect::from_two_pos(*a, *b)),
            Shape::Ellipse(a, b) => {
                let r = Rect::from_two_pos(*a, *b);
                (0..=96)
                    .map(|i| {
                        let t = i as f32 / 96.0 * std::f32::consts::TAU;
                        r.center() + vec2(t.cos(), t.sin()) * r.size() / 2.0
                    })
                    .collect()
            }
            Shape::Polygon(v) | Shape::Lasso(v) => {
                let mut v = v.clone();
                if let Some(&f) = v.first() {
                    v.push(f);
                }
                v
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Move,
    L,
    R,
    T,
    B,
    LT,
    RT,
    LB,
    RB,
}

/// M-8: what a drag on the Move tool's frame does, by where it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// Inside the frame (or anywhere off it): moves.
    Move,
    /// A corner (scales, keeping the proportions unless Shift) or a side
    /// (scales that axis).
    Scale(Handle),
    /// Just outside a corner: turns about the center (Shift: 15° steps).
    Rotate,
}

impl Zone {
    /// M-10: what such a drag does to a text layer: a turn, a free scale
    /// (a corner with Shift) or a side's scale makes it pixels.
    pub fn shape(self, shift: bool) -> TShape {
        match self {
            Zone::Move => TShape::Moved,
            Zone::Rotate => TShape::Turned,
            Zone::Scale(Handle::L | Handle::R | Handle::T | Handle::B) => TShape::Turned,
            Zone::Scale(_) if shift => TShape::Turned,
            Zone::Scale(_) => TShape::Scaled,
        }
    }
}

/// M-7: the Move tool's frame: the content's box when the transform opened
/// (or as it is now), where the transform so far takes it; `open` while a
/// transform is open (M-9), when every drag adjusts it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub bounds: crate::core::Rect,
    pub affine: Affine,
    pub open: bool,
    /// M-11: a selection on a pixel layer: the frame encloses it and a
    /// drag inside moves the selected pixels only (as Photoshop's Move
    /// tool does), so it is a transform too.
    pub lifts: bool,
}

/// The point of `r` a handle holds (its corners and sides' middles; Move:
/// its center), in image pixels.
fn handle_point(r: crate::core::Rect, h: Handle) -> (f64, f64) {
    let (x0, y0) = (r.x as f64, r.y as f64);
    let (x1, y1) = ((r.x + r.w) as f64, (r.y + r.h) as f64);
    let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    match h {
        Handle::LT => (x0, y0),
        Handle::RT => (x1, y0),
        Handle::RB => (x1, y1),
        Handle::LB => (x0, y1),
        Handle::T => (xm, y0),
        Handle::B => (xm, y1),
        Handle::L => (x0, ym),
        Handle::R => (x1, ym),
        Handle::Move => (xm, ym),
    }
}

/// The handle across from `h`, which stays put while `h` is dragged.
fn opposite(h: Handle) -> Handle {
    match h {
        Handle::LT => Handle::RB,
        Handle::RT => Handle::LB,
        Handle::RB => Handle::LT,
        Handle::LB => Handle::RT,
        Handle::T => Handle::B,
        Handle::B => Handle::T,
        Handle::L => Handle::R,
        Handle::R => Handle::L,
        Handle::Move => Handle::Move,
    }
}

/// M-8: the transform after a drag in `zone` from `p0` to `p` (image
/// pixels), starting from `a0`, of a frame around `bounds`. A move is by
/// whole pixels; a corner scales from the opposite corner along the
/// frame's diagonal (with Shift, freely); a side scales its axis from the
/// opposite side; a turn is about the frame's center (with Shift, in 15°
/// steps).
pub fn transform_drag(
    bounds: crate::core::Rect,
    zone: Zone,
    a0: Affine,
    p0: Pos2,
    p: Pos2,
    shift: bool,
) -> Affine {
    let c = center_of(bounds);
    match zone {
        Zone::Move => Affine {
            dx: a0.dx + (p.x - p0.x).round() as f64,
            dy: a0.dy + (p.y - p0.y).round() as f64,
            ..a0
        },
        Zone::Rotate => {
            let (cx, cy) = (c.0 + a0.dx, c.1 + a0.dy);
            // Counter-clockwise on a top-down picture, as the transform.
            let ang = |q: Pos2| (-(q.y as f64 - cy)).atan2(q.x as f64 - cx).to_degrees();
            let mut deg = a0.degrees + ang(p) - ang(p0);
            if shift {
                deg = (deg / 15.0).round() * 15.0;
            }
            Affine {
                degrees: deg.rem_euclid(360.0),
                ..a0
            }
        }
        Zone::Scale(h) => {
            let (qh, qa) = (handle_point(bounds, h), handle_point(bounds, opposite(h)));
            let anchor = a0.apply(c, qa);
            // The pointer from the anchor, in the frame's unturned space.
            let (vx, vy) = (p.x as f64 - anchor.0, p.y as f64 - anchor.1);
            let r = a0.degrees.to_radians();
            let (cs, sn) = (r.cos(), r.sin());
            let (ux, uy) = (vx * cs - vy * sn, vx * sn + vy * cs);
            let (wx, wy) = (qh.0 - qa.0, qh.1 - qa.1);
            let (mut sx, mut sy) = (a0.sx, a0.sy);
            match h {
                Handle::L | Handle::R => sx = ux / wx,
                Handle::T | Handle::B => sy = uy / wy,
                _ if shift => {
                    sx = ux / wx;
                    sy = uy / wy;
                }
                _ => {
                    // Along the diagonal at the current scale: the
                    // proportions are kept.
                    let (dx, dy) = (wx * a0.sx, wy * a0.sy);
                    let f = (ux * dx + uy * dy) / (dx * dx + dy * dy);
                    sx = a0.sx * f;
                    sy = a0.sy * f;
                }
            }
            let least = |v: f64| {
                if !v.is_finite() || v.abs() < 0.01 {
                    if v < 0.0 { -0.01 } else { 0.01 }
                } else {
                    v
                }
            };
            let mut a = Affine {
                sx: least(sx),
                sy: least(sy),
                degrees: a0.degrees,
                dx: 0.0,
                dy: 0.0,
            };
            let moved = a.apply(c, qa);
            a.dx = anchor.0 - moved.0;
            a.dy = anchor.1 - moved.1;
            a
        }
    }
}

/// A point in image pixels.
type Pt = (f64, f64);

/// The frame's corners (LT, RT, RB, LB) and its sides' middles (T, R, B,
/// L) where the transform takes them, in image pixels.
fn frame_points(f: &Frame) -> ([Pt; 4], [Pt; 4]) {
    let c = center_of(f.bounds);
    let corners = f.affine.corners(c, f.bounds);
    let mid = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let mids = [
        mid(corners[0], corners[1]),
        mid(corners[1], corners[2]),
        mid(corners[2], corners[3]),
        mid(corners[3], corners[0]),
    ];
    (corners, mids)
}

/// The quadrilateral `q` (LT, RT, RB, LB on screen) moved `by` pixels
/// outward along its own sides.
fn outset(q: [Pos2; 4], by: f32) -> [Pos2; 4] {
    let u = (q[1] - q[0]).normalized();
    let v = (q[3] - q[0]).normalized();
    let (u, v) = (
        if u.is_finite() { u } else { vec2(1.0, 0.0) },
        if v.is_finite() { v } else { vec2(0.0, 1.0) },
    );
    [
        q[0] - (u + v) * by,
        q[1] + (u - v) * by,
        q[2] + (u + v) * by,
        q[3] + (v - u) * by,
    ]
}

const CORNER_HANDLES: [Handle; 4] = [Handle::LT, Handle::RT, Handle::RB, Handle::LB];
const SIDE_HANDLES: [Handle; 4] = [Handle::T, Handle::R, Handle::B, Handle::L];

/// Is `p` inside the convex quadrilateral `q`?
fn inside_quad(q: &[(f64, f64); 4], p: (f64, f64)) -> bool {
    let mut sign = 0i8;
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        let s = if cross > 0.0 {
            1
        } else if cross < 0.0 {
            -1
        } else {
            0
        };
        if s == 0 {
            continue;
        }
        if sign == 0 {
            sign = s;
        } else if s != sign {
            return false;
        }
    }
    true
}

/// UX-375: how near a press must come to a handle, in screen points: a
/// finger is wider than a pointer.
fn grab_reach(finger: bool) -> f32 {
    if finger { 16.0 } else { 7.0 }
}

/// M-8: the zone of the image point `p` over the frame `f` shown at
/// `zoom`: a handle within 7 screen pixels (16 for a finger, UX-375),
/// inside the frame, or the turn zone up to 24 screen pixels (32) outside
/// a corner; anywhere else moves, as the Move tool always did. On a small
/// frame the inside wins: inside it a handle takes only a quarter of the
/// frame's shorter side, so a press on a short line of text moves it.
fn frame_zone(f: &Frame, p: Pos2, zoom: f32, finger: bool) -> Zone {
    let (corners, mids) = frame_points(f);
    let p = (p.x as f64, p.y as f64);
    let side = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) * zoom as f64;
    let short = side(corners[0], corners[1]).min(side(corners[0], corners[3]));
    let grab = grab_reach(finger) as f64;
    let reach = if inside_quad(&corners, p) {
        (short / 4.0).min(grab)
    } else {
        grab
    };
    let turn = if finger { 32.0 } else { 24.0 };
    let near = |q: (f64, f64), px: f64| ((q.0 - p.0).hypot(q.1 - p.1)) * zoom as f64 <= px;
    for (q, h) in corners.iter().zip(CORNER_HANDLES) {
        if near(*q, reach) {
            return Zone::Scale(h);
        }
    }
    for (q, h) in mids.iter().zip(SIDE_HANDLES) {
        if near(*q, reach) {
            return Zone::Scale(h);
        }
    }
    if inside_quad(&corners, p) {
        return Zone::Move;
    }
    if corners.iter().any(|q| near(*q, turn)) {
        return Zone::Rotate;
    }
    Zone::Move
}

/// UX-373: the scroll offset that keeps the picture point under `at` (a
/// screen point relative to the view's corner) where it is when the zoom
/// goes from `z0` to `z1`. The content is the picture, `img` pixels, padded
/// to the middle of a view `avail` big when it is smaller.
fn anchored_offset(offset: Vec2, at: Vec2, avail: Vec2, img: Vec2, z0: f32, z1: f32) -> Vec2 {
    let pad = |z: f32| ((avail - img * z) / 2.0).max(Vec2::ZERO);
    let q = (offset + at - pad(z0)) / z0;
    let want = pad(z1) + q * z1 - at;
    let most = (img * z1 - avail).max(Vec2::ZERO);
    want.clamp(Vec2::ZERO, most)
}

/// Interaction state that lives across frames.
#[derive(Default)]
pub struct Interaction {
    shape: Option<Shape>,
    combine: Option<Combine>,
    /// Polygon still being built (clicks add vertices).
    building: bool,
    drag_from: Option<Pos2>,
    /// Moving the selection: where the drag began.
    moving_from: Option<Pos2>,
    place_drag: Option<(Handle, Rect, Pos2)>,
    rubber_from: Option<Pos2>,
    crop_drag: Option<(Grip, CropBox, Pos2)>,
    /// Spot healing: the points of the stroke being drawn.
    heal: Vec<Pos2>,
    /// UX-209: the path of a drag for an operation (Picture hose).
    op_path: Vec<Pos2>,
    /// Where a drag for an operation has got to (the pointer is gone on the
    /// frame the button is released).
    drag_to: Option<Pos2>,
    /// M-8: a drag on the Move tool's frame: its zone, the transform when
    /// it began and where it began (image pixels).
    transform_drag: Option<(Zone, Affine, Pos2)>,
    /// The zone under the pointer (or being dragged), for the status line.
    pub zone: Option<Zone>,
    /// UX-260: a second finger came down (or the press closed a menu):
    /// the tools ignore the pointer until every finger and button is up.
    held_off: bool,
    /// UX-274: follows the brush stroke for its pressure.
    pen: super::pressure::Pen,
    /// UX-374: taps with several fingers.
    taps: super::touch::Taps,
    /// UX-375: the last press on the picture was a finger's.
    finger: bool,
}

impl Interaction {
    pub fn clear(&mut self) {
        let taps = std::mem::take(&mut self.taps);
        let finger = self.finger;
        *self = Interaction {
            taps,
            finger,
            ..Interaction::default()
        };
    }

    pub fn drawing(&self) -> bool {
        self.shape.is_some()
    }

    /// A drag on the Move tool's frame is under way.
    pub fn framing(&self) -> bool {
        self.transform_drag.is_some()
    }
}

/// What the canvas is doing.
#[derive(Clone, Copy)]
pub enum Mode {
    /// The current tool.
    Tool(Tool),
    /// Rubber: drag a reference point inside `roi` (image coords).
    Rubber {
        roi: Rect,
        from: Option<Pos2>,
        to: Option<Pos2>,
    },
    /// Place a fragment: `rect` in image coords, `orig` = original size.
    Place {
        rect: Rect,
        tex: TextureId,
        orig: Vec2,
    },
    /// The crop tool's frame.
    Crop(CropBox),
    /// An operation edited by dragging on the picture (Warp, Rubber); its
    /// arrows and grid nodes are in the `View`.
    Drags,
}

/// The color at (x, y), or the average of the `n` × `n` pixels around it
/// (the eyedropper's sample size, UX-34), each weighed by how opaque it is
/// in `alpha`; `None` where they are all transparent (no color to pick).
pub fn sample(
    img: &crate::core::Image,
    alpha: Option<&crate::core::Mask>,
    x: usize,
    y: usize,
    n: usize,
) -> Option<Rgb> {
    let r = n.max(1) / 2;
    let (x, y) = (
        x.min(img.w.saturating_sub(1)),
        y.min(img.h.saturating_sub(1)),
    );
    let (x0, y0) = (x.saturating_sub(r), y.saturating_sub(r));
    let (x1, y1) = ((x + r + 1).min(img.w), (y + r + 1).min(img.h));
    let mut sum = [0u64; 3];
    let mut weight = 0u64;
    for yy in y0..y1 {
        for xx in x0..x1 {
            let a = alpha
                .filter(|m| (m.w, m.h) == (img.w, img.h))
                .map_or(255, |m| m.get(xx, yy)) as u64;
            let p = img.get(xx, yy);
            for c in 0..3 {
                sum[c] += p[c] as u64 * a;
            }
            weight += a;
        }
    }
    (weight > 0).then(|| {
        [
            (sum[0] / weight) as u8,
            (sum[1] / weight) as u8,
            (sum[2] / weight) as u8,
        ]
    })
}

pub enum Event {
    ShapeDone(Shape, Combine),
    WandClick(Pos2, Combine),
    TextAt(Pos2, Combine),
    MoveSelection(i64, i64),
    Deselect,
    /// The eyedropper's color; `None` on a transparent spot.
    Picked(Option<Rgb>),
    BrushDown {
        erase: bool,
    },
    /// A dab at a point, pressed this hard (0 to 1; 1 without pressure).
    BrushDab(Pos2, f32),
    BrushUp,
    /// Shift-click with the brush: the clone reference point (Move/"Clone").
    CloneRef(Pos2),
    RubberSet(Pos2, Pos2),
    RubberApply,
    PlaceSet(Rect),
    PlaceAccept,
    CropSet(CropBox),
    CropApply,
    /// Heal these spots (image coordinates) with the brush size.
    Heal(Vec<Pos2>),
    /// A drag on the picture for the open operation (from, to).
    OpDrag(Pos2, Pos2),
    /// UX-209: the path such a drag (or a click) traced.
    OpPath(Vec<Pos2>),
    /// The Move tool moved the active layer by (dx, dy).
    MoveLayer(i64, i64),
    /// M-8, M-9: a drag on the frame: the transform so far, shown live.
    Transform(Affine),
    /// UX-260: a pinch began during a drag on the frame: the transform
    /// goes back to what it was before that drag.
    TransformBack(Affine),
    /// UX-374: this many fingers tapped the view together.
    Tap(usize),
    /// UX-177: the Ruler's line, while dragging and when let go.
    Measure(Pos2, Pos2),
    /// UX-180: a gradient dragged from the first point to the second.
    Gradient(Pos2, Pos2),
    /// S-2: a shape dragged from the first point to the second (image
    /// pixels, Shift's constraint applied).
    Shape(Pos2, Pos2),
    /// The before/after divider was dragged to this fraction (UX-61).
    Split(f32),
    /// Select the object at this point (Object selection tool).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    ObjectAt(Pos2, Combine),
    Escape,
    Hover(Option<(usize, usize)>),
}

pub struct View<'a> {
    pub selection: Option<&'a Selection>,
    /// Shown instead of the image (live preview of a dialog).
    pub display: Option<TextureId>,
    /// Its size in pixels: a geometry preview's differs from the image's.
    pub display_size: Option<(usize, usize)>,
    /// Before/after split: the original left of this fraction (UX-61).
    pub split: Option<f32>,
    /// For `Mode::Drags`: the operation's arrows and grid nodes.
    pub arrows: &'a [(Pos2, Pos2)],
    pub nodes: &'a [Pos2],
    /// UX-425: a closed outline (Perspective's frame).
    pub outline: &'a [Pos2],
    /// UX-209: the operation takes the drag's path (drawn as it goes).
    pub path_op: bool,
    /// The Move tool: the active layer's content bounds (image pixels).
    pub layer_bounds: Option<crate::core::Rect>,
    /// M-7: the Move tool's frame with its handles, when there is one.
    pub frame: Option<Frame>,
    /// UX-177: the Ruler's line (image pixels).
    pub ruler: Option<(Pos2, Pos2)>,
    /// A menu or popup was open as the frame began.
    pub popup: bool,
    /// UX-307: the clipping overlay, drawn over the picture.
    pub clipping: Option<TextureId>,
}

fn combine_of(m: egui::Modifiers) -> Combine {
    if m.shift {
        Combine::Add
    } else if m.alt {
        Combine::Subtract
    } else {
        Combine::Replace
    }
}

pub fn canvas(
    ui: &mut egui::Ui,
    doc: &mut Doc,
    it: &mut Interaction,
    mode: Mode,
    tools: &Tools,
    view: View,
) -> Vec<Event> {
    let mut ev = Vec::new();
    let avail = ui.available_size();
    // Less (or more) room, and the picture is still fitted: fit it again.
    if doc.fit_mode
        && doc.last_avail != Vec2::ZERO
        && (avail - doc.last_avail).abs().max_elem() > 3.0
    {
        doc.fit_pending = true;
    }
    doc.last_avail = avail;
    if doc.fit_pending {
        doc.fit_pending = false;
        doc.fit_mode = true;
        let fit = ((avail.x - 16.0) / doc.img.w as f32).min((avail.y - 16.0) / doc.img.h as f32);
        let was = doc.zoom;
        doc.zoom = fit.clamp(1.0 / 32.0, 1.0);
        // The texture's filtering changes at 1:1 only.
        if (was >= 1.0) != (doc.zoom >= 1.0) {
            doc.mark_stale();
        }
    }
    let zoom = doc.zoom;
    let size = vec2(doc.img.w as f32, doc.img.h as f32) * zoom;
    // A preview of another size (Straighten, Resize, Frames…) keeps its
    // proportions, fitted in the picture's place (UX-54); the canvas takes
    // its shape, so no backdrop shows beside it (UX-246).
    let reshaped = match (view.display, view.display_size) {
        (Some(_), Some((w, h))) if (w, h) != (doc.img.w, doc.img.h) && w > 0 && h > 0 => {
            Some(preview_area(size, vec2(w as f32, h as f32) * zoom))
        }
        _ => None,
    };
    let size = reshaped.unwrap_or(size);
    let tex = view.display.unwrap_or_else(|| doc.texture(ui.ctx()).id());
    let original = view
        .split
        .and(view.display)
        .map(|_| doc.texture(ui.ctx()).id());
    let (iw, ih) = (doc.img.w, doc.img.h);

    let mut seen_center = None;
    // UX-373: the zoom just changed: the view keeps the picture point under
    // the pointer (or the fingers, or the view's middle) where it was; and
    // two fingers move the view with them.
    let view_id = ui.make_persistent_id(egui::IdSalt::new("view"));
    let view_rect = ui.available_rect_before_wrap();
    let two_fingers = ui.input(|i| i.multi_touch().map(|t| t.translation_delta));
    if doc.zoom_anchor.is_some() || two_fingers.is_some() {
        let mut state = egui::scroll_area::State::load(ui.ctx(), view_id).unwrap_or_default();
        if let Some((at, z0)) = doc.zoom_anchor.take() {
            let at = at.unwrap_or(view_rect.center()) - view_rect.min;
            let img = vec2(iw as f32, ih as f32);
            state.offset = anchored_offset(state.offset, at, avail, img, z0, zoom);
        }
        if let Some(moved) = two_fingers {
            state.offset -= moved;
        }
        state.store(ui.ctx(), view_id);
    }
    // UX-302: dragging moves the view where nothing else takes the drag (the
    // picture does not while Space or the middle button pan). Two fingers
    // move it above, not the first of them again.
    let source = egui::containers::scroll_area::ScrollSource {
        drag: if two_fingers.is_some() {
            egui::containers::scroll_area::DragScroll::Never
        } else {
            egui::containers::scroll_area::DragScroll::Always
        },
        ..egui::containers::scroll_area::ScrollSource::ALL
    };
    egui::ScrollArea::both()
        .id_salt("view")
        .auto_shrink(false)
        .scroll_source(source)
        .show(ui, |ui| {
            // Cropping: the area around the picture turns the frame too. The
            // Move tool's handles and turn zone (M-8) and a shape's first
            // point (S-2) may lie off the picture as well.
            let outside = matches!(
                mode,
                Mode::Crop(_) | Mode::Tool(Tool::Move) | Mode::Tool(Tool::Shape)
            )
            .then(|| ui.interact(ui.clip_rect(), ui.id().with("crop-outside"), Sense::drag()));
            // Center small images in the view.
            let pad = ((avail - size) / 2.0).max(Vec2::ZERO);
            ui.add_space(pad.y);
            ui.horizontal(|ui| {
                ui.add_space(pad.x);
                // UX-302: with Space held (not while typing) or the middle button
                // down, a drag moves the view, whatever the tool: the picture
                // then senses no drag, so the scroll area takes it.
                let panning = (ui.input(|i| i.key_down(egui::Key::Space))
                    && !ui.ctx().egui_wants_keyboard_input())
                    || ui.input(|i| i.pointer.middle_down());
                let (resp, painter) = ui.allocate_painter(
                    size,
                    if panning {
                        Sense::hover()
                    } else {
                        Sense::click_and_drag()
                    },
                );
                if panning && resp.hovered() {
                    ui.ctx()
                        .set_cursor_icon(if ui.input(|i| i.pointer.any_down()) {
                            egui::CursorIcon::Grabbing
                        } else {
                            egui::CursorIcon::Grab
                        });
                }
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Other,
                        true,
                        crate::i18n::tr("Canvas"),
                    )
                });
                // What the tools sense: the picture and, for the Move and Shape
                // tools, the area around it.
                let act = match (&outside, mode) {
                    (Some(o), Mode::Tool(_)) => resp.union(o.clone()),
                    _ => resp.clone(),
                };
                let origin = resp.rect.min;
                let to_img = |p: Pos2| pos2((p.x - origin.x) / zoom, (p.y - origin.y) / zoom);
                let to_scr = |p: Pos2| origin + p.to_vec2() * zoom;
                let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let clip = ui.clip_rect();
                seen_center = Some(to_img(clip.intersect(resp.rect).center()));

                painter.rect_filled(resp.rect.expand(1.0), 0.0, Color32::from_gray(20));
                let shown = resp.rect;
                painter.image(tex, shown, full_uv, Color32::WHITE);
                if let Some(c) = view.clipping {
                    painter.image(c, shown, full_uv, Color32::WHITE);
                }
                // Before | after (UX-61): the unedited half is part of the
                // picture, under the grid, guides and rulers drawn over it.
                let before = view.split.zip(original).filter(|_| reshaped.is_none());
                if let Some((at, orig)) = before {
                    let r = resp.rect;
                    let x = r.left() + r.width() * at;
                    painter.image(
                        orig,
                        Rect::from_min_max(r.min, pos2(x, r.max.y)),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(at, 1.0)),
                        Color32::WHITE,
                    );
                }
                // UX-155: the grid, only where its cells are big enough to
                // tell apart, and only the lines in view.
                if tools.grid && reshaped.is_none() {
                    draw_grid(&painter, resp.rect, clip, tools.grid_size as f32, zoom);
                }
                // UX-159: guides over the picture, rulers over the view's edges.
                if reshaped.is_none() {
                    draw_guides(&painter, resp.rect, clip, &doc.guides, zoom);
                    if tools.rulers {
                        draw_rulers(&painter, resp.rect, clip, zoom, ui.visuals().dark_mode);
                        // UX-162: pull a guide out of a ruler.
                        pull_guides(ui, doc, resp.rect, clip, zoom, tools.snap);
                    }
                }
                // The divider to drag between before and after (UX-61).
                if let Some((at, _)) = before {
                    let r = resp.rect;
                    let seen = r.intersect(clip);
                    // UX-335: where the divider is, but never out of view:
                    // at the edge of what is shown it can still be grabbed.
                    let x = (r.left() + r.width() * at).clamp(seen.left(), seen.right());
                    painter.line_segment(
                        [pos2(x, seen.top()), pos2(x, seen.bottom())],
                        egui::Stroke::new(2.0, Color32::WHITE),
                    );
                    let mid = pos2(x, seen.center().y);
                    painter.circle(
                        mid,
                        9.0,
                        Color32::from_gray(30),
                        egui::Stroke::new(2.0, Color32::WHITE),
                    );
                    // Below the top ruler when it shows, and below the
                    // preview banner (UX-338): Split is only on during a
                    // preview, and the banner covers the top of the view.
                    let label_top = if tools.rulers { 24.0 } else { 8.0 } + 44.0;
                    let font = egui::FontId::proportional(12.0);
                    for (text, pos, align) in [
                        (
                            "Before",
                            pos2(x - 8.0, seen.top() + label_top),
                            egui::Align2::RIGHT_TOP,
                        ),
                        (
                            "After",
                            pos2(x + 8.0, seen.top() + label_top),
                            egui::Align2::LEFT_TOP,
                        ),
                    ] {
                        let g = painter.layout_no_wrap(text.into(), font.clone(), Color32::WHITE);
                        let b = align.anchor_size(pos, g.size()).expand(3.0);
                        painter.rect_filled(b, 3.0, Color32::from_black_alpha(150));
                        painter.galley(b.min + vec2(3.0, 3.0), g, Color32::WHITE);
                    }
                    let grip = ui
                        .interact(
                            Rect::from_x_y_ranges(x - 8.0..=x + 8.0, seen.y_range()),
                            ui.id().with("split-divider"),
                            Sense::drag(),
                        )
                        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                    grip.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Split divider")
                    });
                    if grip.dragged()
                        && let Some(p) = grip.interact_pointer_pos()
                    {
                        ev.push(Event::Split(
                            ((p.x - r.left()) / r.width()).clamp(0.02, 0.98),
                        ));
                    }
                }

                let hover = resp.hover_pos().map(to_img).filter(|p| {
                    p.x >= 0.0 && p.y >= 0.0 && (p.x as usize) < iw && (p.y as usize) < ih
                });
                ev.push(Event::Hover(hover.map(|p| (p.x as usize, p.y as usize))));
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    if it.drawing() {
                        it.clear();
                    } else {
                        ev.push(Event::Escape);
                    }
                }

                // UX-155: the corners of a drawn selection land on the grid.
                let guides = doc.guides.clone();
                let snap = |p: Pos2| {
                    if tools.snap
                        && matches!(tools.tool, Tool::Rect | Tool::Ellipse | Tool::Polygon)
                    {
                        // A guide within 8 screen pixels wins over the grid (UX-159).
                        let g = snap_to_grid(p, tools.grid_size as f32);
                        pos2(
                            snap_axis(p.x, g.x, &guides, true, 8.0 / zoom),
                            snap_axis(p.y, g.y, &guides, false, 8.0 / zoom),
                        )
                    } else {
                        p
                    }
                };
                let ptr = act.interact_pointer_pos().map(to_img).map(snap);
                // Where the button went down: drags are reported only after the
                // pointer has moved a few pixels.
                let press = ui
                    .input(|i| i.pointer.press_origin())
                    .map(to_img)
                    .map(snap)
                    .or(ptr);
                let mods = ui.input(|i| i.modifiers);
                let phase = march_phase(ui.input(|i| i.time), tools.animate);
                let ppp = ui.ctx().pixels_per_point();

                // The selection outline: 1-pixel line painted with the tile
                // pattern, aligned to the screen.
                let ants = |segs: &mut dyn Iterator<Item = (Pos2, Pos2)>| {
                    let mut mesh = egui::Mesh::default();
                    for (a, b) in segs {
                        let (a, b) = (to_scr(a), to_scr(b));
                        if !clip.intersects(Rect::from_two_pos(a, b).expand(1.0)) {
                            continue;
                        }
                        let (a, b) = (a * ppp, b * ppp);
                        let n = (a.distance(b).ceil() as usize).max(1);
                        let mut last = (i64::MIN, i64::MIN);
                        for k in 0..=n {
                            let p = a.lerp(b, k as f32 / n as f32);
                            let px = (p.x.floor() as i64, p.y.floor() as i64);
                            if px == last {
                                continue;
                            }
                            last = px;
                            let c = if tile_black(px.0, px.1, phase) {
                                Color32::BLACK
                            } else {
                                Color32::WHITE
                            };
                            let r = Rect::from_min_size(
                                pos2(px.0 as f32, px.1 as f32) / ppp,
                                Vec2::splat(1.0 / ppp),
                            );
                            mesh.add_colored_rect(r, c);
                        }
                    }
                    painter.add(EShape::mesh(mesh));
                };
                let polyline =
                    |pts: &[Pos2]| pts.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>();

                // The current selection (shifted while it is being moved).
                if let Some(s) = view.selection {
                    let off = match (it.moving_from, resp.interact_pointer_pos().map(to_img)) {
                        (Some(a), Some(b)) => vec2((b.x - a.x).round(), (b.y - a.y).round()),
                        _ => Vec2::ZERO,
                    };
                    ants(&mut s.outline.iter().map(|[a, b]| (*a + off, *b + off)));
                }

                // UX-260: a second finger makes it a pinch, which only zooms:
                // the drag the first finger began is dropped, nothing recorded.
                let (pinch, down, pressed_now) = ui.input(|i| {
                    (
                        i.multi_touch().is_some(),
                        i.pointer.any_down() || i.any_touches(),
                        i.pointer.any_pressed(),
                    )
                });
                // UX-374, UX-375: the fingers' taps, and whether the press
                // on the picture is a finger's.
                for e in ui.input(|i| i.events.clone()) {
                    if let egui::Event::Touch { id, phase, pos, .. } = e {
                        let time = ui.input(|i| i.time);
                        if let Some(tap) = it.taps.feed(id.0, phase, pos, time)
                            && clip.contains(tap.at)
                        {
                            ev.push(Event::Tap(tap.fingers));
                        }
                    }
                }
                if pressed_now {
                    it.finger = it.taps.fingers() > 0;
                }
                // A press that closes a menu or a popup only closes it (#453).
                if view.popup && ui.input(|i| i.pointer.any_pressed()) && !it.held_off {
                    it.clear();
                    it.held_off = true;
                }
                if pinch && !it.held_off {
                    if let Some((_, a0, _)) = it.transform_drag {
                        ev.push(Event::TransformBack(a0));
                    }
                    if matches!(mode, Mode::Tool(Tool::Brush | Tool::Clone)) {
                        ev.push(Event::BrushUp);
                    }
                    it.clear();
                    it.held_off = true;
                } else if !down {
                    it.held_off = false;
                }

                match mode {
                    Mode::Tool(tool) => {
                        let pen = if tool == Tool::Heal {
                            tools.heal_size
                        } else {
                            tools.pen_size
                        };
                        // UX-274: a pen's force arrives as touch events.
                        for e in ui.input(|i| i.events.clone()) {
                            if let egui::Event::Touch { phase, force, .. } = e {
                                match (phase, force) {
                                    (egui::TouchPhase::End | egui::TouchPhase::Cancel, _) => {
                                        super::pressure::set_hardware(None)
                                    }
                                    (_, Some(f)) => super::pressure::set_hardware(Some(f)),
                                    _ => {}
                                }
                            }
                        }
                        let pressure = if tool.paints() {
                            // A click is a stroke too (its press and release are one frame
                            // apart).
                            let down = act.is_pointer_button_down_on()
                                || act.dragged()
                                || act.drag_started()
                                || act.clicked()
                                || act.secondary_clicked();
                            it.pen.sample(
                                tools.pressure,
                                down,
                                ptr,
                                ui.input(|i| i.time),
                                pen as f32,
                            )
                        } else {
                            1.0
                        };
                        if !it.held_off {
                            let finger = it.finger;
                            tool_interaction(
                                pressure,
                                pen as f32,
                                tools.shape_kind,
                                &act,
                                it,
                                tool,
                                ptr,
                                press,
                                mods,
                                view.selection,
                                view.frame,
                                zoom,
                                finger,
                                &mut ev,
                            );
                        }
                        if let Some(shape) = &it.shape {
                            let mut pts = shape.outline();
                            if it.building {
                                pts.pop();
                                if let Some(h) = resp.hover_pos() {
                                    pts.push(to_img(h));
                                }
                            }
                            ants(&mut polyline(&pts).into_iter());
                        }
                        match tool {
                            Tool::Brush | Tool::Clone => {
                                if let Some(p) = resp.hover_pos() {
                                    let r = tools.pen_size as f32 * zoom / 2.0;
                                    let (w, b) = (
                                        Stroke::new(1.0, Color32::WHITE),
                                        Stroke::new(1.0, Color32::BLACK),
                                    );
                                    match tools.brush {
                                        Brush::Circle => {
                                            painter.circle_stroke(p, r.max(2.0), w);
                                            painter.circle_stroke(p, r.max(2.0) + 1.0, b);
                                        }
                                        Brush::Square => {
                                            let q = Rect::from_center_size(
                                                p,
                                                Vec2::splat(2.0 * r.max(2.0)),
                                            );
                                            painter.rect_stroke(
                                                q,
                                                0.0,
                                                w,
                                                egui::StrokeKind::Inside,
                                            );
                                            painter.rect_stroke(
                                                q,
                                                0.0,
                                                b,
                                                egui::StrokeKind::Outside,
                                            );
                                        }
                                    }
                                }
                                resp.clone().on_hover_cursor(egui::CursorIcon::None);
                            }
                            Tool::Heal => {
                                let r = (tools.heal_size as f32 / 2.0).max(1.0) * zoom;
                                let ring = |c: Pos2| {
                                    painter.circle_stroke(
                                        c,
                                        r.max(2.0),
                                        Stroke::new(1.0, Color32::WHITE),
                                    );
                                    painter.circle_stroke(
                                        c,
                                        r.max(2.0) + 1.0,
                                        Stroke::new(1.0, Color32::BLACK),
                                    );
                                };
                                for p in &it.heal {
                                    painter.circle_filled(
                                        to_scr(*p),
                                        r.max(2.0),
                                        Color32::from_white_alpha(60),
                                    );
                                }
                                if let Some(p) = resp.hover_pos() {
                                    ring(p);
                                }
                                resp.clone().on_hover_cursor(egui::CursorIcon::None);
                            }
                            Tool::Eyedropper => {
                                if resp.clicked()
                                    && let Some(p) = hover
                                {
                                    ev.push(Event::Picked(sample(
                                        &doc.img,
                                        doc.stack.active_alpha(),
                                        p.x as usize,
                                        p.y as usize,
                                        tools.sample as usize,
                                    )));
                                }
                                resp.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
                            }
                            Tool::Text => {
                                resp.clone().on_hover_cursor(egui::CursorIcon::Text);
                            }
                            Tool::Gradient => {
                                // UX-180: the drag, while it is made.
                                if let (Some(a), Some(b)) = (it.drag_from, it.drag_to) {
                                    let (a, b) = (to_scr(a), to_scr(b));
                                    painter.line_segment([a, b], Stroke::new(3.0, Color32::BLACK));
                                    painter.line_segment([a, b], Stroke::new(1.0, Color32::WHITE));
                                }
                                resp.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
                            }
                            Tool::Shape => {
                                // S-2: the outline while dragging, dark under light.
                                if let (Some(a), Some(b)) = (it.drag_from, it.drag_to) {
                                    let b = super::tools::constrain_shape(
                                        tools.shape_kind,
                                        a,
                                        b,
                                        ui.input(|i| i.modifiers.shift),
                                    );
                                    draw_shape_outline(
                                        &painter,
                                        tools.shape_kind,
                                        to_scr(a),
                                        to_scr(b),
                                        tools.shape_width as f32 * zoom,
                                        tools.shape_radius as f32 * zoom,
                                    );
                                }
                                act.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
                            }
                            Tool::Ruler => {
                                // UX-177: the line, dark under light, with ends.
                                if let Some((a, b)) = view.ruler {
                                    let (a, b) = (to_scr(a), to_scr(b));
                                    painter.line_segment([a, b], Stroke::new(3.0, Color32::BLACK));
                                    painter.line_segment([a, b], Stroke::new(1.0, Color32::WHITE));
                                    for p in [a, b] {
                                        painter.circle_stroke(
                                            p,
                                            3.0,
                                            Stroke::new(1.0, Color32::WHITE),
                                        );
                                    }
                                }
                                resp.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
                            }
                            Tool::Move => {
                                // A plain move's offset while it is dragged.
                                let off = match (it.drag_from, it.drag_to) {
                                    (Some(a), Some(b)) => {
                                        vec2((b.x - a.x).round(), (b.y - a.y).round())
                                    }
                                    _ => Vec2::ZERO,
                                };
                                let mut zone = None;
                                if let Some(f) = view.frame {
                                    // M-7: the frame and its eight handles, where
                                    // the transform (and a plain drag) take them.
                                    let (corners, _) = frame_points(&f);
                                    let at =
                                        |(x, y): (f64, f64)| to_scr(pos2(x as f32, y as f32) + off);
                                    // Drawn 2 screen pixels outside the content,
                                    // so the line does not hide its edge.
                                    let corners = outset(corners.map(at), 2.0);
                                    let mid = |a: Pos2, b: Pos2| a.lerp(b, 0.5);
                                    let mids = [
                                        mid(corners[0], corners[1]),
                                        mid(corners[1], corners[2]),
                                        mid(corners[2], corners[3]),
                                        mid(corners[3], corners[0]),
                                    ];
                                    for i in 0..4 {
                                        let seg = [corners[i], corners[(i + 1) % 4]];
                                        painter.line_segment(seg, Stroke::new(3.0, Color32::BLACK));
                                        painter.line_segment(seg, Stroke::new(1.0, Color32::WHITE));
                                    }
                                    for q in corners.iter().chain(&mids) {
                                        let h = Rect::from_center_size(*q, vec2(7.0, 7.0));
                                        painter.rect_filled(h, 0.0, Color32::WHITE);
                                        painter.rect_stroke(
                                            h,
                                            0.0,
                                            Stroke::new(1.0, Color32::BLACK),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let over = it.transform_drag.map(|(z, ..)| z).or_else(|| {
                                        act.hover_pos()
                                            .map(|p| frame_zone(&f, to_img(p), zoom, it.finger))
                                    });
                                    zone = over;
                                    if let (Zone::Rotate, Some(p)) =
                                        (over.unwrap_or(Zone::Move), act.hover_pos())
                                    {
                                        // No turn cursor exists: a small arc with
                                        // an arrowhead beside the pointer says it.
                                        let c = p + vec2(14.0, 14.0);
                                        let pts: Vec<Pos2> = (0..=12)
                                            .map(|k| {
                                                let t = -2.4 + k as f32 * 0.4;
                                                c + vec2(t.cos(), t.sin()) * 6.0
                                            })
                                            .collect();
                                        let end = *pts.last().unwrap();
                                        painter.add(egui::Shape::line(
                                            pts,
                                            Stroke::new(2.0, Color32::WHITE),
                                        ));
                                        painter.arrow(
                                            end,
                                            vec2(-2.0, 3.5),
                                            Stroke::new(2.0, Color32::WHITE),
                                        );
                                    }
                                } else if let (Some(r), Some(_)) = (view.layer_bounds, it.drag_from)
                                {
                                    // No frame (a group): the outline where it will go.
                                    let r = Rect::from_min_size(
                                        pos2(r.x as f32, r.y as f32) + off,
                                        vec2(r.w as f32, r.h as f32),
                                    );
                                    let q = Rect::from_two_pos(to_scr(r.min), to_scr(r.max));
                                    painter.rect_stroke(
                                        q,
                                        0.0,
                                        Stroke::new(1.0, Color32::BLACK),
                                        egui::StrokeKind::Outside,
                                    );
                                    painter.rect_stroke(
                                        q,
                                        0.0,
                                        Stroke::new(1.0, Color32::WHITE),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if let (Some(a), Some(b)) = (it.drag_from, it.drag_to) {
                                    painter.arrow(
                                        to_scr(a),
                                        (b - a) * zoom,
                                        Stroke::new(2.0, Color32::WHITE),
                                    );
                                }
                                it.zone = zone;
                                act.clone().on_hover_cursor(match zone {
                                    Some(Zone::Scale(Handle::L | Handle::R)) => {
                                        egui::CursorIcon::ResizeHorizontal
                                    }
                                    Some(Zone::Scale(Handle::T | Handle::B)) => {
                                        egui::CursorIcon::ResizeVertical
                                    }
                                    Some(Zone::Scale(Handle::LT | Handle::RB)) => {
                                        egui::CursorIcon::ResizeNwSe
                                    }
                                    Some(Zone::Scale(_)) => egui::CursorIcon::ResizeNeSw,
                                    Some(Zone::Rotate) => egui::CursorIcon::Crosshair,
                                    _ if it.drag_from.is_some() || it.transform_drag.is_some() => {
                                        egui::CursorIcon::Grabbing
                                    }
                                    _ => egui::CursorIcon::Move,
                                });
                            }
                            _ => {
                                let over_sel = resp
                                    .hover_pos()
                                    .map(to_img)
                                    .is_some_and(|p| view.selection.is_some_and(|s| s.contains(p)));
                                let moving = it.moving_from.is_some();
                                resp.clone().on_hover_cursor(if moving {
                                    egui::CursorIcon::Grabbing
                                } else if over_sel
                                    && combine_of(mods) == Combine::Replace
                                    && !it.building
                                {
                                    egui::CursorIcon::Move
                                } else {
                                    egui::CursorIcon::Crosshair
                                });
                            }
                        }
                    }
                    // Drawn after the match (above everything).
                    Mode::Crop(_) => {}
                    Mode::Drags => {
                        let gold = Color32::from_rgb(255, 210, 0);
                        let (arrows, nodes) = (view.arrows, view.nodes);
                        // UX-425: the frame, with its corners as handles
                        // large enough to grab.
                        if view.outline.len() > 1 {
                            let mut pts: Vec<Pos2> =
                                view.outline.iter().map(|p| to_scr(*p)).collect();
                            pts.push(pts[0]);
                            painter.add(egui::Shape::line(
                                pts.clone(),
                                Stroke::new(3.0, Color32::from_black_alpha(160)),
                            ));
                            painter.add(egui::Shape::line(pts, Stroke::new(1.5, gold)));
                        }
                        let handle = if view.outline.is_empty() { 3.0 } else { 6.0 };
                        for n in nodes {
                            painter.circle_filled(
                                to_scr(*n),
                                handle,
                                Color32::from_white_alpha(200),
                            );
                            painter.circle_stroke(
                                to_scr(*n),
                                handle + 0.5,
                                Stroke::new(1.0, Color32::BLACK),
                            );
                        }
                        for (a, b) in arrows {
                            painter.arrow(to_scr(*a), (*b - *a) * zoom, Stroke::new(2.0, gold));
                        }
                        if resp.drag_started() {
                            it.drag_from = press;
                            it.op_path = press.into_iter().collect();
                        }
                        if resp.dragged()
                            && let Some(b) = ptr
                        {
                            it.drag_to = Some(b);
                            if it.op_path.last().is_none_or(|l| l.distance(b) >= 1.0) {
                                it.op_path.push(b);
                            }
                        }
                        if view.path_op {
                            // UX-209: the path itself.
                            let pts: Vec<Pos2> = it.op_path.iter().map(|p| to_scr(*p)).collect();
                            painter.add(egui::Shape::line(pts, Stroke::new(2.0, Color32::WHITE)));
                        } else if let (Some(a), Some(b)) = (it.drag_from, it.drag_to) {
                            painter.arrow(
                                to_scr(a),
                                (b - a) * zoom,
                                Stroke::new(2.0, Color32::WHITE),
                            );
                        }
                        if resp.drag_stopped() {
                            if let (Some(a), Some(b)) = (it.drag_from, it.drag_to)
                                && a.distance(b) >= 1.0
                            {
                                ev.push(Event::OpDrag(a, b));
                            }
                            if !it.op_path.is_empty() {
                                ev.push(Event::OpPath(std::mem::take(&mut it.op_path)));
                            }
                            it.drag_from = None;
                            it.drag_to = None;
                        }
                        // A click is a drag that ends where it starts (Lens
                        // blur's focus).
                        if resp.clicked()
                            && let Some(p) = ptr
                        {
                            ev.push(Event::OpDrag(p, p));
                            ev.push(Event::OpPath(vec![p]));
                        }
                        resp.clone().on_hover_cursor(egui::CursorIcon::Grab);
                    }
                    Mode::Rubber { roi, from, to } => {
                        if resp.drag_started() {
                            it.rubber_from = press;
                        }
                        if let (Some(a), Some(b)) = (it.rubber_from, ptr)
                            && resp.dragged()
                        {
                            ev.push(Event::RubberSet(a, b));
                        }
                        if resp.double_clicked() {
                            ev.push(Event::RubberApply);
                        }
                        draw_rubber_grid(&painter, roi, from, to, &to_scr, zoom);
                        resp.clone().on_hover_cursor(egui::CursorIcon::Grab);
                    }
                    Mode::Place {
                        rect,
                        tex: ftex,
                        orig,
                    } => {
                        let srect = Rect::from_min_max(to_scr(rect.min), to_scr(rect.max));
                        painter.image(ftex, srect, full_uv, Color32::WHITE);
                        let corners = [
                            rect.left_top(),
                            rect.right_top(),
                            rect.right_bottom(),
                            rect.left_bottom(),
                            rect.left_top(),
                        ];
                        ants(&mut polyline(&corners).into_iter());
                        for c in &corners[..4] {
                            let h = Rect::from_center_size(to_scr(*c), Vec2::splat(8.0));
                            painter.rect_filled(h, 1.0, Color32::WHITE);
                            painter.rect_stroke(
                                h,
                                1.0,
                                Stroke::new(1.0, Color32::BLACK),
                                egui::StrokeKind::Middle,
                            );
                        }
                        let grab = grab_reach(it.finger) / zoom;
                        let handle_at = |p: Pos2| -> Option<Handle> {
                            let tol = grab;
                            let (l, r, t, b) = (
                                (p.x - rect.left()).abs() < tol,
                                (p.x - rect.right()).abs() < tol,
                                (p.y - rect.top()).abs() < tol,
                                (p.y - rect.bottom()).abs() < tol,
                            );
                            let inside_x = p.x > rect.left() - tol && p.x < rect.right() + tol;
                            let inside_y = p.y > rect.top() - tol && p.y < rect.bottom() + tol;
                            Some(match (l, r, t, b) {
                                (true, _, true, _) => Handle::LT,
                                (_, true, true, _) => Handle::RT,
                                (true, _, _, true) => Handle::LB,
                                (_, true, _, true) => Handle::RB,
                                (true, ..) if inside_y => Handle::L,
                                (_, true, ..) if inside_y => Handle::R,
                                (_, _, true, _) if inside_x => Handle::T,
                                (_, _, _, true) if inside_x => Handle::B,
                                _ if rect.contains(p) => Handle::Move,
                                _ => return None,
                            })
                        };
                        let hover_h = resp.hover_pos().map(to_img).and_then(handle_at);
                        resp.clone().on_hover_cursor(match hover_h {
                            Some(Handle::Move) => egui::CursorIcon::Move,
                            Some(Handle::L | Handle::R) => egui::CursorIcon::ResizeHorizontal,
                            Some(Handle::T | Handle::B) => egui::CursorIcon::ResizeVertical,
                            Some(Handle::LT | Handle::RB) => egui::CursorIcon::ResizeNwSe,
                            Some(Handle::RT | Handle::LB) => egui::CursorIcon::ResizeNeSw,
                            None => egui::CursorIcon::Default,
                        });
                        if resp.double_clicked() {
                            if ptr.is_some_and(|p| rect.contains(p)) {
                                ev.push(Event::PlaceAccept);
                            }
                        } else if resp.clicked() && mods.shift {
                            // Shift-click: back to the fragment's original size.
                            ev.push(Event::PlaceSet(Rect::from_min_size(rect.min, orig)));
                        } else if resp.drag_started() {
                            if let Some(p) = press {
                                it.place_drag = handle_at(p).map(|h| (h, rect, p));
                            }
                        } else if resp.dragged()
                            && let (Some((h, r0, p0)), Some(p)) = (it.place_drag, ptr)
                        {
                            ev.push(Event::PlaceSet(drag_rect(
                                h,
                                r0,
                                p - p0,
                                mods.command,
                                orig,
                            )));
                        }
                        if resp.drag_stopped() {
                            it.place_drag = None;
                        }
                    }
                }
                if let Mode::Crop(b) = mode {
                    let img = vec2(iw as f32, ih as f32);
                    let corners = b.corners().map(to_scr);
                    // Dim what will be cut away: a ring between the picture's
                    // edge and the frame.
                    let outer = [
                        resp.rect.left_top(),
                        resp.rect.right_top(),
                        resp.rect.right_bottom(),
                        resp.rect.left_bottom(),
                    ];
                    let mut mesh = egui::Mesh::default();
                    let dim = Color32::from_black_alpha(150);
                    for k in 0..4 {
                        let i = mesh.vertices.len() as u32;
                        for p in [
                            outer[k],
                            outer[(k + 1) % 4],
                            corners[(k + 1) % 4],
                            corners[k],
                        ] {
                            mesh.colored_vertex(p, dim);
                        }
                        mesh.add_triangle(i, i + 1, i + 2);
                        mesh.add_triangle(i, i + 2, i + 3);
                    }
                    painter.add(EShape::mesh(mesh));
                    // Rule of thirds, the frame and its handles.
                    let thirds = Stroke::new(1.0, Color32::from_white_alpha(90));
                    let (hw, hh) = (b.size.x / 2.0, b.size.y / 2.0);
                    for t in [-1.0 / 3.0, 1.0 / 3.0] {
                        painter.line_segment(
                            [
                                to_scr(b.to_world(b.size.x * t, -hh)),
                                to_scr(b.to_world(b.size.x * t, hh)),
                            ],
                            thirds,
                        );
                        painter.line_segment(
                            [
                                to_scr(b.to_world(-hw, b.size.y * t)),
                                to_scr(b.to_world(hw, b.size.y * t)),
                            ],
                            thirds,
                        );
                    }
                    let mut ring = corners.to_vec();
                    ring.push(corners[0]);
                    painter.add(EShape::line(ring, Stroke::new(1.5, Color32::WHITE)));
                    for (u, v) in [
                        (-1.0, -1.0),
                        (0.0, -1.0),
                        (1.0, -1.0),
                        (1.0, 0.0),
                        (1.0, 1.0),
                        (0.0, 1.0),
                        (-1.0, 1.0),
                        (-1.0, 0.0),
                    ] {
                        let c = to_scr(b.to_world(u * hw, v * hh));
                        let h = Rect::from_center_size(c, Vec2::splat(9.0));
                        painter.rect_filled(h, 1.0, Color32::WHITE);
                        painter.rect_stroke(
                            h,
                            1.0,
                            Stroke::new(1.0, Color32::BLACK),
                            egui::StrokeKind::Middle,
                        );
                    }
                    if b.angle != 0.0 {
                        painter.text(
                            to_scr(b.to_world(0.0, -hh)) + vec2(0.0, -14.0),
                            egui::Align2::CENTER_BOTTOM,
                            format!("{:.1}°", b.angle),
                            egui::FontId::proportional(13.0),
                            Color32::WHITE,
                        );
                    }
                    let tol = (grab_reach(it.finger) + 1.0) / zoom;
                    let hover_grip = resp
                        .hover_pos()
                        .map(to_img)
                        .map(|p| b.grip_for(p, tol, img));
                    let active = it.crop_drag.map(|d| d.0).or(hover_grip);
                    resp.clone().on_hover_cursor(match active {
                        Some(Grip::Move) => egui::CursorIcon::Move,
                        Some(Grip::Draw) => egui::CursorIcon::Crosshair,
                        Some(Grip::Turn) => egui::CursorIcon::Alias,
                        Some(Grip::Side(0, _)) => egui::CursorIcon::ResizeVertical,
                        Some(Grip::Side(_, 0)) => egui::CursorIcon::ResizeHorizontal,
                        Some(Grip::Side(x, y)) if x == y => egui::CursorIcon::ResizeNwSe,
                        Some(Grip::Side(..)) => egui::CursorIcon::ResizeNeSw,
                        None => egui::CursorIcon::Default,
                    });
                    let out = outside.as_ref();
                    let started = resp.drag_started() || out.is_some_and(|o| o.drag_started());
                    let dragging = resp.dragged() || out.is_some_and(|o| o.dragged());
                    let stopped = resp.drag_stopped() || out.is_some_and(|o| o.drag_stopped());
                    let pointer = resp
                        .interact_pointer_pos()
                        .or_else(|| out.and_then(|o| o.interact_pointer_pos()))
                        .map(to_img);
                    if resp.double_clicked() {
                        ev.push(Event::CropApply);
                    } else if started {
                        let origin = ui
                            .input(|i| i.pointer.press_origin())
                            .map(to_img)
                            .or(pointer);
                        if let Some(p) = origin {
                            it.crop_drag = Some((b.grip_for(p, tol, img), b, p));
                        }
                    } else if dragging && let (Some((g, b0, p0)), Some(p)) = (it.crop_drag, pointer)
                    {
                        // UX-163: Snap puts the frame's edges on guides and the grid.
                        let p = if tools.snap {
                            crop_snap_pointer(
                                &b0,
                                g,
                                p0,
                                p,
                                tools.grid_size as f32,
                                &doc.guides,
                                8.0 / zoom,
                            )
                        } else {
                            p
                        };
                        ev.push(Event::CropSet(b0.dragged(g, p0, p, img)));
                    }
                    if stopped {
                        it.crop_drag = None;
                    }
                    if let Some(o) = out
                        && it.crop_drag.is_none()
                        && o.hovered()
                        && !resp.hovered()
                    {
                        o.clone().on_hover_cursor(egui::CursorIcon::Alias);
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        ev.push(Event::CropApply);
                    }
                }
                if tools.animate
                    && (view.selection.is_some()
                        || it.shape.is_some()
                        || matches!(mode, Mode::Place { .. }))
                {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(MARCH_MS));
                }
            });
        });
    doc.view_center = seen_center;
    ev
}

#[allow(clippy::too_many_arguments)]
fn tool_interaction(
    pressure: f32,
    tools_pen: f32,
    shape_kind: crate::ops::shapes::Kind,
    resp: &egui::Response,
    it: &mut Interaction,
    tool: Tool,
    ptr: Option<Pos2>,
    press: Option<Pos2>,
    mods: egui::Modifiers,
    selection: Option<&Selection>,
    frame: Option<Frame>,
    zoom: f32,
    finger: bool,
    ev: &mut Vec<Event>,
) {
    let combine = combine_of(mods);
    // Dragging inside the selection (no modifier) moves it.
    let starts_move = |p: Option<Pos2>| {
        tool.is_selection()
            && tool != Tool::Polygon
            && combine == Combine::Replace
            && p.is_some_and(|p| selection.is_some_and(|s| s.contains(p)))
    };
    if it.moving_from.is_some() {
        if resp.drag_stopped() {
            if let (Some(a), Some(b)) = (it.moving_from, ptr) {
                ev.push(Event::MoveSelection(
                    (b.x - a.x).round() as i64,
                    (b.y - a.y).round() as i64,
                ));
            }
            it.moving_from = None;
        }
        return;
    }
    match tool {
        Tool::Rect | Tool::Ellipse => {
            if resp.drag_started() {
                if starts_move(press) {
                    it.moving_from = press;
                    return;
                }
                it.drag_from = press;
                it.combine = Some(combine);
            }
            if let (Some(a), Some(b)) = (it.drag_from, ptr)
                && resp.dragged()
            {
                // Shift while dragging (with Replace) keeps it square/round.
                let b = if mods.shift && it.combine == Some(Combine::Replace) {
                    let d = b - a;
                    let s = d.x.abs().max(d.y.abs());
                    a + vec2(s * d.x.signum(), s * d.y.signum())
                } else {
                    b
                };
                it.shape = Some(if tool == Tool::Rect {
                    Shape::Rect(a, b)
                } else {
                    Shape::Ellipse(a, b)
                });
            }
            if resp.drag_stopped() {
                if let Some(s) = it.shape.take() {
                    ev.push(Event::ShapeDone(s, it.combine.unwrap_or(Combine::Replace)));
                }
                it.drag_from = None;
            } else if resp.clicked() && combine == Combine::Replace {
                ev.push(Event::Deselect);
            }
        }
        Tool::Lasso => {
            if resp.drag_started() {
                if starts_move(press) {
                    it.moving_from = press;
                    return;
                }
                it.shape = press.map(|p| Shape::Lasso(vec![p]));
                it.combine = Some(combine);
            }
            if resp.dragged()
                && let (Some(Shape::Lasso(v)), Some(p)) = (&mut it.shape, ptr)
                && v.last().is_none_or(|l| l.distance(p) >= 1.0)
            {
                v.push(p);
            }
            if resp.drag_stopped() {
                if let Some(s) = it.shape.take() {
                    ev.push(Event::ShapeDone(s, it.combine.unwrap_or(Combine::Replace)));
                }
            } else if resp.clicked() && combine == Combine::Replace {
                ev.push(Event::Deselect);
            }
        }
        Tool::Polygon => {
            if resp.double_clicked() {
                if it.building
                    && let Some(Shape::Polygon(mut v)) = it.shape.take()
                {
                    v.pop(); // the vertex the double-click's first click added
                    it.building = false;
                    ev.push(Event::ShapeDone(
                        Shape::Polygon(v),
                        it.combine.unwrap_or(Combine::Replace),
                    ));
                }
                return;
            }
            if resp.clicked()
                && let Some(p) = ptr
            {
                match (&mut it.shape, it.building) {
                    (Some(Shape::Polygon(v)), true) => v.push(p),
                    _ => {
                        it.shape = Some(Shape::Polygon(vec![p]));
                        it.building = true;
                        it.combine = Some(combine);
                    }
                }
            }
        }
        Tool::Wand => {
            if resp.drag_started() && starts_move(press) {
                it.moving_from = press;
            } else if resp.clicked()
                && let Some(p) = ptr
            {
                ev.push(Event::WandClick(p, combine));
            }
        }
        Tool::Text => {
            if resp.drag_started() && starts_move(press) {
                it.moving_from = press;
            } else if resp.clicked()
                && let Some(p) = ptr
            {
                ev.push(Event::TextAt(p, combine));
            }
        }
        Tool::Brush | Tool::Clone => {
            let secondary =
                resp.secondary_clicked() || resp.dragged_by(egui::PointerButton::Secondary);
            if mods.shift && resp.clicked() {
                if let Some(p) = ptr {
                    ev.push(Event::CloneRef(p));
                }
                return;
            }
            if resp.drag_started() || resp.clicked() || resp.secondary_clicked() {
                ev.push(Event::BrushDown { erase: secondary });
            }
            if (resp.dragged() || resp.drag_started() || resp.clicked() || resp.secondary_clicked())
                && let Some(p) = ptr
            {
                ev.push(Event::BrushDab(p, pressure));
            }
            if resp.drag_stopped() || resp.clicked() || resp.secondary_clicked() {
                ev.push(Event::BrushUp);
            }
        }
        Tool::Heal => {
            let r = (tools_pen / 2.0).max(1.0);
            if (resp.drag_started() || resp.clicked())
                && let Some(p) = press.or(ptr)
            {
                it.heal = vec![p];
            }
            if resp.dragged()
                && let Some(p) = ptr
                && it.heal.last().is_some_and(|l| l.distance(p) >= r)
            {
                it.heal.push(p);
            }
            if (resp.drag_stopped() || resp.clicked()) && !it.heal.is_empty() {
                ev.push(Event::Heal(std::mem::take(&mut it.heal)));
            }
        }
        Tool::Object => {
            if resp.clicked()
                && let Some(p) = ptr
            {
                ev.push(Event::ObjectAt(p, combine));
            }
        }
        Tool::Move => {
            if resp.drag_started()
                && let Some(p) = press
            {
                // M-8: a handle, the turn zone, or (while a transform is
                // open) anywhere adjusts the transform; otherwise a plain
                // move (M-2).
                let zone = frame.map(|f| (f, frame_zone(&f, p, zoom, finger)));
                match zone {
                    Some((f, z)) if z != Zone::Move || f.open || f.lifts => {
                        it.transform_drag = Some((z, f.affine, p));
                    }
                    _ => it.drag_from = Some(p),
                }
            }
            if resp.dragged()
                && let Some(b) = ptr
            {
                if let (Some((z, a0, p0)), Some(f)) = (it.transform_drag, frame) {
                    let a = transform_drag(f.bounds, z, a0, p0, b, mods.shift);
                    if a != f.affine {
                        ev.push(Event::Transform(a));
                    }
                } else if it.drag_from.is_some() {
                    it.drag_to = Some(b);
                }
            }
            if resp.drag_stopped() {
                if let (Some(a), Some(b)) = (it.drag_from, it.drag_to) {
                    let (dx, dy) = ((b.x - a.x).round() as i64, (b.y - a.y).round() as i64);
                    if dx != 0 || dy != 0 {
                        ev.push(Event::MoveLayer(dx, dy));
                    }
                }
                it.drag_from = None;
                it.drag_to = None;
                it.transform_drag = None;
            }
        }
        Tool::Ruler => {
            if resp.drag_started() {
                it.drag_from = press;
            }
            if resp.dragged()
                && let Some(b) = ptr
            {
                it.drag_to = Some(b);
            }
            if let (Some(a), Some(b)) = (it.drag_from, it.drag_to)
                && (resp.dragged() || resp.drag_stopped())
                && a != b
            {
                ev.push(Event::Measure(a, b));
            }
            if resp.drag_stopped() {
                it.drag_from = None;
                it.drag_to = None;
            }
        }
        Tool::Gradient => {
            if resp.drag_started() {
                it.drag_from = press;
            }
            if resp.dragged()
                && let Some(b) = ptr
            {
                it.drag_to = Some(b);
            }
            if resp.drag_stopped() {
                if let (Some(a), Some(b)) = (it.drag_from, it.drag_to)
                    && a.distance(b) >= 1.0
                {
                    ev.push(Event::Gradient(a, b));
                }
                it.drag_from = None;
                it.drag_to = None;
            }
        }
        Tool::Shape => {
            // S-2: the shape's two points; Shift constrains the second.
            if resp.drag_started() {
                it.drag_from = press;
            }
            if resp.dragged()
                && let Some(b) = ptr
            {
                it.drag_to = Some(b);
            }
            if resp.drag_stopped() {
                if let (Some(a), Some(b)) = (it.drag_from, it.drag_to) {
                    let b = super::tools::constrain_shape(shape_kind, a, b, mods.shift);
                    if a.distance(b) >= crate::ops::shapes::MIN_DRAG as f32 {
                        ev.push(Event::Shape(a, b));
                    }
                }
                it.drag_from = None;
                it.drag_to = None;
            }
        }
        Tool::Eyedropper | Tool::Crop => {}
    }
}

/// S-2: the outline of the shape being dragged, in screen coordinates,
/// drawn dark under light so it shows on any picture. `width` and
/// `radius` are in screen pixels.
fn draw_shape_outline(
    painter: &egui::Painter,
    kind: crate::ops::shapes::Kind,
    a: Pos2,
    b: Pos2,
    width: f32,
    radius: f32,
) {
    use crate::ops::shapes::{Kind, head_length};
    let strokes = [
        Stroke::new(3.0, Color32::BLACK),
        Stroke::new(1.0, Color32::WHITE),
    ];
    match kind {
        Kind::Rectangle | Kind::Rounded => {
            let r = Rect::from_two_pos(a, b);
            let radius = if kind == Kind::Rounded {
                radius.min(r.width() / 2.0).min(r.height() / 2.0)
            } else {
                0.0
            };
            for s in strokes {
                painter.rect_stroke(r, radius, s, egui::StrokeKind::Middle);
            }
        }
        Kind::Ellipse => {
            let r = Rect::from_two_pos(a, b);
            for s in strokes {
                painter.add(EShape::ellipse_stroke(r.center(), r.size() / 2.0, s));
            }
        }
        Kind::Line => {
            for s in strokes {
                painter.line_segment([a, b], s);
            }
        }
        Kind::Arrow => {
            let d = b - a;
            let len = d.length().max(1e-3);
            let l = (head_length(width.max(1.0) as f64) as f32).min(len);
            let u = d / len;
            let n = vec2(-u.y, u.x) * (l * 0.4);
            let base = b - u * l;
            for s in strokes {
                painter.line_segment([a, base], s);
                painter.add(EShape::closed_line(vec![b, base + n, base - n], s));
            }
        }
    }
}

/// UX-159: where a coordinate lands when snapping: the nearest guide of its
/// direction within `tol` image pixels, else `grid`.
pub fn snap_axis(v: f32, grid: f32, guides: &[(bool, f32)], vertical: bool, tol: f32) -> f32 {
    guides
        .iter()
        .filter(|(vert, _)| *vert == vertical)
        .map(|(_, g)| *g)
        .filter(|g| (g - v).abs() <= tol)
        .min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()))
        .unwrap_or(grid)
}

/// UX-159: the ruler's step in image pixels: the first of 1, 2, 5, 10, 20,
/// 50, ... whose cell is at least 50 screen pixels wide.
pub fn ruler_step(zoom: f32) -> f32 {
    let mut step = 1.0f32;
    loop {
        for m in [1.0, 2.0, 5.0] {
            if step * m * zoom >= 50.0 {
                return step * m;
            }
        }
        step *= 10.0;
        if step > 1e9 {
            return step;
        }
    }
}

/// UX-162: where a guide pulled out of a ruler lands: the pointer's
/// position along the axis in picture pixels, rounded to a whole pixel, and
/// only when the pointer was let go over the picture, past the ruler strip
/// (letting go on the ruler, or outside, drops the guide). `vertical` is a
/// guide that is a vertical line (pulled from the left ruler).
pub fn guide_from_pull(
    vertical: bool,
    pointer: Pos2,
    rect: Rect,
    zoom: f32,
    strip: f32,
) -> Option<f32> {
    let (v, len) = if vertical {
        (pointer.x - rect.left(), rect.width())
    } else {
        (pointer.y - rect.top(), rect.height())
    };
    (v > strip && v < len).then(|| (v / zoom).round())
}

/// UX-162: the two ruler strips take a drag; a guide follows the pointer
/// and stays where it is let go. Claimed before the tools see the press
/// (the strips are on top of the canvas).
fn pull_guides(ui: &mut egui::Ui, doc: &mut Doc, rect: Rect, clip: Rect, zoom: f32, snap: bool) {
    let vis = rect.intersect(clip);
    if vis.width() <= 0.0 || vis.height() <= 0.0 {
        return;
    }
    let t = 16.0;
    let strips = [
        (
            false,
            "Top ruler",
            Rect::from_min_max(vis.min, pos2(vis.right(), vis.top() + t)),
        ),
        (
            true,
            "Left ruler",
            Rect::from_min_max(vis.min, pos2(vis.left() + t, vis.bottom())),
        ),
    ];
    for (vertical, name, strip) in strips {
        let r = ui.interact(strip, ui.id().with(name), Sense::drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, name));
        let r = r.on_hover_cursor(if vertical {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
        let Some(p) = r.interact_pointer_pos() else {
            continue;
        };
        let mut land = guide_from_pull(vertical, p, rect, zoom, t);
        if snap && let Some(at) = land {
            let g = merge_with_guide(at, doc, vertical);
            land = Some(g);
        }
        if r.dragged()
            && let Some(at) = land
        {
            let x = rect.left() + at * zoom;
            let y = rect.top() + at * zoom;
            let (a, b) = if vertical {
                (pos2(x, rect.top()), pos2(x, rect.bottom()))
            } else {
                (pos2(rect.left(), y), pos2(rect.right(), y))
            };
            ui.painter()
                .with_clip_rect(clip)
                .line_segment([a, b], Stroke::new(1.0, Color32::from_rgb(0, 200, 220)));
        }
        if r.drag_stopped()
            && let Some(at) = land
        {
            doc.guides.push((vertical, at));
        }
    }
}

/// With Snap on, a guide pulled within a pixel of another lands on it (no
/// duplicate lines); otherwise where it is.
fn merge_with_guide(at: f32, doc: &Doc, vertical: bool) -> f32 {
    doc.guides
        .iter()
        .filter(|(v, _)| *v == vertical)
        .map(|(_, g)| *g)
        .find(|g| (g - at).abs() <= 1.0)
        .unwrap_or(at)
}

/// UX-159: the guides, in cyan, across the picture.
fn draw_guides(painter: &egui::Painter, rect: Rect, clip: Rect, guides: &[(bool, f32)], zoom: f32) {
    let vis = rect.intersect(clip);
    let line = Stroke::new(1.0, Color32::from_rgb(0, 200, 230));
    for (vertical, at) in guides {
        if *vertical {
            let x = (rect.left() + at * zoom).round() + 0.5;
            if x >= vis.left() && x <= vis.right() {
                painter.line_segment([pos2(x, vis.top()), pos2(x, vis.bottom())], line);
            }
        } else {
            let y = (rect.top() + at * zoom).round() + 0.5;
            if y >= vis.top() && y <= vis.bottom() {
                painter.line_segment([pos2(vis.left(), y), pos2(vis.right(), y)], line);
            }
        }
    }
}

/// UX-159: rulers along the top and left edges of what is in view, in image
/// pixels, labeled at [`ruler_step`].
fn draw_rulers(painter: &egui::Painter, rect: Rect, clip: Rect, zoom: f32, dark: bool) {
    let vis = rect.intersect(clip);
    if vis.width() <= 0.0 || vis.height() <= 0.0 {
        return;
    }
    let (bg, ink) = if dark {
        (
            Color32::from_rgba_unmultiplied(30, 30, 30, 215),
            Color32::from_gray(200),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(235, 235, 235, 215),
            Color32::from_gray(50),
        )
    };
    let t = 16.0;
    let top = Rect::from_min_max(vis.min, pos2(vis.right(), vis.top() + t));
    let left = Rect::from_min_max(vis.min, pos2(vis.left() + t, vis.bottom()));
    painter.rect_filled(top, 0.0, bg);
    painter.rect_filled(left, 0.0, bg);
    let step = ruler_step(zoom);
    let font = egui::FontId::monospace(9.0);
    let first = ((vis.left() - rect.left()) / zoom / step).floor() as i64;
    let last = ((vis.right() - rect.left()) / zoom / step).ceil() as i64;
    for k in first.max(0)..=last {
        let x = rect.left() + k as f32 * step * zoom;
        if x < vis.left() + t || x > vis.right() {
            continue;
        }
        painter.line_segment(
            [pos2(x, top.bottom() - 6.0), pos2(x, top.bottom())],
            Stroke::new(1.0, ink),
        );
        painter.text(
            pos2(x + 2.0, top.top() + 1.0),
            egui::Align2::LEFT_TOP,
            format!("{}", (k as f32 * step) as i64),
            font.clone(),
            ink,
        );
    }
    let first = ((vis.top() - rect.top()) / zoom / step).floor() as i64;
    let last = ((vis.bottom() - rect.top()) / zoom / step).ceil() as i64;
    for k in first.max(0)..=last {
        let y = rect.top() + k as f32 * step * zoom;
        if y < vis.top() + t || y > vis.bottom() {
            continue;
        }
        painter.line_segment(
            [pos2(left.right() - 6.0, y), pos2(left.right(), y)],
            Stroke::new(1.0, ink),
        );
        painter.text(
            pos2(left.left() + 1.0, y + 2.0),
            egui::Align2::LEFT_TOP,
            format!("{}", (k as f32 * step) as i64),
            font.clone(),
            ink,
        );
    }
}

/// UX-155: `p` moved to the nearest grid crossing, `size` pixels apart.
pub fn snap_to_grid(p: Pos2, size: f32) -> Pos2 {
    if size < 1.0 {
        return p;
    }
    pos2((p.x / size).round() * size, (p.y / size).round() * size)
}

/// UX-163: with Snap on, a drag of a level crop frame lands its
/// moving edges on a guide (within `tol`) or the grid. `to` is the pointer;
/// the result is the pointer moved so the edge that follows it, or (for a
/// move) the nearer of the frame's two edges on each axis, is on the line.
pub fn crop_snap_pointer(
    b: &super::crop::CropBox,
    grip: super::crop::Grip,
    from: Pos2,
    to: Pos2,
    grid: f32,
    guides: &[(bool, f32)],
    tol: f32,
) -> Pos2 {
    use super::crop::Grip;
    if b.angle != 0.0 {
        return to;
    }
    let d = to - from;
    let (hw, hh) = (b.size.x / 2.0, b.size.y / 2.0);
    // The candidate edge positions after the drag, per axis.
    let (xs, ys): (Vec<f32>, Vec<f32>) = match grip {
        Grip::Move => (
            vec![b.center.x - hw + d.x, b.center.x + hw + d.x],
            vec![b.center.y - hh + d.y, b.center.y + hh + d.y],
        ),
        Grip::Side(sx, sy) => (
            if sx == 0 {
                vec![]
            } else {
                vec![b.center.x + sx as f32 * hw + d.x]
            },
            if sy == 0 {
                vec![]
            } else {
                vec![b.center.y + sy as f32 * hh + d.y]
            },
        ),
        Grip::Draw => (vec![to.x], vec![to.y]),
        Grip::Turn => return to,
    };
    let fix = |edges: &[f32], vertical: bool| -> f32 {
        edges
            .iter()
            .map(|&e| {
                let g = if grid >= 1.0 {
                    (e / grid).round() * grid
                } else {
                    e
                };
                snap_axis(e, g, guides, vertical, tol) - e
            })
            // The smallest correction that actually moves onto a line.
            .filter(|c| c.abs() <= tol.max(grid / 2.0))
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or(0.0)
    };
    pos2(to.x + fix(&xs, true), to.y + fix(&ys, false))
}

/// UX-155: the grid lines of `rect` (the picture on screen) that are in
/// `clip`, every `size` image pixels; nothing when the cells would be under
/// 6 screen pixels.
fn draw_grid(painter: &egui::Painter, rect: Rect, clip: Rect, size: f32, zoom: f32) {
    let step = size * zoom;
    if size < 1.0 || step < 6.0 {
        return;
    }
    let vis = rect.intersect(clip);
    if vis.width() <= 0.0 || vis.height() <= 0.0 {
        return;
    }
    let dark = Stroke::new(1.0, Color32::from_black_alpha(90));
    let light = Stroke::new(1.0, Color32::from_white_alpha(110));
    let first_x = ((vis.left() - rect.left()) / step).ceil().max(1.0) as i64;
    let last_x = ((vis.right() - rect.left()) / step).floor() as i64;
    for k in first_x..=last_x {
        let x = (rect.left() + k as f32 * step).round() + 0.5;
        if x >= rect.right() {
            break;
        }
        painter.line_segment([pos2(x, vis.top()), pos2(x, vis.bottom())], dark);
        painter.line_segment(
            [pos2(x + 1.0, vis.top()), pos2(x + 1.0, vis.bottom())],
            light,
        );
    }
    let first_y = ((vis.top() - rect.top()) / step).ceil().max(1.0) as i64;
    let last_y = ((vis.bottom() - rect.top()) / step).floor() as i64;
    for k in first_y..=last_y {
        let y = (rect.top() + k as f32 * step).round() + 0.5;
        if y >= rect.bottom() {
            break;
        }
        painter.line_segment([pos2(vis.left(), y), pos2(vis.right(), y)], dark);
        painter.line_segment(
            [pos2(vis.left(), y + 1.0), pos2(vis.right(), y + 1.0)],
            light,
        );
    }
}

fn draw_rubber_grid(
    painter: &egui::Painter,
    roi: Rect,
    from: Option<Pos2>,
    to: Option<Pos2>,
    to_scr: &dyn Fn(Pos2) -> Pos2,
    zoom: f32,
) {
    // Grid deformed by the drag: each node moves by the displacement
    // weighted like Rubber's influence.
    let n = 10;
    let (a, b) = (from.unwrap_or(roi.center()), to.unwrap_or(roi.center()));
    let d = b - a;
    let infl = |i: f32, pv: f32, lo: f32, hi: f32| -> f32 {
        if i <= lo || i >= hi {
            return 0.0;
        }
        let (u, v) = if i <= pv {
            (i - lo, pv - i)
        } else {
            (hi - i, i - pv)
        };
        u * u / (u * u + v * v).max(1e-6)
    };
    let warp = |p: Pos2| {
        p + d * (infl(p.x, a.x, roi.left(), roi.right()) * infl(p.y, a.y, roi.top(), roi.bottom()))
    };
    let line = Stroke::new(1.0, Color32::from_white_alpha(170));
    for i in 0..=n {
        let f = i as f32 / n as f32;
        let hl: Vec<Pos2> = (0..=40)
            .map(|k| {
                to_scr(warp(pos2(
                    roi.left() + roi.width() * k as f32 / 40.0,
                    roi.top() + roi.height() * f,
                )))
            })
            .collect();
        let vl: Vec<Pos2> = (0..=40)
            .map(|k| {
                to_scr(warp(pos2(
                    roi.left() + roi.width() * f,
                    roi.top() + roi.height() * k as f32 / 40.0,
                )))
            })
            .collect();
        painter.add(EShape::line(hl, line));
        painter.add(EShape::line(vl, line));
    }
    if let (Some(a), Some(b)) = (from, to) {
        painter.arrow(
            to_scr(a),
            (b - a) * zoom,
            Stroke::new(2.0, Color32::from_rgb(255, 210, 0)),
        );
    }
}

/// New placement rect for a handle drag; Ctrl keeps proportions.
fn drag_rect(h: Handle, r: Rect, d: Vec2, proportional: bool, orig: Vec2) -> Rect {
    let (mut l, mut t, mut rr, mut b) = (r.left(), r.top(), r.right(), r.bottom());
    match h {
        Handle::Move => return r.translate(d),
        Handle::L => l += d.x,
        Handle::R => rr += d.x,
        Handle::T => t += d.y,
        Handle::B => b += d.y,
        Handle::LT => {
            l += d.x;
            t += d.y;
        }
        Handle::RT => {
            rr += d.x;
            t += d.y;
        }
        Handle::LB => {
            l += d.x;
            b += d.y;
        }
        Handle::RB => {
            rr += d.x;
            b += d.y;
        }
    }
    if rr - l < 1.0 {
        rr = l + 1.0;
    }
    if b - t < 1.0 {
        b = t + 1.0;
    }
    let mut out = Rect::from_min_max(pos2(l, t), pos2(rr, b));
    if proportional && orig.x > 0.0 && orig.y > 0.0 {
        let s = (out.width() / orig.x).max(out.height() / orig.y);
        out = Rect::from_min_size(out.min, orig * s);
    }
    out
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    fn frame(w: usize, h: usize) -> Frame {
        Frame {
            bounds: crate::core::Rect { x: 10, y: 10, w, h },
            affine: Affine::IDENTITY,
            open: false,
            lifts: false,
        }
    }

    /// M-8 (#468): on a short frame a press inside, near a handle, moves;
    /// the handles still work from just outside, and on a big frame as
    /// before.
    #[test]
    fn inside_a_small_frame_moves() {
        let f = frame(60, 18);
        assert_eq!(frame_zone(&f, pos2(16.0, 19.0), 1.0, false), Zone::Move);
        assert_eq!(frame_zone(&f, pos2(14.0, 14.0), 1.0, false), Zone::Move);
        assert_eq!(
            frame_zone(&f, pos2(7.0, 7.0), 1.0, false),
            Zone::Scale(Handle::LT),
            "from outside"
        );
        assert_eq!(
            frame_zone(&f, pos2(11.0, 11.0), 1.0, false),
            Zone::Scale(Handle::LT)
        );
        let big = frame(200, 100);
        assert_eq!(
            frame_zone(&big, pos2(14.0, 14.0), 1.0, false),
            Zone::Scale(Handle::LT)
        );
        assert_eq!(
            frame_zone(&big, pos2(15.0, 60.0), 1.0, false),
            Zone::Scale(Handle::L)
        );
    }

    /// The frame is drawn just outside the content, along its own sides.
    #[test]
    fn the_outset_follows_the_sides() {
        let q = [
            pos2(0.0, 0.0),
            pos2(10.0, 0.0),
            pos2(10.0, 4.0),
            pos2(0.0, 4.0),
        ];
        assert_eq!(
            outset(q, 2.0),
            [
                pos2(-2.0, -2.0),
                pos2(12.0, -2.0),
                pos2(12.0, 6.0),
                pos2(-2.0, 6.0)
            ]
        );
    }
}

#[cfg(test)]
mod grid_tests {
    use super::*;

    /// UX-155: snapping goes to the nearest crossing, halfway rounds up,
    /// and a spacing under 1 does nothing.
    #[test]
    fn guides_win_over_the_grid_within_reach_and_rulers_pick_a_readable_step() {
        let guides = [(true, 100.0), (false, 40.0)];
        // Near a vertical guide: it wins on x only; far from it, the grid.
        assert_eq!(snap_axis(103.0, 96.0, &guides, true, 4.0), 100.0);
        assert_eq!(snap_axis(110.0, 96.0, &guides, true, 4.0), 96.0);
        assert_eq!(
            snap_axis(103.0, 96.0, &guides, false, 4.0),
            96.0,
            "a horizontal axis ignores vertical guides"
        );
        assert_eq!(snap_axis(41.0, 32.0, &guides, false, 4.0), 40.0);
        // The nearest of two guides.
        let two = [(true, 100.0), (true, 104.0)];
        assert_eq!(snap_axis(103.0, 96.0, &two, true, 6.0), 104.0);
        // Ruler steps: at least 50 screen pixels per cell, 1-2-5 sequence.
        assert_eq!(ruler_step(1.0), 50.0);
        assert_eq!(ruler_step(10.0), 5.0);
        assert_eq!(ruler_step(0.25), 200.0);
        assert_eq!(ruler_step(100.0), 1.0);
        for z in [0.03, 0.1, 0.5, 1.0, 3.0, 40.0] {
            assert!(ruler_step(z) * z >= 50.0, "zoom {z}");
        }
    }

    /// UX-162: a pulled guide lands at the pointer in whole picture pixels,
    /// only when let go over the picture and past the ruler strip.
    #[test]
    fn a_pulled_guide_lands_where_it_is_let_go() {
        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 100.0)); // zoom 2: 100 x 50 px
        assert_eq!(
            guide_from_pull(true, pos2(160.0, 90.0), rect, 2.0, 16.0),
            Some(30.0)
        );
        assert_eq!(
            guide_from_pull(false, pos2(160.0, 90.0), rect, 2.0, 16.0),
            Some(20.0)
        );
        // Rounded to a whole pixel.
        assert_eq!(
            guide_from_pull(true, pos2(161.0, 90.0), rect, 2.0, 16.0),
            Some(31.0)
        );
        // On the ruler strip, or beyond the picture: dropped.
        assert_eq!(
            guide_from_pull(true, pos2(110.0, 90.0), rect, 2.0, 16.0),
            None
        );
        assert_eq!(
            guide_from_pull(false, pos2(160.0, 60.0), rect, 2.0, 16.0),
            None
        );
        assert_eq!(
            guide_from_pull(true, pos2(320.0, 90.0), rect, 2.0, 16.0),
            None
        );
        assert_eq!(
            guide_from_pull(false, pos2(160.0, 200.0), rect, 2.0, 16.0),
            None
        );
    }

    /// UX-163: dragging a level crop frame's edge lands it on the grid or a
    /// guide; moving the frame lands whichever edge is nearer; a turned
    /// frame and the turn grip are left alone.
    #[test]
    fn crop_frames_snap_to_the_grid_and_guides() {
        use super::super::crop::{Aspect, CropBox, Grip};
        let b = CropBox {
            doc: 1,
            version: 0,
            center: pos2(100.0, 60.0),
            size: vec2(160.0, 80.0), // edges x 20..180, y 20..100
            angle: 0.0,
            aspect: Aspect::Free,
        };
        let from = pos2(180.0, 60.0);
        // Dragging the right edge to 197: the 32-pixel grid line at 192.
        let p = crop_snap_pointer(
            &b,
            Grip::Side(1, 0),
            from,
            pos2(197.0, 61.0),
            32.0,
            &[],
            4.0,
        );
        assert_eq!(p.x, 192.0);
        assert_eq!(p.y, 61.0, "the free axis is untouched");
        // A guide at 200 wins over the grid within reach.
        let p = crop_snap_pointer(
            &b,
            Grip::Side(1, 0),
            from,
            pos2(198.0, 60.0),
            32.0,
            &[(true, 200.0)],
            4.0,
        );
        assert_eq!(p.x, 200.0);
        // The bottom-right corner: both axes.
        let p = crop_snap_pointer(
            &b,
            Grip::Side(1, 1),
            pos2(180.0, 100.0),
            pos2(190.0, 129.0),
            32.0,
            &[],
            4.0,
        );
        assert_eq!((p.x, p.y), (192.0, 128.0));
        // Moving: the left edge (20 + 14 = 34) is near 32, the right (194) near 192;
        // the smaller correction wins (left, by 2).
        let p = crop_snap_pointer(
            &b,
            Grip::Move,
            pos2(100.0, 60.0),
            pos2(114.0, 60.0),
            32.0,
            &[],
            4.0,
        );
        assert_eq!(p.x, 112.0);
        // Far from any line within the reach and no grid: unchanged.
        let p = crop_snap_pointer(&b, Grip::Side(1, 0), from, pos2(186.0, 60.0), 0.0, &[], 4.0);
        assert_eq!(p, pos2(186.0, 60.0));
        // Turned frames and the turn grip are left alone.
        let turned = CropBox { angle: 10.0, ..b };
        let to = pos2(197.0, 61.0);
        assert_eq!(
            crop_snap_pointer(&turned, Grip::Side(1, 0), from, to, 32.0, &[], 4.0),
            to
        );
        assert_eq!(
            crop_snap_pointer(&b, Grip::Turn, from, to, 32.0, &[], 4.0),
            to
        );
    }

    #[test]
    fn snap_goes_to_the_nearest_grid_crossing() {
        assert_eq!(snap_to_grid(pos2(20.0, 20.0), 32.0), pos2(32.0, 32.0));
        assert_eq!(snap_to_grid(pos2(15.0, 47.0), 32.0), pos2(0.0, 32.0));
        assert_eq!(snap_to_grid(pos2(16.0, 80.0), 32.0), pos2(32.0, 96.0));
        assert_eq!(snap_to_grid(pos2(-20.0, 5.0), 32.0), pos2(-32.0, 0.0));
        assert_eq!(snap_to_grid(pos2(7.3, 9.9), 0.5), pos2(7.3, 9.9));
    }
}

#[cfg(test)]
mod sample_tests {
    use super::sample;
    use crate::core::{Image, Mask};

    #[test]
    fn the_eyedropper_can_average() {
        let mut img = Image::new(5, 5, [0; 3]);
        img.set(2, 2, [100, 100, 100]);
        assert_eq!(sample(&img, None, 2, 2, 1), Some([100, 100, 100]));
        // 3 x 3 around the middle: one bright pixel in nine.
        assert_eq!(sample(&img, None, 2, 2, 3), Some([11, 11, 11]));
        // At a corner the window is cut by the edge, not wrapped.
        assert_eq!(sample(&img, None, 0, 0, 3), Some([0, 0, 0]));
        assert_eq!(sample(&img, None, 4, 4, 5), Some([11, 11, 11]));
    }

    /// Transparent pixels hold no color: alone they give none, beside
    /// opaque ones they do not count.
    #[test]
    fn the_eyedropper_skips_transparency() {
        let mut img = Image::new(5, 5, [255; 3]);
        img.set(2, 2, [100, 100, 100]);
        let mut alpha = Mask::empty(5, 5);
        assert_eq!(sample(&img, Some(&alpha), 2, 2, 1), None);
        alpha.set(2, 2, 255);
        assert_eq!(sample(&img, Some(&alpha), 2, 2, 3), Some([100, 100, 100]));
    }
}

/// UX-246: where a preview of another shape is drawn: its own proportions,
/// fitted inside the picture's place (never larger than at this zoom).
pub fn preview_area(picture: Vec2, preview: Vec2) -> Vec2 {
    preview * (picture.x / preview.x).min(picture.y / preview.y).min(1.0)
}

#[cfg(test)]
mod preview_area_tests {
    use super::*;

    #[test]
    fn a_framed_preview_keeps_its_shape() {
        // A 1600 x 1067 picture with 100 px of frame on each side.
        let a = preview_area(vec2(1600.0, 1067.0), vec2(1800.0, 1267.0));
        assert!((a.x / a.y - 1800.0 / 1267.0).abs() < 1e-3, "{a:?}");
        assert!(a.x <= 1600.0 && a.y <= 1067.0 + 1e-3, "{a:?}");
        // A smaller preview (a crop) stays at its size.
        assert_eq!(
            preview_area(vec2(800.0, 600.0), vec2(400.0, 300.0)),
            vec2(400.0, 300.0)
        );
    }
}

#[cfg(test)]
mod finger_tests {
    use super::*;

    /// UX-375: a finger takes a handle from 16 points and turns from 32,
    /// where a pointer has 7 and 24.
    #[test]
    fn a_finger_reaches_farther() {
        let f = Frame {
            affine: Affine::IDENTITY,
            bounds: crate::core::Rect {
                x: 80,
                y: 40,
                w: 40,
                h: 20,
            },
            open: false,
            lifts: false,
        };
        let p = pos2(131.0, 60.0);
        assert_eq!(frame_zone(&f, p, 1.0, false), Zone::Rotate);
        assert_eq!(frame_zone(&f, p, 1.0, true), Zone::Scale(Handle::RB));
        let far = pos2(148.0, 60.0);
        assert_eq!(frame_zone(&f, far, 1.0, false), Zone::Move);
        assert_eq!(frame_zone(&f, far, 1.0, true), Zone::Rotate);
        // Inside a short frame the inside still wins.
        assert_eq!(frame_zone(&f, pos2(112.0, 50.0), 1.0, true), Zone::Move);
    }

    /// UX-373: the point under the anchor stays put through a zoom, within
    /// the scroll's range; a picture smaller than the view is centered.
    #[test]
    fn the_anchored_point_stays_put() {
        let avail = vec2(1000.0, 800.0);
        let img = vec2(2000.0, 1000.0);
        // At 1:1, scrolled to (300, 100), the point under (400, 300) is
        // (700, 400); at 2:1 it wants to be there still.
        let o = anchored_offset(vec2(300.0, 100.0), vec2(400.0, 300.0), avail, img, 1.0, 2.0);
        assert_eq!(o, vec2(1000.0, 500.0));
        // Zooming out to a fitted size: nothing to scroll.
        let o = anchored_offset(
            vec2(300.0, 100.0),
            vec2(400.0, 300.0),
            avail,
            img,
            1.0,
            0.25,
        );
        assert_eq!(o, Vec2::ZERO);
        // Never past the end or before the start: zooming out from the
        // far corner, the picture's bottom edge stays at the view's.
        let o = anchored_offset(vec2(900.0, 150.0), vec2(990.0, 790.0), avail, img, 1.0, 0.6);
        assert_eq!(o, vec2(144.0, 0.0));
    }
}
