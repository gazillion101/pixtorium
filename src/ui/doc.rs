//! An open image: pixels, undo history, view state and the GPU texture.

use std::path::PathBuf;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use super::marquee::Selection;
use crate::core::{Image, Mask, Rect};
use crate::engine::layers::{Content, LayerCmd, Stack};

/// Undo steps kept per image (spec/History.agda: Photoshop's 50), and their
/// memory budget: beyond it the oldest steps go first (very large images).
const UNDO_DEPTH: usize = 50;
#[cfg(not(target_arch = "wasm32"))]
const UNDO_BYTES: usize = 1 << 30;
/// In a browser tab memory is dearer (a phone ends a tab near 1.5 GB, and
/// an edit holds a few copies of the picture besides): UX-129.
#[cfg(target_arch = "wasm32")]
const UNDO_BYTES: usize = 384 << 20;

/// Why a pixel operation cannot run.
/// L-100: what a pixel edit with a group active says.
pub const GROUP_NOT_PIXELS: &str =
    crate::i18n::n_("The active layer is a group; select a layer in it to edit pixels.");

pub const NOT_PIXELS: &str = crate::i18n::n_(
    "The active layer is an adjustment layer; select a pixel layer to edit pixels.",
);

/// What an undo step restores: one layer's pixels and transparency, the
/// selection (selection changes are history steps, as in Photoshop), or
/// the whole layer stack (layer commands, geometry).
enum Prior {
    Pixels {
        layer: u64,
        img: Image,
        alpha: Option<Mask>,
        /// L-110: a 16-bit layer's fractions.
        deep: Option<crate::depth::Deep>,
        /// L-120: a float layer's light.
        light: Option<crate::depth::Light>,
    },
    Selection(Option<Selection>),
    /// The whole stack, with the selection it had (a step that
    /// changes the size drops a selection that no longer fits; going back
    /// brings it back, as history states hold the selection).
    Stack(Box<Stack>, Option<Selection>),
}

impl Prior {
    /// Does undoing this change what is saved? (A selection does not.)
    fn is_content(&self) -> bool {
        !matches!(self, Prior::Selection(_))
    }

    fn bytes(&self) -> usize {
        match self {
            Prior::Pixels {
                img,
                alpha,
                deep,
                light,
                ..
            } => {
                img.px.len() * 3
                    + alpha.as_ref().map_or(0, |a| a.data.len())
                    + deep.as_ref().map_or(0, crate::depth::Deep::bytes)
                    + light.as_ref().map_or(0, crate::depth::Light::bytes)
            }
            Prior::Selection(s) => s.as_ref().map_or(0, |s| s.mask.data.len()),
            Prior::Stack(s, _) => s.bytes(),
        }
    }
}

