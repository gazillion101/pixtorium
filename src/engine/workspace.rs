//! What the MCP tools need from wherever the documents live: the headless
//! [`Session`] of `pixtorium-mcp`, or the desktop app's open tabs, so an
//! agent's edits land in the window the user is looking at.

use std::path::PathBuf;

use serde_json::{Map, Value};

use super::layers::{Content, LayerCmd};
use super::{Combine, Document, Session, catalog, feather_mask};
use crate::core::{Image, Mask, Rect};
use crate::selection::{self, Match};

/// One layer, as an agent sees it.
#[derive(Clone, Debug)]
pub struct LayerInfo {
    pub name: String,
    pub kind: String,
    pub visible: bool,
    pub opacity: u8,
    pub blend: String,
    pub mask: bool,
    pub active: bool,
    /// A text layer's text, font, size, color and place.
    pub text: Option<serde_json::Value>,
    /// L-18: the locks that are on (alpha, pixels, position, all).
    pub locks: Vec<&'static str>,
    /// L-19: clipped to the layer below.
    pub clipped: bool,
    /// L-100: how many groups it is inside; L-102: a group shown open.
    pub depth: u8,
    pub expanded: bool,
    /// L-110, L-120: bits per color channel of a pixel layer (8, 16 or 32);
    /// 0 for any
    /// other kind.
    pub bits: u8,
    /// L-130: its layer styles (kind, shown, settings), back to front.
    pub styles: Vec<serde_json::Value>,
}

pub fn layer_infos(stack: &super::layers::Stack) -> Vec<LayerInfo> {
    stack
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| LayerInfo {
            name: l.name.clone(),
            kind: match &l.content {
                Content::Pixels { .. } if l.text.is_some() => "text".into(),
                Content::Pixels { .. } => "pixels".into(),
                Content::Adjustment { op, .. } => format!("adjustment:{op}"),
                Content::Group => "group".into(),
            },
            visible: l.visible,
            opacity: l.opacity,
            blend: l.blend.name().into(),
            mask: l.mask.is_some(),
            active: i == stack.active,
            text: l.text.as_ref().map(|t| t.to_json()),
            locks: super::layers::LockKind::ALL
                .into_iter()
                .filter(|k| l.lock.get(*k))
                .map(|k| k.name())
                .collect(),
            clipped: l.clipped,
            depth: l.depth,
            expanded: l.expanded,
            bits: match &l.content {
                Content::Pixels { .. } => l.bits().count(),
                _ => 0,
            },
            styles: l.styles.iter().map(|s| s.to_json()).collect(),
        })
        .collect()
}

/// One open image, as an agent sees it.
pub trait EditDoc {
    /// The visible result (all layers).
    fn image(&self) -> Image;
    fn size(&self) -> (usize, usize);
    /// Layers, bottom first.
    fn layers(&self) -> Vec<LayerInfo>;
    /// All the layers (for saving).
    fn stack(&self) -> super::layers::Stack;
    /// F-4: the picture's color space when it is not sRGB: its profile's
    /// name.
    fn profile_name(&self) -> Option<String>;
    /// F-4: Convert to sRGB, a History step; its label, or `None` when the
    /// picture is sRGB already.
    fn convert_to_srgb(&mut self) -> Option<String>;
    /// A layer command; the History label when it was a step.
    fn layer(&mut self, cmd: &LayerCmd) -> Result<Option<String>, String>;
    /// Soft selection (0..255 coverage); `None` = whole image.
    fn selection(&self) -> Option<Mask>;
    fn set_selection(&mut self, label: &str, selection: Option<Mask>);
    /// UX-151: the names of the selections kept, oldest first.
    fn saved_selections(&self) -> Vec<String>;
    /// UX-151: keeps the current selection under `name` (one of that name
    /// is replaced); an error with nothing selected. Not a history step.
    fn save_selection(&mut self, name: &str) -> Result<(), String>;
    /// UX-151: a kept selection's coverage.
    fn load_selection(&self, name: &str) -> Option<Mask>;
    /// Runs a catalog operation through the selection and records it,
    /// blended onto the picture by `mix` (the Operation panel's Blend).
    fn apply(
        &mut self,
        name: &str,
        params: &Map<String, Value>,
        images: &catalog::Images,
        mix: super::blend::Mix,
    ) -> Result<String, String>;
    fn undo(&mut self) -> Option<String>;
    fn redo(&mut self) -> Option<String>;
    /// Steps taken, oldest first.
    fn history(&self) -> Vec<String>;
    fn path(&self) -> Option<PathBuf>;
    fn dirty(&self) -> bool;
    /// The image was written to `path`.
    fn saved_as(&mut self, path: PathBuf);
}

pub struct DocInfo {
    pub id: String,
    pub width: usize,
    pub height: usize,
    pub path: Option<PathBuf>,
    pub dirty: bool,
}

/// The set of open images.
pub trait Workspace {
    /// Adds an image and makes it current; returns its id.
    fn add(&mut self, img: Image, path: Option<PathBuf>) -> String;
    /// A layered image (opened from OpenRaster).
    fn add_layers(&mut self, stack: super::layers::Stack, path: Option<PathBuf>) -> String;
    /// A new image with a name of its own and no file (a lesson's).
    fn add_named(&mut self, img: Image, _name: &str) -> String {
        self.add(img, None)
    }
    fn list(&self) -> Vec<DocInfo>;
    fn current(&self) -> Option<String>;
    fn set_current(&mut self, id: &str);
    fn close(&mut self, id: &str) -> bool;
    /// The visible result of the image `id`.
    fn image(&self, id: &str) -> Option<Image>;
    /// The image `id`, or the current one.
    fn doc<'a>(&'a mut self, id: Option<&str>) -> Result<(String, Box<dyn EditDoc + 'a>), String>;

    /// Brings a panel of the app to the front for the user (operation,
    /// gallery, layers, history), optionally opening an operation in the
    /// Operation panel with suggested parameters for the user to adjust.
    /// Headless servers have none.
    fn show_panel(
        &mut self,
        _panel: Option<&str>,
        _open: Option<(
            &'static catalog::Operation,
            serde_json::Map<String, serde_json::Value>,
        )>,
        _tool: Option<&str>,
    ) -> Result<(), String> {
        Err("this server has no window; show_panel works with the Pixtorium app".into())
    }
}

/// A readable id for an image: its file stem (or "untitled") and a number.
pub fn make_id(name: &str, n: u64) -> String {
    let stem = std::path::Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // Letters and digits of any script stay; anything else between them is
    // one dash. Long names are cut, so an id stays easy to type.
    let mut id = String::new();
    for c in stem.chars() {
        if c.is_alphanumeric() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    let id: String = id.trim_end_matches('-').chars().take(40).collect();
    let id = id.trim_end_matches('-');
    let stem = if id.is_empty() { "untitled" } else { id };
    format!("{stem}-{n}")
}

/// A coordinate as `i32`, far beyond any picture instead of wrapping
/// round to a place inside it.
fn coord(v: usize) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX / 4).min(i32::MAX / 4)
}

pub fn rect_mask(w: usize, h: usize, r: Rect) -> Mask {
    // `rasterize_rect` stops before its second corner: all `w` x `h`
    // pixels of the rectangle are selected.
    let (x1, y1) = (
        coord(r.x.saturating_add(r.w)),
        coord(r.y.saturating_add(r.h)),
    );
    selection::rasterize_rect(w, h, (coord(r.x), coord(r.y)), (x1, y1))
}

pub fn ellipse_mask(w: usize, h: usize, r: Rect) -> Mask {
    let (rx, ry) = (coord((r.w / 2).max(1)), coord((r.h / 2).max(1)));
    selection::rasterize_ellipse(
        w,
        h,
        coord(r.x.saturating_add(r.w / 2)),
        coord(r.y.saturating_add(r.h / 2)),
        rx,
        ry,
    )
}

/// A `rw` x `rh` rectangle at (`x`, `y`), which may lie partly outside
/// the `w` x `h` picture (that part is left out).
pub fn rect_mask_at(w: usize, h: usize, x: i64, y: i64, rw: i64, rh: i64) -> Mask {
    let c = |v: i64| v.clamp(-(i32::MAX as i64) / 4, i32::MAX as i64 / 4) as i32;
    selection::rasterize_rect(w, h, (c(x), c(y)), (c(x + rw), c(y + rh)))
}

/// The ellipse in that rectangle.
pub fn ellipse_mask_at(w: usize, h: usize, x: i64, y: i64, rw: i64, rh: i64) -> Mask {
    let c = |v: i64| v.clamp(-(i32::MAX as i64) / 4, i32::MAX as i64 / 4) as i32;
    selection::rasterize_ellipse(
        w,
        h,
        c(x + rw / 2),
        c(y + rh / 2),
        c((rw / 2).max(1)),
        c((rh / 2).max(1)),
    )
}