/// Linear light averaged in `f` × `f` blocks.
fn box_reduce(px: &[[f32; 3]], w: usize, h: usize, f: usize) -> (Vec<[f32; 3]>, usize, usize) {
    let (ow, oh) = (w.div_ceil(f), h.div_ceil(f));
    let mut out = vec![[0f32; 3]; ow * oh];
    for y in 0..oh {
        for x in 0..ow {
            let (x0, y0) = (x * f, y * f);
            let (x1, y1) = ((x0 + f).min(w), (y0 + f).min(h));
            let mut sum = [0f32; 3];
            for yy in y0..y1 {
                for p in &px[yy * w + x0..yy * w + x1] {
                    for c in 0..3 {
                        sum[c] += p[c];
                    }
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as f32;
            out[y * ow + x] = sum.map(|v| v / n);
        }
    }
    (out, ow, oh)
}

/// UX-323: the picture's light shown `ev` stops darker (over white where
/// transparent), encoded for the screen.
pub fn hdr_view(stack: &Stack, ev: i8) -> Image {
    let (light, _) = stack.composite_light(true);
    let k = 2f32.powi(ev as i32);
    Image {
        w: stack.w,
        h: stack.h,
        px: light
            .iter()
            .map(|p| {
                p.map(|v| {
                    let e = crate::depth::encode((v.to_f32() * k).max(0.0)).min(1.0);
                    (e * 255.0 + 0.5) as u8
                })
            })
            .collect(),
    }
}

/// `img` for a GPU texture: GPUs refuse textures with a side beyond their
/// limit (egui panics), so a picture bigger than that is shown through a
/// whole-number reduction of itself (UX-17).
/// UX-161: the whole-number reduction factor for showing a picture at
/// `zoom` (below 1): the largest `k` with `zoom * k <= 1`, so the screen
/// pixels are at least as big as the reduced texture's and the GPU's
/// bilinear sampling never skips source pixels (it has no mipmaps on wgpu).
/// 1 from a zoom of 1/2 and up.
pub fn mip_factor(zoom: f32) -> usize {
    if zoom >= 0.5 || zoom <= 0.0 || !zoom.is_finite() {
        1
    } else {
        ((1.0 / zoom).floor() as usize).clamp(2, 64)
    }
}

/// UX-161: `img` averaged in `k` × `k` blocks (a box filter, exact on the
/// grid, partial blocks at the right and bottom edges averaged over what
/// is there): the picture as a correct downscale would show it.
pub fn reduce_by(img: &Image, k: usize) -> Image {
    if k <= 1 {
        return img.clone();
    }
    let (w, h) = (img.w.div_ceil(k), img.h.div_ceil(k));
    let mut out = Image::new(w, h, [0; 3]);
    for y in 0..h {
        let (y0, y1) = (y * k, ((y + 1) * k).min(img.h));
        for x in 0..w {
            let (x0, x1) = (x * k, ((x + 1) * k).min(img.w));
            let mut sum = [0u32; 3];
            for yy in y0..y1 {
                for p in &img.row(yy)[x0..x1] {
                    sum[0] += p[0] as u32;
                    sum[1] += p[1] as u32;
                    sum[2] += p[2] as u32;
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            out.set(
                x,
                y,
                [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8],
            );
        }
    }
    out
}

pub fn for_texture(img: &Image, max_side: usize) -> std::borrow::Cow<'_, Image> {
    let f = img.w.max(img.h).div_ceil(max_side.max(1));
    if f <= 1 {
        return std::borrow::Cow::Borrowed(img);
    }
    let (w, h) = (img.w.div_ceil(f), img.h.div_ceil(f));
    let mut out = Image::new(w, h, [0; 3]);
    for y in 0..h {
        for x in 0..w {
            let (x0, y0) = (x * f, y * f);
            let (x1, y1) = ((x0 + f).min(img.w), (y0 + f).min(img.h));
            let mut sum = [0u32; 3];
            for yy in y0..y1 {
                for p in &img.row(yy)[x0..x1] {
                    sum[0] += p[0] as u32;
                    sum[1] += p[1] as u32;
                    sum[2] += p[2] as u32;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            out.set(
                x,
                y,
                [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8],
            );
        }
    }
    std::borrow::Cow::Owned(out)
}

pub struct Doc {
    pub id: u64,
    pub name: String,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub path: Option<PathBuf>,
    /// The active layer's pixels, checked out of `stack` for editing (on an
    /// adjustment layer: the visible result, read-only).
    pub img: Image,
    /// The layers (spec/Layers.agda); the active pixel layer's own copy is
    /// stale while `img` is checked out.
    pub stack: Stack,
    /// Undo and redo steps with what each did ("Smoothing", "Brush
    /// stroke", "Select rectangle"...), for History and for agents.
    undo: Vec<(String, Prior)>,
    redo: Vec<(String, Prior)>,
    /// What the last recorded step pushed out (redo steps, and the oldest
    /// steps beyond the limit), so that dropping that step (its command
    /// failed) brings them back.
    replaced_redo: Vec<(String, Prior)>,
    evicted: Vec<(String, Prior)>,
    /// The current selection; `None` means the whole image.
    pub selection: Option<Selection>,
    /// Bumped whenever the pixels are replaced (not by painting), so cached
    /// work such as the brush's prepared effect knows it is stale.
    pub version: u64,
    /// Zoom to fit the window on the next frame.
    pub fit_pending: bool,
    /// The picture is fitted to the window (until the user zooms): it is
    /// fitted again when the room changes (UX-26).
    pub fit_mode: bool,
    /// Painting and the like change the active layer's mask, not its
    /// picture (UX-37).
    pub edit_mask: bool,
    /// The active layer's mask is shown alone, in gray.
    pub view_mask: bool,
    /// UX-323: a picture with light is shown this many stops darker (0 to
    /// −4), so what is above white can be seen on an ordinary screen.
    pub view_ev: i8,
    /// Drawn without this layer, for a moment (comparing an adjustment
    /// layer, UX-61); the stack itself is unchanged.
    hide_live: Option<u64>,
    pub last_avail: egui::Vec2,
    /// The image as last loaded or saved, for File/Reload.
    pub saved: Option<Image>,
    pub modified: bool,
    /// Steps taken, counting the ones forgotten from the far end of the
    /// undo list.
    evicted_count: usize,
    /// The step count when the image was last loaded or saved; `None` once
    /// that state can no longer be reached by undo or redo. The image is
    /// unchanged when it is back there (UX-19).
    clean_at: Option<usize>,
    pub zoom: f32,
    /// UX-373: the zoom just changed from this one, and the view keeps the
    /// picture point under this screen point (or, `None`, its middle) where
    /// it is; the canvas takes it on its next frame.
    pub zoom_anchor: Option<(Option<egui::Pos2>, f32)>,
    /// The middle of what the main view shows, in image pixels (set while
    /// drawing): the second view opens there (UX-99).
    pub view_center: Option<egui::Pos2>,
    /// UX-151: selections kept under a name, as they were (soft or not);
    /// not written to files, not history steps.
    pub saved_selections: Vec<(String, Selection)>,
    /// #637: the layers kept under a name (not written to files, not
    /// history steps; going back to one is).
    pub snapshots: Vec<(String, Stack)>,
    /// UX-159: guides, (vertical?, position in image pixels); view
    /// aids kept with the open picture, not written to files.
    pub guides: Vec<(bool, f32)>,
    tex: Option<TextureHandle>,
    /// The reduction factor the texture was built with (UX-161): 1 shows the
    /// picture as is; 2 and up, a box-filtered copy for a zoomed-out view.
    tex_mip: usize,
    stale: bool,
    /// Part of the image changed since the last upload (painting), so only
    /// that rectangle is sent to the GPU.
    dirty: Option<Rect>,
    /// Counts changes to what is shown (UX-99: the second view's own
    /// texture is redone when it moves on).
    rev: u64,
    /// UX-99: the second view's texture, reduced for its own zoom, with
    /// the reduction and the `rev` it was made at.
    tex2: Option<(TextureHandle, usize, bool, u64)>,
}

impl Doc {
    /// An image opened with its layers.
    pub fn from_stack(id: u64, name: String, path: Option<PathBuf>, stack: Stack) -> Self {
        // no flattened copy and no throwaway stack (a 50-megapixel
        // photo briefly needed 750 MB more): the stack is the picture, and
        // the editing image comes from it (sync_in).
        let mut d = Doc::new(id, name, path.clone(), Image::new(1, 1, [0; 3]));
        d.stack = stack;
        d.sync_in();
        d.saved = path.map(|_| d.composite());
        d
    }

    pub fn new(id: u64, name: String, path: Option<PathBuf>, img: Image) -> Self {
        Doc {
            id,
            name,
            saved: path.as_ref().map(|_| img.clone()),
            path,
            stack: crate::i18n::as_person(|| Stack::new(img.clone())),
            img,
            undo: Vec::new(),
            redo: Vec::new(),
            replaced_redo: Vec::new(),
            evicted: Vec::new(),
            selection: None,
            version: 0,
            fit_pending: true,
            fit_mode: true,
            edit_mask: false,
            view_mask: false,
            view_ev: 0,
            hide_live: None,
            last_avail: egui::Vec2::ZERO,
            modified: false,
            evicted_count: 0,
            clean_at: Some(0),
            zoom: 1.0,
            zoom_anchor: None,
            view_center: None,
            saved_selections: Vec::new(),
            snapshots: Vec::new(),
            guides: Vec::new(),
            tex: None,
            tex_mip: 1,
            stale: true,
            dirty: None,
            rev: 0,
            tex2: None,
        }
    }

    fn record(&mut self, label: &str, prior: Prior) {
        // A step taken after undoing discards the steps that were undone:
        // the saved state may have been among them.
        let here = self.position();
        if !self.redo.is_empty() && self.clean_at.is_some_and(|c| c > here) {
            self.clean_at = None;
        }
        self.undo.push((label.to_string(), prior));
        self.evicted.clear();
        while self.undo.len() > UNDO_DEPTH
            || (self.undo.len() > 1
                && self.undo.iter().map(|(_, p)| p.bytes()).sum::<usize>() > UNDO_BYTES)
        {
            let old = self.undo.remove(0);
            if old.1.is_content() {
                self.evicted_count += 1;
            }
            self.evicted.push(old);
        }
        self.replaced_redo = std::mem::take(&mut self.redo);
    }

    /// Record the active layer's pixels before a change ("Create backup").
    pub fn push_undo(&mut self, label: &str) {
        let alpha = match &self.stack.active_layer().content {
            Content::Pixels { alpha, .. } => Some(alpha.clone()),
            Content::Adjustment { .. } | Content::Group => None,
        };
        let prior = Prior::Pixels {
            layer: self.stack.active_layer().id,
            img: self.img.clone(),
            alpha,
            deep: self.stack.active_layer().fractions().cloned(),
            light: self.stack.active_layer().light().cloned(),
        };
        self.record(label, prior);
    }

    /// The active layer holds pixels (operations and painting need one).
    pub fn active_is_pixels(&self) -> bool {
        self.stack.active_layer().is_pixels()
    }

    /// Why the active layer's pixels may not be edited, if they may not:
    /// an adjustment layer, or (L-18) its pixels locked.
    pub fn pixel_refusal(&self) -> Option<&'static str> {
        if self.stack.active_layer().is_group() {
            Some(GROUP_NOT_PIXELS)
        } else if !self.active_is_pixels() {
            Some(NOT_PIXELS)
        } else if self.stack.active_locks().pixels() {
            Some(crate::engine::layers::PIXELS_LOCKED)
        } else {
            None
        }
    }

    /// UX-205: makes the active layer transparent by `w` (no History step
    /// of its own: part of the step that asked for it).
    pub fn clear_alpha(&mut self, w: &Mask) {
        self.sync_out();
        if self.stack.clear_active(Some(w)).unwrap_or(false) {
            self.sync_in();
            self.version += 1;
            self.touch();
        }
    }

    /// Puts the checked-out pixels back into the stack.
    fn sync_out(&mut self) {
        if self.active_is_pixels() && (self.img.w, self.img.h) == (self.stack.w, self.stack.h) {
            let _ = self.stack.set_active_pixels(self.img.clone());
        }
    }

    /// Checks out the active layer's pixels (or the result, on an
    /// adjustment layer).
    fn sync_in(&mut self) {
        self.img = match self.stack.active_pixels() {
            Some(i) => i.clone(),
            None => self.stack.flattened(),
        };
    }

    /// UX-75: what Copy takes from the rectangle `r`: the active
    /// layer's pixels and, as coverage, the layer's own transparency times
    /// the selection.
    pub fn copied(&self, r: crate::core::Rect) -> (Image, Mask) {
        let img = self.img.crop(r);
        let mut alpha = Mask::full(img.w, img.h);
        let layer = match &self.stack.active_layer().content {
            crate::engine::layers::Content::Pixels { alpha, .. } => Some(alpha),
            _ => None,
        };
        for y in 0..img.h {
            for x in 0..img.w {
                let (sx, sy) = (r.x + x, r.y + y);
                let mut a = 255u32;
                if let Some(l) = layer.filter(|l| sx < l.w && sy < l.h) {
                    a = a * l.get(sx, sy) as u32 / 255;
                }
                if let Some(s) = &self.selection
                    && sx < s.mask.w
                    && sy < s.mask.h
                {
                    a = a * s.mask.get(sx, sy) as u32 / 255;
                }
                alpha.set(x, y, a as u8);
            }
        }
        (img, alpha)
    }

    /// The whole stack with the checked-out pixels in place.
    pub fn current_stack(&self) -> Stack {
        if self.stack.active_layer().is_pixels()
            && (self.img.w, self.img.h) == (self.stack.w, self.stack.h)
        {
            return self.stack.with_active_pixels(self.img.clone());
        }
        self.stack.clone()
    }

    /// The visible result, over white.
    pub fn composite(&self) -> Image {
        if self.stack.layers.len() == 1 && self.stack.is_simple() {
            return self.img.clone();
        }
        self.current_stack().flattened()
    }

    /// A layer command (spec/Layers.agda); the History label when it was a
    /// step. `selection` is the selection's coverage (for masks).
    pub fn layer_command(
        &mut self,
        cmd: &LayerCmd,
        selection: Option<&Mask>,
    ) -> Result<Option<String>, String> {
        self.layer_command_named(cmd, selection, None)
    }

    /// [`Doc::layer_command`], named `name` in History when given: the
    /// user's action, such as "Remove background" for the mask it makes
    /// (UX-65).
    pub fn layer_command_named(
        &mut self,
        cmd: &LayerCmd,
        selection: Option<&Mask>,
        name: Option<&str>,
    ) -> Result<Option<String>, String> {
        self.sync_out();
        let before = self.stack.clone();
        let (changed, moved) = self.stack.apply_cmd_sel(cmd, selection)?;
        if !changed {
            return Ok(None);
        }
        self.sync_in();
        self.version += 1;
        let sel = self.selection.clone();
        // M-11: the selection covers where the transformed pixels landed.
        if let Some(m) = moved {
            self.selection = Selection::from_soft(m);
        }
        // UX-19: choosing the active layer is not a change to save.
        let was = self.modified;
        self.touch();
        if matches!(cmd, LayerCmd::Select(_)) {
            self.modified = was;
        }
        if !cmd.is_step() {
            return Ok(None);
        }
        let label = name.map_or_else(|| cmd.label(), str::to_string);
        self.record(&label, Prior::Stack(Box::new(before), sel));
        Ok(Some(label))
    }

    /// After a fill or paint on the active layer: where it applied with
    /// weight `w`, a transparent layer gains coverage and the laid-down
    /// color (Photoshop). `before`/`after` cover `w`'s rectangle at `at`,
    /// and `after` is already in `img`.
    pub fn paint_alpha(&mut self, before: &Image, after: &Image, w: &Mask, at: (usize, usize)) {
        // L-18: transparency locked (here or on a group around it),
        // coverage stays as it is.
        if self.stack.active_locks().coverage() {
            return;
        }
        let mut changed = false;
        if let Some(alpha) = self.stack.active_alpha_mut() {
            changed =
                crate::engine::layers::paint_alpha(&mut self.img, alpha, before, after, w, at);
            self.touch();
        }
        if changed {
            // L-52: painted on, a text layer is pixels.
            self.stack.active_layer_mut().text = None;
        }
    }

    /// Runs a catalog operation now (agents): pixel operations on the
    /// active layer through `selection`; geometry on every layer;
    /// operations that bring in other images flatten first. Returns the
    /// History label.
    pub fn apply_catalog(
        &mut self,
        op: &'static crate::engine::catalog::Operation,
        params: &serde_json::Map<String, serde_json::Value>,
        selection: Option<&Mask>,
        images: &crate::engine::catalog::Images,
        backup: bool,
        mix: crate::engine::blend::Mix,
    ) -> Result<String, String> {
        use crate::engine::catalog::{self, Reach};
        let label = if params.is_empty() {
            op.title.to_string()
        } else {
            format!("{} {}", op.title, serde_json::Value::Object(params.clone()))
        };
        let before = self.current_stack();
        match op.reach {
            // Every layer, its transparency and its mask together (L-80),
            // also when there is one layer.
            Reach::Geometry => {
                let mut st = self.current_stack();
                if catalog::image_refs(op, params).is_empty() {
                    st.transform(op, params, selection)?;
                } else {
                    st = Stack::new(catalog::run(
                        op,
                        params,
                        &st.flattened(),
                        selection,
                        images,
                    )?);
                }
                if backup {
                    self.push_stack_undo(op.title);
                }
                self.set_stack(st);
            }
            _ => {
                if let Some(why) = self.pixel_refusal() {
                    return Err(why.into());
                }
                let clear = catalog::clearing(op, params, selection, self.img.w, self.img.h)?;
                if clear.is_some() && !self.stack.can_clear() {
                    return Err(catalog::NO_TRANSPARENT_INTERIOR.into());
                }
                // Merge to HDR makes the layer 32-bit first: its result is light.
                let mut backed_up = false;
                if op.name == "merge_to_hdr"
                    && self.stack.active_layer().is_pixels()
                    && self.stack.active_layer().light().is_none()
                {
                    crate::engine::on_light::check_shots(
                        op,
                        params,
                        images,
                        (self.img.w, self.img.h),
                    )?;
                    // Undo goes back to before it was 32-bit.
                    if backup {
                        self.push_undo(op.title);
                        backed_up = true;
                    }
                    self.sync_out();
                    self.stack.set_bits(crate::depth::Bits::B32);
                    self.sync_in();
                }
                // Filters must not mix in the color under transparent pixels,
                // and the result is blended onto the picture as the panel's
                // Blend says.
                let process = |src: &Image| -> Result<Image, String> {
                    let bled = self
                        .stack
                        .active_alpha()
                        .filter(|_| !crate::engine::is_fill(op))
                        .and_then(|a| crate::engine::layers::bleed_hidden(src, a));
                    let mut out =
                        catalog::run(op, params, bled.as_ref().unwrap_or(src), selection, images)?;
                    if bled.is_some()
                        && let Some(a) = self.stack.active_alpha()
                    {
                        crate::engine::layers::restore_hidden(&mut out, src, a);
                    }
                    if !mix.is_plain() {
                        out = mix.apply(src, out);
                    }
                    Ok(out)
                };
                // L-111: on a 16-bit layer it runs on the picture and on the
                // picture one level up, and the two results are taken together.
                let deep = self
                    .deep_fractions()
                    .filter(|_| !crate::engine::is_fill(op));
                // L-122: an operation that knows light, on a float layer.
                let on_light = match self.stack.active_layer().light() {
                    Some(light)
                        if !crate::engine::is_fill(op)
                            && mix.is_plain()
                            && self.stack.active_pixels() == Some(&self.img) =>
                    {
                        crate::engine::on_light::run(
                            op, params, &self.img, light, selection, images,
                        )
                        .transpose()?
                    }
                    _ => None,
                };
                if let Some((out, light)) = on_light {
                    if backup && !backed_up {
                        self.push_undo(op.title);
                    }
                    self.set_image_light(out, light);
                    return Ok(label);
                }
                // L-122: any other operation on a float layer works on the
                // 8-bit picture; the pixels it leaves alone keep their light.
                let light_was = self
                    .stack
                    .active_layer()
                    .light()
                    .filter(|_| self.stack.active_pixels() == Some(&self.img))
                    .cloned();
                let (out, merged) = match &deep {
                    Some(d) => {
                        let at = process(&self.img)?;
                        let near = process(&crate::depth::neighbor(&self.img))?;
                        let (img, dp) = d.merge(&at, &near);
                        (img, Some(dp))
                    }
                    None => (process(&self.img)?, None),
                };
                if backup {
                    self.push_undo(op.title);
                }
                let before = std::mem::replace(&mut self.img, out.clone());
                if before != out {
                    // L-52: painted on, a text layer is pixels.
                    self.stack.active_layer_mut().text = None;
                }
                if crate::engine::is_fill(op) && (before.w, before.h) == (out.w, out.h) {
                    let cover = catalog::fill_cover(op, params, selection, out.w, out.h);
                    self.paint_alpha(&before, &out, &cover, (0, 0));
                    let painted = self.img.clone();
                    self.set_image(painted);
                } else if let Some(dp) = merged {
                    self.set_image_deep(out, dp);
                } else if let Some(l) = light_was.and_then(|l| l.after_edit(&before, &out)) {
                    self.set_image_light(out, l);
                } else {
                    self.set_image(out);
                }
                if let Some(c) = &clear {
                    self.clear_alpha(c);
                }
            }
        }
        // L-3: a command that changes nothing is no history step.
        if backup && self.current_stack() == before {
            self.drop_last_undo();
        }
        Ok(label)
    }

    /// M-9: the active unit's layers by position, as they are: what an
    /// open transform resamples from, however many drags follow.
    pub fn unit_layers(&self) -> Vec<(usize, crate::engine::layers::Layer)> {
        let st = self.current_stack();
        st.unit(st.active)
            .map(|k| (k, st.layers[k].clone()))
            .collect()
    }

    /// M-9: the original layers put back (and the selection as it was).
    fn transform_restore(
        &mut self,
        original: &[(usize, crate::engine::layers::Layer)],
        selection: Option<Selection>,
    ) {
        self.sync_out();
        for (k, l) in original {
            if let Some(slot) = self.stack.layers.get_mut(*k) {
                *slot = l.clone();
            }
        }
        self.selection = selection;
        self.sync_in();
        self.version += 1;
        self.mark_stale();
    }

    /// M-9: shows `t` of the original, resampled once from it, without a
    /// history step; `cover` is the selection's coverage when it opened
    /// (M-11: the selection follows the pixels).
    pub fn transform_live(
        &mut self,
        original: &[(usize, crate::engine::layers::Layer)],
        t: &crate::ops::transform::Affine,
        cover: Option<&Mask>,
        selection: Option<Selection>,
    ) -> Result<(), String> {
        // The original layers go back in place of the last live result
        // (the active one among them, so nothing is written back first),
        // and the result is checked out once.
        for (k, l) in original {
            if let Some(slot) = self.stack.layers.get_mut(*k) {
                *slot = l.clone();
            }
        }
        self.selection = selection;
        let r = self.stack.transform_active(t, cover);
        self.sync_in();
        self.version += 1;
        self.touch();
        if let Some(m) = r?.1 {
            self.selection = Selection::from_soft(m);
        }
        Ok(())
    }

    /// The picture as it was when the transform opened, `f` times smaller:
    /// what a drag on a big picture is previewed on.
    pub fn transform_base(
        &self,
        original: &[(usize, crate::engine::layers::Layer)],
        f: usize,
    ) -> Stack {
        let mut st = self.current_stack();
        for (k, l) in original {
            if let Some(slot) = st.layers.get_mut(*k) {
                *slot = l.clone();
            }
        }
        st.reduced(f)
    }

    /// M-9: the transform closed as one step: the original back, then the
    /// command (none when it is the identity). The History label.
    pub fn transform_commit(
        &mut self,
        original: &[(usize, crate::engine::layers::Layer)],
        t: &crate::ops::transform::Affine,
        cover: Option<&Mask>,
        selection: Option<Selection>,
    ) -> Result<Option<String>, String> {
        self.transform_restore(original, selection);
        self.layer_command(&LayerCmd::Transform(*t), cover)
    }

    /// M-9: Escape (or Undo) while a transform is open: the content as it
    /// was, no step, and the picture unchanged if it was.
    pub fn transform_cancel(
        &mut self,
        original: &[(usize, crate::engine::layers::Layer)],
        selection: Option<Selection>,
        modified: bool,
    ) {
        self.transform_restore(original, selection);
        self.modified = modified;
    }

    /// Shows an adjustment layer with other parameters, without a history
    /// step (while its panel is open).
    pub fn set_adjustment_live(
        &mut self,
        layer: u64,
        new: &serde_json::Map<String, serde_json::Value>,
    ) {
        if let Some(l) = self.stack.layers.iter_mut().find(|l| l.id == layer)
            && let Content::Adjustment { params, .. } = &mut l.content
            && params != new
        {
            *params = new.clone();
            self.mark_stale();
            self.version += 1;
        }
    }

    /// The pixel as drawn on screen (honors a layer hidden for comparing).
    pub fn shown_pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let mut st = self.stack.clone();
        if let Some(id) = self.hide_live
            && let Some(l) = st.layers.iter_mut().find(|l| l.id == id)
        {
            l.visible = false;
        }
        let mut px = st.display(Some(&self.img)).get(x, y);
        // F-4: as the screen shows it.
        self.for_screen(&mut px);
        px
    }

    /// Draws the picture without `layer` (or with all layers again).
    pub fn hide_live(&mut self, layer: Option<u64>) {
        if self.hide_live != layer {
            self.hide_live = layer;
            self.mark_stale();
        }
    }

    /// Shows the active layer at another opacity, without a history step
    /// (while its slider is dragged).
    pub fn set_opacity_live(&mut self, v: u8) {
        let l = self.stack.active_layer_mut();
        if l.opacity != v {
            l.opacity = v;
            self.mark_stale();
        }
    }

    /// The active layer is fully opaque (painting needs no coverage).
    pub fn active_is_opaque(&self) -> bool {
        match &self.stack.active_layer().content {
            Content::Pixels { alpha, .. } => alpha.data.iter().all(|&a| a == 255),
            Content::Adjustment { .. } | Content::Group => true,
        }
    }

    /// Records the whole stack before a change that touches every layer.
    pub fn push_stack_undo(&mut self, label: &str) {
        self.push_stack_undo_of(label, self.current_stack());
    }

    /// [`push_stack_undo`](Self::push_stack_undo) with the stack already
    /// made (W-24: a large picture's is not made twice).
    pub fn push_stack_undo_of(&mut self, label: &str, stack: Stack) {
        let prior = Prior::Stack(Box::new(stack), self.selection.clone());
        self.record(label, prior);
    }

    /// [`set_stack`](Self::set_stack), recording the stack it replaces
    /// for Undo by moving it there: W-24, a large picture's layers are not
    /// copied for Undo before the job (the page showed them meanwhile).
    pub fn set_stack_recorded(&mut self, label: &str, stack: Stack) {
        let resized = (stack.w, stack.h) != (self.stack.w, self.stack.h);
        let mut old = std::mem::replace(&mut self.stack, stack);
        let img = std::mem::replace(&mut self.img, Image::new(1, 1, [0; 3]));
        if old.active_layer().is_pixels() && (img.w, img.h) == (old.w, old.h) {
            let _ = old.set_active_pixels(img);
        }
        self.push_stack_undo_of(label, old);
        self.sync_in();
        self.after_replace();
        if resized {
            self.fit_pending = true;
        }
    }

    /// F-4: Image › Color profile › Convert to sRGB: every layer converted,
    /// the profile dropped, one History step; its label, or `None` when the
    /// picture is sRGB already.
    pub fn convert_to_srgb(&mut self) -> Option<String> {
        self.stack.profile.as_ref()?;
        let label = crate::i18n::n_("Convert to sRGB");
        let converted = self.current_stack().in_srgb().into_owned();
        self.set_stack_recorded(label, converted);
        Some(label.to_string())
    }

    /// Replaces the stack (after a job that changed every layer).
    pub fn set_stack(&mut self, mut stack: Stack) {
        let resized = (stack.w, stack.h) != (self.stack.w, self.stack.h);
        // The picture's own details and color space (F-13, F-4) stay with
        // it: a job's stack comes back without them.
        if stack.profile.is_none() {
            stack.profile = self.stack.profile.clone();
        }
        if stack.metadata.is_empty() {
            stack.metadata = std::mem::take(&mut self.stack.metadata);
        }
        self.stack = stack;
        self.sync_in();
        self.after_replace();
        if resized {
            self.fit_pending = true;
        }
    }

    /// Forget the step just recorded: the command it was for failed and
    /// changed nothing (spec/History.agda: a failure leaves no step).
    pub fn drop_last_undo(&mut self) {
        if self.undo.pop().is_some() {
            self.redo = std::mem::take(&mut self.replaced_redo);
            let mut back = std::mem::take(&mut self.evicted);
            back.append(&mut self.undo);
            self.undo = back;
        }
    }

    /// Change the selection as a history step.
    pub fn change_selection(&mut self, label: &str, selection: Option<Selection>) {
        let prior = Prior::Selection(self.selection.take());
        self.record(label, prior);
        self.selection = selection;
    }

    /// Steps that can be redone, next first.
    pub fn redo_history(&self) -> Vec<String> {
        self.redo.iter().rev().map(|(l, _)| l.clone()).collect()
    }

    /// Steps that can be undone, oldest first.
    pub fn history(&self) -> Vec<String> {
        self.undo.iter().map(|(l, _)| l.clone()).collect()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Swap `prior` in, returning what it replaced.
    fn restore(&mut self, prior: Prior) -> Prior {
        match prior {
            Prior::Pixels {
                layer,
                img,
                alpha,
                deep,
                light,
            } => {
                self.sync_out();
                let Some(k) = self.stack.layers.iter().position(|l| l.id == layer) else {
                    // Cannot happen: a layer's removal is itself a step.
                    return Prior::Pixels {
                        layer,
                        img,
                        alpha,
                        deep,
                        light,
                    };
                };
                let layer_ref = &mut self.stack.layers[k];
                let old_deep = layer_ref.fractions().cloned();
                let old_light = layer_ref.light().cloned();
                let (old_img, old_alpha) = match &mut layer_ref.content {
                    Content::Pixels { img: i, alpha: a } => {
                        let oi = std::mem::replace(i, img);
                        let oa = match alpha {
                            Some(al) => Some(std::mem::replace(a, al)),
                            None => None,
                        };
                        (oi, oa)
                    }
                    Content::Adjustment { .. } | Content::Group => (img, alpha),
                };
                layer_ref.deep = deep;
                layer_ref.light = light;
                self.sync_in();
                self.after_replace();
                Prior::Pixels {
                    layer,
                    img: old_img,
                    alpha: old_alpha,
                    deep: old_deep,
                    light: old_light,
                }
            }
            Prior::Selection(sel) => Prior::Selection(std::mem::replace(&mut self.selection, sel)),
            Prior::Stack(st, sel) => {
                self.sync_out();
                let cur_sel = self.selection.take();
                let cur = std::mem::replace(&mut self.stack, *st);
                self.sync_in();
                self.after_replace();
                self.selection = sel;
                Prior::Stack(Box::new(cur), cur_sel)
            }
        }
    }

    /// Content steps taken (selections don't count).
    fn position(&self) -> usize {
        self.evicted_count + self.undo.iter().filter(|(_, p)| p.is_content()).count()
    }

    /// The image was loaded or saved as it is now.
    pub fn mark_clean(&mut self) {
        self.clean_at = Some(self.position());
        self.modified = false;
    }

    /// What is on screen was not kept anywhere (a restored session).
    pub fn mark_unsaved(&mut self) {
        self.clean_at = None;
        self.modified = true;
    }

    /// UX-122: Clear or Cut the selected area of the active layer
    /// (see `Stack::clear_active`), one History step named `label`.
    pub fn clear_area(&mut self, label: &str, w: &Mask) -> Result<bool, String> {
        self.sync_out();
        let before = self.stack.clone();
        if !self.stack.clear_active(Some(w))? {
            return Ok(false);
        }
        self.sync_in();
        self.version += 1;
        self.touch();
        let sel = self.selection.clone();
        self.record(label, Prior::Stack(Box::new(before), sel));
        Ok(true)
    }

    /// How many steps Undo has.
    pub fn undo_steps(&self) -> usize {
        self.undo.len()
    }

    /// AS-88: what was undone cannot be redone (a cancelled command's
    /// steps, taken back).
    pub fn forget_redo(&mut self) {
        self.redo.clear();
    }

    /// UX-118: the newest step joins the one before it: one Undo goes back
    /// past both (a run of arrow-key nudges is one step).
    pub fn merge_last_step_into_previous(&mut self) {
        if self.undo.len() >= 2 {
            self.undo.pop();
        }
    }

    pub fn undo(&mut self) -> Option<String> {
        let (label, prior) = self.undo.pop()?;
        let size = (self.img.w, self.img.h);
        let content = prior.is_content();
        let cur = self.restore(prior);
        self.redo.push((label.clone(), cur));
        if content {
            self.modified = self.clean_at != Some(self.position());
        }
        self.refit_if_resized(size);
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let (label, prior) = self.redo.pop()?;
        let size = (self.img.w, self.img.h);
        let content = prior.is_content();
        let cur = self.restore(prior);
        self.undo.push((label.clone(), cur));
        if content {
            self.modified = self.clean_at != Some(self.position());
        }
        self.refit_if_resized(size);
        Some(label)
    }

    /// Undoing or redoing a crop or resize changes the picture's size: fit
    /// it to the window again (UX-16).
    fn refit_if_resized(&mut self, before: (usize, usize)) {
        if (self.img.w, self.img.h) != before {
            self.fit_pending = true;
        }
    }

    /// The pixels before the most recent pixel step (what Undo would
    /// restore; used by Erase and the brush).
    pub fn last_backup(&self) -> Option<&Image> {
        let active = self.stack.active_layer().id;
        self.undo.iter().rev().find_map(|(_, p)| match p {
            Prior::Pixels { layer, img, .. } if *layer == active => Some(img),
            _ => None,
        })
    }

    /// Replace the active layer's pixels (after an operation) and mark the
    /// view stale. A new size (single-layer documents only: multi-layer
    /// geometry goes through `replace_stack`) resizes the document.
    /// L-52: the active layer's pixels were changed directly; a text layer
    /// is pixels from now on.
    pub fn raster_active_text(&mut self) {
        self.stack.active_layer_mut().text = None;
    }

    pub fn set_image(&mut self, img: Image) {
        if (img.w, img.h) != (self.stack.w, self.stack.h) {
            let mut fresh = crate::i18n::as_person(|| Stack::new(img.clone()));
            fresh.profile = self.stack.profile.clone();
            fresh.metadata = std::mem::take(&mut self.stack.metadata);
            self.stack = fresh;
            self.fit_pending = true;
        }
        if img != self.img {
            // L-52: painted on, a text layer is pixels.
            self.stack.active_layer_mut().text = None;
        }
        self.img = img;
        self.after_replace();
    }

    /// L-111: the fractions of the active layer's pixels, as a picture, when
    /// it is a 16-bit layer and its pixels are the checked-out ones.
    pub fn deep_lo(&self) -> Option<Image> {
        self.deep_fractions().map(|d| Image {
            w: self.img.w,
            h: self.img.h,
            px: d.lo,
        })
    }

    /// The active layer's fractions, when it is a 16-bit layer whose pixels
    /// are the checked-out ones.
    fn deep_fractions(&self) -> Option<crate::depth::Deep> {
        let d = self.stack.active_layer().fractions()?;
        (self.stack.active_pixels() == Some(&self.img)).then(|| d.clone())
    }

    /// [`set_image`](Self::set_image) for a float layer's new light (L-122).
    pub fn set_image_light(&mut self, img: Image, light: crate::depth::Light) {
        self.set_image(img.clone());
        if self.active_is_pixels() && (img.w, img.h) == (self.stack.w, self.stack.h) {
            let _ = self.stack.set_active_light(img, light);
        }
    }

    /// [`set_image`](Self::set_image) for a 16-bit layer's new pixels.
    pub fn set_image_deep(&mut self, img: Image, deep: crate::depth::Deep) {
        self.set_image(img.clone());
        if self.active_is_pixels() && (img.w, img.h) == (self.stack.w, self.stack.h) {
            let _ = self.stack.set_active_pixels_deep(img, deep);
        }
    }

    fn after_replace(&mut self) {
        self.version += 1;
        // A selection of another size no longer fits.
        if self
            .selection
            .as_ref()
            .is_some_and(|s| s.mask.w != self.img.w || s.mask.h != self.img.h)
        {
            self.selection = None;
        }
        self.touch();
    }

    pub fn touch(&mut self) {
        self.modified = true;
        self.mark_stale();
    }

    /// Chooses what painting changes: the layer's picture or its mask (and
    /// whether the mask is shown alone). Only a layer with a mask has one.
    pub fn set_mask_target(&mut self, edit: bool, view: bool) {
        let has = self.stack.active_layer().mask.is_some();
        let (edit, view) = (edit && has, view && has);
        if (edit, view) != (self.edit_mask, self.view_mask) {
            self.edit_mask = edit;
            self.view_mask = view;
            self.mark_stale();
        }
    }

    pub fn mark_stale(&mut self) {
        self.stale = true;
        self.rev = self.rev.wrapping_add(1);
    }

    /// A number that changes whenever what is shown does.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// The canvas texture's reduction at the picture's zoom (UX-161), 1 for
    /// a picture beyond the GPU's limit (reduced to fit instead, UX-17).
    pub fn texture_mip(&self, max_side: usize) -> usize {
        if self.stack.w.max(self.stack.h) > max_side {
            1
        } else {
            mip_factor(self.zoom)
        }
    }

    /// UX-324: the picture's light for an HDR screen, as RGBA half floats
    /// encoded with the sRGB curve extended (above 1 brighter than white,
    /// below 0 outside sRGB's colors), in sRGB's primaries, darker by the
    /// HDR view's stops, reduced as the canvas texture is. `None` when the
    /// canvas shows something else (a mask, a layer hidden) or there is no
    /// light.
    pub fn hdr_pixels(
        &self,
        mip: usize,
        max_side: usize,
    ) -> Option<(usize, usize, Vec<[half::f16; 4]>)> {
        if self.view_mask || self.hide_live.is_some() || !self.stack.has_light() {
            return None;
        }
        let (light, _) = self.stack.composite_light(true);
        let k = 2f32.powi(self.view_ev as i32);
        let to_srgb = self
            .stack
            .profile
            .as_ref()
            .and_then(crate::formats::icc::to_screen);
        let mut px: Vec<[f32; 3]> = light
            .iter()
            .map(|p| {
                let l = p.map(|v| v.to_f32() * k);
                match &to_srgb {
                    Some(t) => t.linear_to_srgb(l),
                    None => l,
                }
            })
            .collect();
        let (mut w, mut h) = (self.stack.w, self.stack.h);
        // As the 8-bit texture: reduced by `mip`, then to the GPU's limit.
        for f in [
            mip,
            w.div_ceil(mip)
                .max(h.div_ceil(mip))
                .div_ceil(max_side.max(1)),
        ] {
            if f > 1 {
                (px, w, h) = box_reduce(&px, w, h, f);
            }
        }
        let enc = |v: f32| {
            let e = crate::depth::encode(v.abs());
            half::f16::from_f32(if v < 0.0 { -e } else { e })
        };
        let out = px
            .iter()
            .map(|p| [enc(p[0]), enc(p[1]), enc(p[2]), half::f16::ONE])
            .collect();
        Some((w, h, out))
    }

    /// Only `r` changed.
    pub fn touch_rect(&mut self, r: Rect) {
        self.modified = true;
        self.rev = self.rev.wrapping_add(1);
        self.dirty = Some(match self.dirty {
            None => r,
            Some(d) => {
                let (x0, y0) = (d.x.min(r.x), d.y.min(r.y));
                let (x1, y1) = ((d.x + d.w).max(r.x + r.w), (d.y + d.h).max(r.y + r.h));
                Rect {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                }
            }
        });
    }

    pub fn texture(&mut self, ctx: &egui::Context) -> &TextureHandle {
        let opts = if self.zoom >= 1.0 {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        // Asked only when the texture is redone: it reads every pixel's
        // alpha, too slow for each frame of a large picture (UX-200).
        let simple = || self.stack.layers.len() == 1 && self.stack.is_simple();
        // A picture beyond the GPU's texture size is shown reduced, and
        // redrawn whole when part of it changes (UX-17).
        let max_side = ctx.input(|i| i.max_texture_side);
        let reduced = self.stack.w.max(self.stack.h) > max_side;
        // UX-161: zoomed out by half or more, the texture is a correct
        // (box-filtered) reduction, so fine detail looks as a downscale shows
        // it, not aliased by unfiltered sampling. A picture beyond the GPU
        // limit keeps its own whole-number reduction (UX-17).
        let mip = if reduced { 1 } else { mip_factor(self.zoom) };
        if self.stale
            || self.tex.is_none()
            || self.tex_mip != mip
            || (reduced && self.dirty.is_some())
            || (self.view_ev != 0 && self.dirty.is_some() && self.stack.has_light())
        {
            let ci = self.texture_image(mip, max_side);
            match &mut self.tex {
                Some(t) => t.set(ci, opts),
                None => self.tex = Some(ctx.load_texture(format!("doc{}", self.id), ci, opts)),
            }
            self.stale = false;
            self.tex_mip = mip;
            self.dirty = None;
        } else if let (Some(r), true) = (self.dirty.take(), self.tex.is_some()) {
            let screen = self
                .stack
                .profile
                .as_ref()
                .and_then(crate::formats::icc::to_screen);
            let monitor = crate::formats::icc::monitor();
            let for_screen = |raw: &mut [u8]| {
                if let Some(t) = &screen {
                    t.rgb_bytes(raw);
                }
                if let Some(m) = &monitor {
                    m.rgb_bytes(raw);
                }
            };
            let r = Rect {
                w: r.w.min(self.img.w.saturating_sub(r.x)),
                h: r.h.min(self.img.h.saturating_sub(r.y)),
                ..r
            };
            if !r.is_empty() && mip > 1 {
                // Painting while zoomed out: redo only the blocks that
                // changed, on the grid of the reduction.
                let x0 = r.x / mip * mip;
                let y0 = r.y / mip * mip;
                let a = Rect {
                    x: x0,
                    y: y0,
                    w: (r.x + r.w)
                        .div_ceil(mip)
                        .saturating_mul(mip)
                        .min(self.img.w)
                        - x0,
                    h: (r.y + r.h)
                        .div_ceil(mip)
                        .saturating_mul(mip)
                        .min(self.img.h)
                        - y0,
                };
                let part = if simple() {
                    let mut p = Image::new(a.w, a.h, [0; 3]);
                    for y in 0..a.h {
                        p.row_mut(y)
                            .copy_from_slice(&self.img.row(a.y + y)[a.x..a.x + a.w]);
                    }
                    p
                } else {
                    self.stack.display_region(Some(&self.img), a)
                };
                let small = reduce_by(&part, mip);
                let mut raw: Vec<u8> = small.px.iter().flatten().copied().collect();
                for_screen(&mut raw);
                if let Some(t) = self.tex.as_mut() {
                    t.set_partial(
                        [a.x / mip, a.y / mip],
                        ColorImage::from_rgb([small.w, small.h], &raw),
                        opts,
                    );
                }
            } else if !r.is_empty() {
                let mut raw: Vec<u8> = if simple() {
                    (r.y..r.y + r.h)
                        .flat_map(|y| self.img.row(y)[r.x..r.x + r.w].iter().flatten().copied())
                        .collect()
                } else {
                    // Painting on a layered image: recomposite what changed.
                    let part = self.stack.display_region(Some(&self.img), r);
                    part.px.iter().flatten().copied().collect()
                };
                for_screen(&mut raw);
                if let Some(t) = self.tex.as_mut() {
                    t.set_partial([r.x, r.y], ColorImage::from_rgb([r.w, r.h], &raw), opts);
                }
            }
        }
        self.tex.as_ref().unwrap()
    }

    /// The whole picture as a texture shows it: reduced `mip` times (UX-161)
    /// and no bigger than the GPU takes.
    fn texture_image(&self, mip: usize, max_side: usize) -> ColorImage {
        let simple = || self.stack.layers.len() == 1 && self.stack.is_simple();
        let shown;
        let img = if self.view_mask
            && let Some(m) = &self.stack.active_layer().mask
        {
            // The mask alone: white shows, black hides.
            shown = Image {
                w: m.w,
                h: m.h,
                px: m.data.iter().map(|&v| [v, v, v]).collect(),
            };
            &shown
        } else if let Some(id) = self.hide_live {
            let mut st = self.stack.clone();
            if let Some(l) = st.layers.iter_mut().find(|l| l.id == id) {
                l.visible = false;
            }
            shown = st.display(Some(&self.img));
            &shown
        } else if self.view_ev != 0 && self.stack.has_light() {
            // UX-323: the light, darker by the view's stops.
            shown = hdr_view(&self.stack, self.view_ev);
            &shown
        } else if simple() {
            &self.img
        } else {
            shown = self.stack.display(Some(&self.img));
            &shown
        };
        let mipped;
        let img = if mip > 1 {
            mipped = reduce_by(img, mip);
            &mipped
        } else {
            img
        };
        let img = for_texture(img, max_side);
        let mut raw: Vec<u8> = img.px.iter().flatten().copied().collect();
        self.for_screen(&mut raw);
        ColorImage::from_rgb([img.w, img.h], &raw)
    }

    /// F-4: RGB bytes of this picture converted for the screen (sRGB), when
    /// the picture is in another color space.
    pub fn for_screen(&self, raw: &mut [u8]) {
        if let Some(t) = self
            .stack
            .profile
            .as_ref()
            .and_then(crate::formats::icc::to_screen)
        {
            t.rgb_bytes(raw);
        }
        // F-35: then into the monitor's own space, when one is set.
        if let Some(m) = crate::formats::icc::monitor() {
            m.rgb_bytes(raw);
        }
    }

    /// [`Doc::for_screen`] for a picture.
    pub fn image_for_screen<'a>(&self, img: &'a Image) -> std::borrow::Cow<'a, Image> {
        let shown = match self
            .stack
            .profile
            .as_ref()
            .and_then(crate::formats::icc::to_screen)
        {
            Some(t) => std::borrow::Cow::Owned(t.image(img)),
            None => std::borrow::Cow::Borrowed(img),
        };
        // F-35: and into the monitor's space.
        match crate::formats::icc::monitor() {
            Some(m) => std::borrow::Cow::Owned(m.image(&shown)),
            None => shown,
        }
    }

    /// UX-99: the texture for the second view at `zoom`: the main view's
    /// when that one suits (same reduction and filtering), else its own,
    /// reduced for this zoom, so it is as sharp as the main view would be.
    pub fn second_texture(&mut self, ctx: &egui::Context, zoom: f32) -> egui::TextureId {
        let max_side = ctx.input(|i| i.max_texture_side);
        let reduced = self.stack.w.max(self.stack.h) > max_side;
        let mip = if reduced { 1 } else { mip_factor(zoom) };
        let near = zoom >= 1.0;
        let main = self.texture(ctx).id();
        if mip == self.tex_mip && near == (self.zoom >= 1.0) {
            self.tex2 = None;
            return main;
        }
        let opts = if near {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        let fresh =
            matches!(&self.tex2, Some((_, m, n, r)) if *m == mip && *n == near && *r == self.rev);
        if !fresh {
            let ci = self.texture_image(mip, max_side);
            match &mut self.tex2 {
                Some((t, ..)) => t.set(ci, opts),
                None => {
                    let t = ctx.load_texture(format!("doc{}-second", self.id), ci, opts);
                    self.tex2 = Some((t, mip, near, self.rev));
                }
            }
            if let Some(t) = &mut self.tex2 {
                (t.1, t.2, t.3) = (mip, near, self.rev);
            }
        }
        self.tex2.as_ref().map(|t| t.0.id()).unwrap_or(main)
    }

    /// The second view's reduction, for tests.
    #[doc(hidden)]
    pub fn second_texture_size(&self) -> Option<[usize; 2]> {
        self.tex2.as_ref().map(|t| t.0.size())
    }

    pub fn title(&self) -> String {
        format!("{}{}", self.name, if self.modified { " *" } else { "" })
    }
}

#[cfg(test)]
mod hdr_view_tests {
    use super::*;

    /// UX-324: an HDR screen gets the light as it is (4 times white is the
    /// sRGB curve's value for 4, above 1), darker by the HDR view, reduced
    /// as the canvas texture, and nothing for a picture without light.
    #[test]
    fn hdr_screen_pixels_carry_light_above_white() {
        let px = vec![[half::f16::from_f32(4.0); 3]; 4 * 2];
        let (img, light) = crate::depth::Light::from_samples(4, 2, px);
        let mut st = Stack::new(img.clone());
        st.layers[0].light = Some(light);
        let mut d = Doc::from_stack(1, "a.png".into(), None, st);
        let (w, h, out) = d.hdr_pixels(1, 4096).unwrap();
        assert_eq!((w, h), (4, 2));
        let v = out[0][0].to_f32();
        assert!(
            (v - crate::depth::encode(4.0)).abs() < 0.01 && v > 1.5,
            "{v}"
        );
        assert_eq!(out[0][3].to_f32(), 1.0);
        d.view_ev = -2;
        let (_, _, out) = d.hdr_pixels(1, 4096).unwrap();
        assert!((out[0][0].to_f32() - 1.0).abs() < 0.01);
        // Reduced by 2, and to the GPU's limit of 1 pixel.
        assert_eq!(d.hdr_pixels(2, 4096).map(|p| (p.0, p.1)), Some((2, 1)));
        assert_eq!(d.hdr_pixels(1, 1).map(|p| (p.0, p.1)), Some((1, 1)));
        // A mask shown, or no light: the ordinary texture.
        d.view_mask = true;
        assert!(d.hdr_pixels(1, 4096).is_none());
        let plain = Doc::new(2, "b.png".into(), None, img);
        assert!(plain.hdr_pixels(1, 4096).is_none());
    }

    /// L-122: an operation that does not know light, on a float layer,
    /// leaves it a float layer: Levels as they are change nothing (the
    /// light above white stays), Invert gives exact new colors.
    #[test]
    fn eight_bit_operations_keep_a_float_layer() {
        let px = vec![[half::f16::from_f32(3.0); 3]; 4];
        let (img, light) = crate::depth::Light::from_samples(2, 2, px);
        let mut st = Stack::new(img);
        st.layers[0].light = Some(light);
        let mut d = Doc::from_stack(1, "a.png".into(), None, st);
        assert_eq!(d.current_stack().layers[0].bits(), crate::depth::Bits::B32);
        let images = crate::ui::catalog::Images::new();
        for name in ["levels", "invert"] {
            let op = crate::ui::catalog::find(name).unwrap();
            d.apply_catalog(
                op,
                &Default::default(),
                None,
                &images,
                true,
                Default::default(),
            )
            .unwrap();
            let st = d.current_stack();
            assert_eq!(st.layers[0].bits(), crate::depth::Bits::B32, "{name}");
            let top = st.layers[0].light().unwrap().px[0][0].to_f32();
            if name == "levels" {
                assert!((top - 3.0).abs() < 0.01, "{top}");
            } else {
                assert!(top < 0.01, "{top}");
            }
        }
    }

    /// UX-324: a Display P3 picture's light reaches the screen in sRGB's
    /// primaries: P3's pure green is outside sRGB (red below 0) and keeps
    /// its brightness.
    #[test]
    fn hdr_screen_pixels_convert_wide_gamut() {
        let p3 = crate::formats::icc::tests::display_p3();
        let px = vec![[half::f16::ZERO, half::f16::from_f32(2.0), half::f16::ZERO]];
        let (img, light) = crate::depth::Light::from_samples(1, 1, px);
        let mut st = Stack::new(img);
        st.layers[0].light = Some(light);
        st.profile = Some(std::sync::Arc::new(p3));
        let d = Doc::from_stack(1, "a.jpg".into(), None, st);
        let (_, _, out) = d.hdr_pixels(1, 4096).unwrap();
        let [r, g, b, _] = out[0].map(|v| v.to_f32());
        assert!(r < -0.1, "red {r}");
        assert!(g > 1.0, "green {g}");
        assert!(b < 0.0, "blue {b}");
    }

    /// UX-323: a highlight at 4 times white shows at white as it is, and
    /// below white two stops darker; what is below white darkens too.
    #[test]
    fn the_hdr_view_darkens_the_light() {
        let px = vec![[half::f16::from_f32(4.0); 3], [half::f16::from_f32(0.5); 3]];
        let (img, light) = crate::depth::Light::from_samples(2, 1, px);
        let mut st = Stack::new(img);
        st.layers[0].light = Some(light);
        assert_eq!(hdr_view(&st, 0).px[0], [255; 3]);
        let two = hdr_view(&st, -2);
        // 4 x 1/4 = 1: white still; 0.5 x 1/4 = 0.125 linear: about 99.
        assert!(two.px[0][0] >= 254, "{:?}", two.px[0]);
        assert!(two.px[1][0].abs_diff(99) <= 2, "{:?}", two.px[1]);
        let three = hdr_view(&st, -3);
        assert!(three.px[0][0] < 240, "{:?}", three.px[0]);
    }
}

#[cfg(test)]
mod texture_tests {
    use super::*;

    /// UX-75: Copy takes the layer's transparency and the selection.
    #[test]
    fn copy_keeps_transparency_and_the_selection_shape() {
        let mut d = Doc::new(1, "t".into(), None, Image::new(10, 8, [200, 30, 30]));
        d.layer_command(&LayerCmd::New, None).unwrap();
        if let Content::Pixels { alpha, .. } = &mut d.stack.active_layer_mut().content {
            alpha.set(2, 2, 255);
            alpha.set(3, 2, 128);
        }
        let all = Rect {
            x: 0,
            y: 0,
            w: 10,
            h: 8,
        };
        let (_, a) = d.copied(all);
        assert_eq!((a.get(2, 2), a.get(3, 2), a.get(7, 7)), (255, 128, 0));
        // On the background (opaque), the selection's shape is the coverage.
        d.layer_command(&LayerCmd::Select(0), None).unwrap();
        let mut m = Mask::empty(10, 8);
        m.set(4, 4, 255);
        m.set(5, 4, 255);
        d.selection = Selection::new(m, crate::selection::AreaKind::Rect, false);
        let (img, a) = d.copied(Rect {
            x: 4,
            y: 4,
            w: 3,
            h: 1,
        });
        assert_eq!(img.get(0, 0), [200, 30, 30]);
        assert_eq!(a.data, vec![255, 255, 0]);
    }

    /// UX-161: the reduction factor is 1 from half size up and the largest
    /// k with zoom * k <= 1 below it; the box reduction is the exact mean of
    /// each block (partial edge blocks over what is there); thin detail
    /// keeps its average instead of being skipped.
    #[test]
    fn zoomed_out_views_use_a_box_filtered_reduction() {
        for (z, k) in [
            (1.0, 1),
            (0.5, 1),
            (0.49, 2),
            (0.34, 2),
            (0.33, 3),
            (0.25, 4),
            (0.1, 10),
            (0.001, 64),
        ] {
            assert_eq!(mip_factor(z), k, "zoom {z}");
        }
        assert_eq!(mip_factor(0.0), 1);
        assert_eq!(mip_factor(f32::NAN), 1);
        for z in [0.49f32, 0.3, 0.2, 0.07] {
            assert!(z * mip_factor(z) as f32 <= 1.0, "zoom {z}");
            assert!(
                z * (mip_factor(z) as f32 + 1.0) > 1.0 || mip_factor(z) == 64,
                "zoom {z}"
            );
        }
        // A 1-pixel-wide black line on white, 7 wide: 3x3 blocks average it
        // (a sampler that skipped pixels would show it fully black or not at all).
        let mut img = Image::new(7, 4, [255; 3]);
        for y in 0..4 {
            img.set(3, y, [0; 3]);
        }
        let r = reduce_by(&img, 3);
        assert_eq!((r.w, r.h), (3, 2));
        assert_eq!(r.get(0, 0), [255; 3], "no line in the first block");
        assert_eq!(r.get(1, 0), [170; 3], "a third of the block is black");
        assert_eq!(r.get(2, 0), [255; 3]);
        assert_eq!(
            r.get(1, 1),
            [170; 3],
            "the one-row edge block averages what is there"
        );
        assert_eq!(reduce_by(&img, 1).px, img.px);
    }

    /// UX-161: the document's texture is the reduction while zoomed out,
    /// follows a change of factor, and a painted rectangle updates only the
    /// blocks it touches (same result as rebuilding the whole reduction).
    #[test]
    fn the_texture_follows_the_zoom_and_painting_updates_blocks() {
        let ctx = egui::Context::default();
        let mut d = Doc::new(1, "t".into(), None, Image::new(101, 61, [200, 100, 50]));
        d.zoom = 1.0;
        assert_eq!(d.texture(&ctx).size(), [101, 61]);
        d.zoom = 0.25;
        assert_eq!(
            d.texture(&ctx).size(),
            [26, 16],
            "ceil(101/4) by ceil(61/4)"
        );
        d.zoom = 0.3;
        assert_eq!(d.texture(&ctx).size(), [34, 21], "k = 3");
        d.zoom = 0.9;
        assert_eq!(d.texture(&ctx).size(), [101, 61], "back to as is");
        // Painting while zoomed out: the partial update must not panic and
        // keeps the texture's size, including at the picture's far corner.
        d.zoom = 0.25;
        d.texture(&ctx);
        for r in [
            Rect {
                x: 10,
                y: 10,
                w: 3,
                h: 3,
            },
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            Rect {
                x: 98,
                y: 58,
                w: 3,
                h: 3,
            },
            Rect {
                x: 3,
                y: 3,
                w: 9,
                h: 1,
            },
        ] {
            d.img.set(r.x, r.y, [0, 0, 0]);
            d.touch_rect(r);
            assert_eq!(d.texture(&ctx).size(), [26, 16], "{r:?}");
        }
    }

    #[test]
    fn a_picture_beyond_the_gpu_limit_is_reduced_by_whole_numbers() {
        let mut img = Image::new(5000, 1000, [0; 3]);
        for x in 0..5000 {
            for y in 0..1000 {
                img.set(
                    x,
                    y,
                    if x < 2500 {
                        [200, 100, 0]
                    } else {
                        [0, 100, 200]
                    },
                );
            }
        }
        // Fits: borrowed, unchanged.
        assert!(matches!(
            for_texture(&img, 8192),
            std::borrow::Cow::Borrowed(_)
        ));
        // 5000 / 2048 -> reduced by 3: 1667 x 334.
        let r = for_texture(&img, 2048);
        assert_eq!((r.w, r.h), (1667, 334));
        assert!(r.w.max(r.h) <= 2048);
        assert_eq!(r.get(10, 10), [200, 100, 0]);
        assert_eq!(r.get(1600, 10), [0, 100, 200]);
    }
}

#[cfg(test)]
mod undo_budget_tests {
    use super::*;

    /// UX-129: the budget keeps at least a handful of steps of a 24 MP
    /// picture, on the desktop and in the browser alike.
    #[test]
    fn the_undo_budget_holds_a_few_big_steps() {
        let step = 6000 * 4000 * 3;
        let budget = std::hint::black_box(UNDO_BYTES);
        assert!(budget >= 4 * step, "{budget}");
        assert!(budget <= 1 << 30);
    }
}