pub fn polygon_mask(w: usize, h: usize, pts: &[(i32, i32)]) -> Mask {
    selection::rasterize_polygon(w, h, pts)
}

pub fn color_mask(img: &Image, seed: (usize, usize), tolerance: i32, contiguous: bool) -> Mask {
    selection::magic_wand(img, seed, tolerance.max(1), Match::Rgb, contiguous)
}

/// `shape` (softened by `feather` pixels) combined with the current
/// selection; `None` when nothing remains selected.
pub fn combine(cur: Option<Mask>, shape: Mask, how: Combine, feather: usize) -> Option<Mask> {
    let shape = if feather > 0 {
        feather_mask(&shape, feather)
    } else {
        shape
    };
    let mut new = match (cur, how) {
        // A new selection, or adding with nothing selected: the shape.
        (_, Combine::Replace) | (None, Combine::Add) => shape,
        // Subtracting from, or intersecting with, no selection does
        // nothing (Photoshop; spec/Selection.agda).
        (None, Combine::Subtract | Combine::Intersect) => return None,
        (Some(mut c), _) => {
            for (a, b) in c.data.iter_mut().zip(&shape.data) {
                *a = match how {
                    Combine::Add => (*a).max(*b),
                    Combine::Subtract => a.saturating_sub(*b),
                    Combine::Intersect => (*a).min(*b),
                    Combine::Replace => *b,
                };
            }
            c
        }
    };
    // Nothing selected any more: deselect (Photoshop).
    if new.data.iter().all(|&v| v == 0) {
        return None;
    }
    new.data.shrink_to_fit();
    Some(new)
}

/// UX-150: Photoshop's Color Range: every pixel of the picture by
/// how close its color is to `color`, as soft coverage: a pixel of that
/// color is fully selected, one `fuzziness` levels away in any channel
/// (the largest channel difference) not at all, and the ones between by
/// the ramp. Not contiguous: the whole picture is looked at.
pub fn color_range_mask(img: &Image, color: crate::core::Rgb, fuzziness: i32) -> Mask {
    let fuzz = fuzziness.clamp(1, 255);
    let data = img
        .px
        .iter()
        .map(|p| {
            let d = (0..3)
                .map(|c| (p[c] as i32 - color[c] as i32).abs())
                .max()
                .unwrap_or(0);
            ((fuzz - d).max(0) * 255 / fuzz) as u8
        })
        .collect();
    Mask {
        w: img.w,
        h: img.h,
        data,
    }
}

/// UX-306: a graduated or radial selection, soft by design: the area a
/// graduated or radial filter would cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    pub radial: bool,
    /// Linear: where the middle of the fall-off lies along the direction, as
    /// a percentage of the picture's extent that way (50: the center).
    pub position: f32,
    /// Degrees. Linear: 0 selects the top and fades downward, 90 selects the
    /// left and fades toward the right. Radial: turns the oval.
    pub angle: f32,
    /// Linear: the width of the fall-off, as a percentage of the picture's
    /// extent; radial: how far in from the oval's edge the fall-off starts.
    pub feather: f32,
    /// Radial: the oval's center, percentages of the width and height.
    pub x: f32,
    pub y: f32,
    /// Radial: the oval's width and height, percentages of the picture's.
    pub width: f32,
    pub height: f32,
    /// Radial: select outside the oval instead of inside.
    pub invert: bool,
}

impl Default for Gradient {
    fn default() -> Self {
        Gradient {
            radial: false,
            position: 50.0,
            angle: 0.0,
            feather: 50.0,
            x: 50.0,
            y: 50.0,
            width: 60.0,
            height: 60.0,
            invert: false,
        }
    }
}

pub fn gradient_mask(w: usize, h: usize, g: &Gradient) -> Mask {
    let (fw, fh) = (w as f32, h as f32);
    let ease = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let a = g.angle.to_radians();
    let (sin, cos) = a.sin_cos();
    let mut data = vec![0u8; w * h];
    if g.radial {
        let (cx, cy) = (fw * g.x / 100.0, fh * g.y / 100.0);
        let rx = (fw * g.width / 200.0).max(0.5);
        let ry = (fh * g.height / 200.0).max(0.5);
        let inner = 1.0 - (g.feather / 100.0).clamp(0.0, 1.0);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                // Into the oval's own axes.
                let (u, v) = (dx * cos + dy * sin, -dx * sin + dy * cos);
                let r = ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
                let inside = if r <= inner {
                    1.0
                } else if r >= 1.0 {
                    0.0
                } else {
                    1.0 - ease((r - inner) / (1.0 - inner))
                };
                let c = if g.invert { 1.0 - inside } else { inside };
                data[y * w + x] = (c * 255.0).round() as u8;
            }
        }
    } else {
        // `u`: from the selected side toward the other.
        let (ux, uy) = (sin, cos);
        let extent = (fw * ux.abs() + fh * uy.abs()).max(1.0);
        let mid = extent * (g.position / 100.0 - 0.5);
        let width = extent * (g.feather / 100.0).clamp(0.0, 1.0);
        for y in 0..h {
            for x in 0..w {
                let s = (x as f32 + 0.5 - fw / 2.0) * ux + (y as f32 + 0.5 - fh / 2.0) * uy;
                let c = if width < 1e-3 {
                    if s < mid { 1.0 } else { 0.0 }
                } else {
                    1.0 - ease((s - (mid - width / 2.0)) / width)
                };
                data[y * w + x] = (c * 255.0).round() as u8;
            }
        }
    }
    Mask { w, h, data }
}

/// UX-148: the selection expanded, contracted, smoothed or bordered by
/// `amount` pixels; `None` when nothing remains selected (or there was no
/// selection: Modify needs one).
pub fn modify(cur: Option<Mask>, how: super::Modify, amount: usize) -> Option<Mask> {
    let m = super::modify_mask(&cur?, how, amount);
    m.data.iter().any(|&v| v != 0).then_some(m)
}

pub fn invert(cur: Option<Mask>) -> Option<Mask> {
    let mut m = cur?;
    for v in &mut m.data {
        *v = 255 - *v;
    }
    m.data.iter().any(|&v| v != 0).then_some(m)
}

/// [`EditDoc`] over an engine [`Document`].
pub struct EngineDoc<'a>(pub &'a mut Document);

impl EditDoc for EngineDoc<'_> {
    fn image(&self) -> Image {
        self.0.composite()
    }
    fn size(&self) -> (usize, usize) {
        self.0.size()
    }
    fn layers(&self) -> Vec<LayerInfo> {
        layer_infos(&self.0.stack)
    }
    fn stack(&self) -> super::layers::Stack {
        self.0.stack.clone()
    }
    fn profile_name(&self) -> Option<String> {
        self.0.stack.profile_name()
    }
    fn convert_to_srgb(&mut self) -> Option<String> {
        self.0.convert_to_srgb()
    }
    fn layer(&mut self, cmd: &LayerCmd) -> Result<Option<String>, String> {
        self.0.layer(cmd)
    }
    fn selection(&self) -> Option<Mask> {
        self.0.selection.clone()
    }
    fn set_selection(&mut self, label: &str, selection: Option<Mask>) {
        self.0.set_selection(label, selection);
    }
    fn saved_selections(&self) -> Vec<String> {
        self.0
            .saved_selections
            .iter()
            .map(|(n, _)| n.clone())
            .collect()
    }
    fn save_selection(&mut self, name: &str) -> Result<(), String> {
        let m = self.0.selection.clone().ok_or("nothing is selected")?;
        self.0.saved_selections.retain(|(n, _)| n != name);
        self.0.saved_selections.push((name.to_string(), m));
        Ok(())
    }
    fn load_selection(&self, name: &str) -> Option<Mask> {
        self.0
            .saved_selections
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, m)| m.clone())
    }
    fn apply(
        &mut self,
        name: &str,
        params: &Map<String, Value>,
        images: &catalog::Images,
        mix: super::blend::Mix,
    ) -> Result<String, String> {
        self.0.apply(name, params, images, mix)
    }
    fn undo(&mut self) -> Option<String> {
        self.0.undo()
    }
    fn redo(&mut self) -> Option<String> {
        self.0.redo()
    }
    fn history(&self) -> Vec<String> {
        self.0.history.clone()
    }
    fn path(&self) -> Option<PathBuf> {
        self.0.path.clone()
    }
    fn dirty(&self) -> bool {
        self.0.dirty
    }
    fn saved_as(&mut self, path: PathBuf) {
        self.0.path = Some(path);
        self.0.dirty = false;
    }
}

impl Workspace for Session {
    fn add(&mut self, img: Image, path: Option<PathBuf>) -> String {
        Session::add(self, Document::new(img, path))
    }
    fn add_layers(&mut self, stack: super::layers::Stack, path: Option<PathBuf>) -> String {
        let mut d = Document::new(Image::new(1, 1, [0, 0, 0]), path);
        d.stack = stack;
        Session::add(self, d)
    }
    fn list(&self) -> Vec<DocInfo> {
        Session::list(self)
            .into_iter()
            .map(|(id, d)| DocInfo {
                id,
                width: d.size().0,
                height: d.size().1,
                path: d.path.clone(),
                dirty: d.dirty,
            })
            .collect()
    }
    fn current(&self) -> Option<String> {
        self.current.clone()
    }
    fn set_current(&mut self, id: &str) {
        self.current = Some(id.to_string());
    }
    fn close(&mut self, id: &str) -> bool {
        Session::close(self, id)
    }
    fn image(&self, id: &str) -> Option<Image> {
        Session::image(self, id)
    }
    fn doc<'a>(&'a mut self, id: Option<&str>) -> Result<(String, Box<dyn EditDoc + 'a>), String> {
        let (id, d) = self.get(id)?;
        Ok((id, Box::new(EngineDoc(d))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shape far outside the picture selects nothing: its coordinates
    /// once wrapped round (a rectangle at x=2147483647 selected the strip
    /// at the left edge).
    #[test]
    fn shapes_far_outside_select_nothing() {
        for x in [
            50usize,
            1000,
            1 << 31,
            (1 << 31) - 1,
            1 << 32,
            usize::MAX / 2,
            usize::MAX,
        ] {
            let r = Rect {
                x,
                y: 0,
                w: 10,
                h: 10,
            };
            assert!(
                rect_mask(50, 40, r).data.iter().all(|&v| v == 0),
                "rect {x}"
            );
            assert!(
                ellipse_mask(50, 40, r).data.iter().all(|&v| v == 0),
                "ellipse {x}"
            );
        }
        let r = Rect {
            x: 10,
            y: 10,
            w: usize::MAX,
            h: 5,
        };
        let m = rect_mask(50, 40, r);
        assert_eq!(m.data[10 * 50 + 49], 255, "a huge width reaches the edge");
        assert_eq!(m.data[9 * 50 + 20], 0);
    }

    #[test]
    fn ids_are_readable() {
        assert_eq!(make_id("IRINA.JPG", 3), "irina-3");
        assert_eq!(make_id("My photo 2.png", 1), "my-photo-2-1");
        assert_eq!(make_id("", 7), "untitled-7");
        // Other scripts and symbols: kept, or one dash, never a leading one.
        assert_eq!(make_id("日本語.png", 4), "日本語-4");
        assert_eq!(make_id("émoji 🎉.png", 5), "émoji-5");
        assert_eq!(make_id("🎉🎉.png", 6), "untitled-6");
        assert_eq!(make_id("my  photo (copy).jpg", 2), "my-photo-copy-2");
        assert_eq!(make_id(&format!("{}.png", "a".repeat(200)), 1).len(), 42);
    }

    #[test]
    /// spec/Selection.agda: subtract-from-whole.
    fn subtract_from_nothing_does_nothing() {
        let shape = rect_mask(
            10,
            10,
            Rect {
                x: 0,
                y: 0,
                w: 5,
                h: 10,
            },
        );
        assert!(combine(None, shape, Combine::Subtract, 0).is_none());
    }

    #[test]
    fn invert_of_everything_is_nothing() {
        let all = Mask {
            w: 2,
            h: 2,
            data: vec![255; 4],
        };
        assert!(invert(Some(all)).is_none());
    }
}

#[cfg(test)]
mod color_range_tests {
    use super::*;

    #[test]
    fn a_linear_gradient_selects_the_top_and_fades_down() {
        let g = Gradient {
            position: 50.0,
            feather: 40.0,
            ..Gradient::default()
        };
        let m = gradient_mask(20, 100, &g);
        assert_eq!(m.data[0], 255, "the top is selected");
        assert_eq!(m.data[99 * 20], 0, "the bottom is not");
        let mid = m.data[50 * 20] as i32;
        assert!((mid - 128).abs() < 8, "half way at the position: {mid}");
        let col: Vec<u8> = (0..100).map(|y| m.data[y * 20 + 5]).collect();
        assert!(col.windows(2).all(|p| p[0] >= p[1]), "{col:?}");
        let low = gradient_mask(
            20,
            100,
            &Gradient {
                position: 80.0,
                feather: 0.0,
                ..g
            },
        );
        assert_eq!((low.data[70 * 20], low.data[90 * 20]), (255, 0));
        let left = gradient_mask(
            100,
            20,
            &Gradient {
                angle: 90.0,
                feather: 0.0,
                ..g
            },
        );
        assert_eq!(
            (left.data[10 * 100 + 10], left.data[10 * 100 + 90]),
            (255, 0)
        );
    }

    #[test]
    fn a_radial_gradient_selects_inside_the_oval_and_inverts() {
        let g = Gradient {
            radial: true,
            width: 50.0,
            height: 50.0,
            feather: 50.0,
            ..Gradient::default()
        };
        let m = gradient_mask(100, 100, &g);
        assert_eq!(m.data[50 * 100 + 50], 255, "the center");
        assert_eq!(m.data[2 * 100 + 2], 0, "the corner");
        let edge = m.data[50 * 100 + 70] as i32;
        assert!(edge > 0 && edge < 255, "{edge}");
        let inv = gradient_mask(100, 100, &Gradient { invert: true, ..g });
        for i in (0..m.data.len()).step_by(37) {
            assert!((m.data[i] as i32 + inv.data[i] as i32 - 255).abs() <= 1);
        }
        let wide = gradient_mask(
            100,
            100,
            &Gradient {
                width: 90.0,
                height: 30.0,
                feather: 0.0,
                ..g
            },
        );
        assert_eq!(
            (wide.data[50 * 100 + 85], wide.data[25 * 100 + 50]),
            (255, 0)
        );
    }

    /// UX-150: the exact color is fully selected, one past the fuzziness
    /// not at all, the ones between by the ramp on the largest channel
    /// difference; the whole picture is looked at, not a connected part.
    #[test]
    fn color_range_is_a_soft_ramp_over_the_whole_picture() {
        let mut img = Image::new(6, 1, [100, 100, 100]);
        img.set(1, 0, [110, 100, 100]); // 10 away in red
        img.set(2, 0, [100, 80, 100]); // 20 away in green
        img.set(3, 0, [140, 100, 100]); // 40 away: at the edge
        img.set(4, 0, [0, 0, 0]); // far
        img.set(5, 0, [100, 100, 100]); // the color again, not adjacent
        let m = color_range_mask(&img, [100, 100, 100], 40);
        assert_eq!(m.data, [255, 191, 127, 0, 0, 255]);
        let tight = color_range_mask(&img, [100, 100, 100], 1);
        assert_eq!(tight.data, [255, 0, 0, 0, 0, 255]);
        // Through combine: subtracting it from a full selection leaves the far pixel.
        let full = Some(Mask::full(6, 1));
        let left = combine(full, m, Combine::Subtract, 0).unwrap();
        assert_eq!(left.data[4], 255);
        assert_eq!(left.data[0], 0);
    }
}

#[cfg(test)]
mod saved_selection_tests {
    use super::*;

    /// UX-151: through the editing trait on an engine document: save needs
    /// a selection, replaces by name, keeps order; load gives the coverage.
    #[test]
    fn saved_selections_round_trip() {
        let mut doc = Document::new(Image::new(10, 10, [0; 3]), None);
        let mut d = EngineDoc(&mut doc);
        assert!(d.save_selection("a").is_err());
        d.set_selection(
            "Select",
            Some(rect_mask(
                10,
                10,
                Rect {
                    x: 2,
                    y: 2,
                    w: 3,
                    h: 3,
                },
            )),
        );
        d.save_selection("a").unwrap();
        d.set_selection("Select", Some(Mask::full(10, 10)));
        d.save_selection("b").unwrap();
        d.save_selection("a").unwrap(); // replaced by the full one
        assert_eq!(d.saved_selections(), vec!["b", "a"]);
        assert_eq!(d.load_selection("a").unwrap().data, Mask::full(10, 10).data);
        assert!(d.load_selection("zzz").is_none());
        assert_eq!(d.history().len(), 2, "saving is not a step");
    }
}
