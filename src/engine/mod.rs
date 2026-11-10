//! The editing engine without a user interface: open documents, their
//! selections and undo history, and the operation catalog. The MCP server
//! drives it today; the desktop and web UIs are to move onto it.

pub mod blend;
pub mod catalog;
pub mod collage;
pub mod develop;
pub mod fx;
pub mod layers;
pub mod layouts;
pub mod lessons;
pub mod looks;
pub mod macros;
pub mod marketplace;
pub mod on_light;
pub mod reflow;
pub mod samples;
pub mod style_draw;
pub mod styles;
pub mod work;
pub mod workspace;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::core::{Image, Mask, Rect, Rgb};
use crate::selection::{self, Match};

/// Undo steps kept per document (spec/History.agda: Photoshop's 50), and
/// their memory budget: beyond it the oldest steps go first, which only
/// happens with very large images.
const UNDO_STEPS: usize = 50;
#[cfg(not(target_arch = "wasm32"))]
const UNDO_BYTES: usize = 1 << 30;
#[cfg(target_arch = "wasm32")]
const UNDO_BYTES: usize = 384 << 20;

/// How a new selection combines with the current one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combine {
    Replace,
    Add,
    Subtract,
    Intersect,
}

impl Combine {
    pub const ALL: [Combine; 4] = [
        Combine::Replace,
        Combine::Add,
        Combine::Subtract,
        Combine::Intersect,
    ];

    /// The wire name (MCP, and the Agda spec's vocabulary).
    pub fn name(self) -> &'static str {
        match self {
            Combine::Replace => "replace",
            Combine::Add => "add",
            Combine::Subtract => "subtract",
            Combine::Intersect => "intersect",
        }
    }

    pub fn parse(s: &str) -> Option<Combine> {
        Some(match s {
            "replace" => Combine::Replace,
            "add" => Combine::Add,
            "subtract" => Combine::Subtract,
            "intersect" => Combine::Intersect,
            _ => return None,
        })
    }
}

struct Snapshot {
    label: String,
    stack: layers::Stack,
    selection: Option<Mask>,
}

impl Snapshot {
    fn bytes(&self) -> usize {
        self.stack.bytes() + self.selection.as_ref().map_or(0, |m| m.data.len())
    }
}

pub struct Document {
    /// The layers (spec/Layers.agda).
    pub stack: layers::Stack,
    /// Soft selection (0..255 coverage); `None` = whole image.
    pub selection: Option<Mask>,
    pub path: Option<PathBuf>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// Labels of the steps taken, oldest first (what History shows).
    pub history: Vec<String>,
    pub dirty: bool,
    /// UX-151: selections kept under a name (not written to files).
    pub saved_selections: Vec<(String, Mask)>,
}

/// Operations that paint: on a transparent layer they make the pixels
/// they touch opaque (as filling does in Photoshop).
pub fn is_fill(op: &catalog::Operation) -> bool {
    op.group == "fill"
}

impl Document {
    pub fn new(image: Image, path: Option<PathBuf>) -> Self {
        Document {
            stack: layers::Stack::new(image),
            selection: None,
            path,
            undo: Vec::new(),
            redo: Vec::new(),
            history: Vec::new(),
            dirty: false,
            saved_selections: Vec::new(),
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.stack.w, self.stack.h)
    }

    /// The visible result (all layers, over white where transparent).
    pub fn composite(&self) -> Image {
        self.stack.flattened()
    }

    fn snapshot(&self, label: &str) -> Snapshot {
        Snapshot {
            label: label.into(),
            stack: self.stack.clone(),
            selection: self.selection.clone(),
        }
    }

    /// Records a step: the state before it goes on the undo stack, redo
    /// is forgotten, and the oldest step beyond the limit is dropped (with
    /// its History label, which would otherwise outlive it).
    fn record(&mut self, before: Snapshot) {
        self.undo.push(before);
        while self.undo.len() > UNDO_STEPS
            || (self.undo.len() > 1
                && self.undo.iter().map(Snapshot::bytes).sum::<usize>() > UNDO_BYTES)
        {
            self.undo.remove(0);
            if !self.history.is_empty() {
                self.history.remove(0);
            }
        }
        self.redo.clear();
    }

    /// Replaces the active layer's pixels as a history step; an image of
    /// another size replaces the whole document.
    pub fn commit(&mut self, label: &str, image: Image) {
        let before = self.snapshot(label);
        if (image.w, image.h) != self.size() {
            self.stack = layers::Stack::new(image);
            self.selection = None;
        } else if self.stack.set_active_pixels(image.clone()).is_err() {
            return;
        }
        self.record(before);
        self.history.push(label.into());
        self.dirty = true;
    }

    /// Changes the selection as a history step; a change to the same
    /// selection is no step ("nothing happens", spec/Selection.agda).
    pub fn set_selection(&mut self, label: &str, selection: Option<Mask>) {
        if self.selection.as_ref().map(|m| &m.data) == selection.as_ref().map(|m| &m.data) {
            return;
        }
        let before = self.snapshot(label);
        self.record(before);
        self.selection = selection;
        self.history.push(label.into());
    }

    /// Runs a layer command (spec/Layers.agda); returns the History label
    /// when it was a step.
    pub fn layer(&mut self, cmd: &layers::LayerCmd) -> Result<Option<String>, String> {
        let label = cmd.label();
        let before = self.snapshot(&label);
        let (changed, moved) = self.stack.apply_cmd_sel(cmd, self.selection.as_ref())?;
        if !changed || !cmd.is_step() {
            return Ok(None);
        }
        // M-11: the selection covers where the transformed pixels landed.
        if let Some(m) = moved {
            self.selection = (!m.bounds().is_empty()).then_some(m);
        }
        self.record(before);
        self.history.push(label.clone());
        self.dirty = true;
        Ok(Some(label))
    }

    /// F-4: Convert to sRGB, one History step; its label, or `None` when
    /// the picture is sRGB already.
    pub fn convert_to_srgb(&mut self) -> Option<String> {
        self.stack.profile.as_ref()?;
        let label = crate::i18n::n_("Convert to sRGB").to_string();
        let before = self.snapshot(&label);
        self.stack = self.stack.in_srgb().into_owned();
        self.record(before);
        self.history.push(label.clone());
        self.dirty = true;
        Some(label)
    }

    /// Steps that can be redone, next first.
    pub fn undone(&self) -> Vec<String> {
        self.redo.iter().rev().map(|s| s.label.clone()).collect()
    }

    pub fn undo(&mut self) -> Option<String> {
        let s = self.undo.pop()?;
        let cur = self.snapshot(&s.label);
        self.redo.push(cur);
        self.stack = s.stack;
        self.selection = s.selection;
        self.history.pop();
        self.dirty = true;
        Some(s.label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let s = self.redo.pop()?;
        let cur = self.snapshot(&s.label);
        self.undo.push(cur);
        self.stack = s.stack;
        self.selection = s.selection;
        self.history.push(s.label.clone());
        self.dirty = true;
        Some(s.label)
    }

    /// Runs a catalog operation and records it; `images` holds the other
    /// open images it refers to (see `catalog::image_refs`). Pixel
    /// operations work on the active layer; geometry (resize, rotate, crop)
    /// on every layer; operations that combine images flatten first.
    pub fn apply(
        &mut self,
        name: &str,
        params: &Map<String, Value>,
        images: &catalog::Images,
        mix: blend::Mix,
    ) -> Result<String, String> {
        let op = catalog::find(name).ok_or_else(|| {
            let names: Vec<_> = catalog::all().map(|o| o.name).collect();
            format!(
                "unknown operation `{name}`; available: {}",
                names.join(", ")
            )
        })?;
        let label = if params.is_empty() {
            op.title.to_string()
        } else {
            format!("{} {}", op.title, Value::Object(params.clone()))
        };
        let before = self.snapshot(&label);
        match op.reach {
            catalog::Reach::Pixels => {
                if self.stack.active_layer().is_group() {
                    return Err("the active layer is a group: select a layer in it (layer {action: select, index})".into());
                }
                if self.stack.active_locks().pixels() {
                    return Err(layers::PIXELS_LOCKED.into());
                }
                let (w, h) = self.size();
                let clear = catalog::clearing(op, params, self.selection.as_ref(), w, h)?;
                if clear.is_some() && !self.stack.can_clear() {
                    return Err(catalog::NO_TRANSPARENT_INTERIOR.into());
                }
                // Merge to HDR makes the layer 32-bit first: its result is light.
                if op.name == "merge_to_hdr"
                    && self.stack.active_layer().is_pixels()
                    && self.stack.active_layer().light().is_none()
                {
                    on_light::check_shots(op, params, images, (w, h))?;
                    self.stack.set_bits(crate::depth::Bits::B32);
                }
                let below = self.stack.pixel_layer_below();
                let img = self.stack.active_pixels().ok_or_else(|| {
                    let pick = match below {
                        Some(k) => format!(
                            "to change the picture, first select the pixel layer below it with layer {{action: select, index: {k}}}"
                        ),
                        None => "select a pixel layer".to_string(),
                    };
                    format!(
                        "the active layer is an adjustment layer: {pick}; or change the adjustment with layer {{action: set_adjustment, parameters: {{...}}}}"
                    )
                })?;
                let fill = is_fill(op);
                // The operation on a picture: filters must not mix in the
                // color under transparent pixels, and the result is blended
                // onto the picture as the panel's Blend says. The picture as
                // it was is copied only when it is needed (for a fill, and
                // to put the hidden colors back): a 24 MP picture is 72 MB a
                // copy.
                let process = |src: &Image| -> Result<(Image, Option<Image>), String> {
                    let bled = self
                        .stack
                        .active_alpha()
                        .filter(|_| !fill)
                        .and_then(|a| layers::bleed_hidden(src, a));
                    let before_px =
                        (fill || bled.is_some() || !mix.is_plain()).then(|| src.clone());
                    let mut out = catalog::run(
                        op,
                        params,
                        bled.as_ref().unwrap_or(src),
                        self.selection.as_ref(),
                        images,
                    )?;
                    if let (Some(_), Some(a), Some(orig)) =
                        (&bled, self.stack.active_alpha(), &before_px)
                    {
                        layers::restore_hidden(&mut out, orig, a);
                    }
                    if let Some(orig) = before_px.as_ref().filter(|_| !mix.is_plain()) {
                        out = mix.apply(orig, out);
                    }
                    Ok((out, before_px))
                };
                // L-111: a 16-bit layer's operation runs on its picture and
                // on the picture one level toward each fraction, and the two
                // results are taken together, so the fractions go through.
                let deep_out = match self.stack.active_layer().fractions().filter(|_| !fill) {
                    Some(d) => {
                        let (at, _) = process(img)?;
                        let (near, _) = process(&crate::depth::neighbor(img))?;
                        Some(d.merge(&at, &near))
                    }
                    None => None,
                };
                // L-122: an operation that knows light, on a float layer.
                let light_out = match self.stack.active_layer().light() {
                    Some(light) if !fill && mix.is_plain() => {
                        on_light::run(op, params, img, light, self.selection.as_ref(), images)
                            .transpose()?
                    }
                    _ => None,
                };
                if let Some((out, light)) = light_out {
                    self.stack.set_active_light(out, light)?;
                } else if let Some((out, deep)) = deep_out {
                    self.stack.set_active_pixels_deep(out, deep)?;
                } else {
                    let (out, before_px) = process(img)?;
                    if fill {
                        self.stack.set_active_pixels(out.clone())?;
                        let (w, h) = self.size();
                        let cover = catalog::fill_cover(op, params, self.selection.as_ref(), w, h);
                        if let Some(orig) = &before_px {
                            self.stack.paint_alpha(orig, &out, &cover, (0, 0));
                        }
                    } else {
                        self.stack.set_active_pixels(out)?;
                    }
                }
                if let Some(c) = &clear {
                    self.stack.clear_active(Some(c))?;
                }
            }
            catalog::Reach::Geometry
                if catalog::image_refs(op, params).is_empty() && !catalog::replaces_picture(op) =>
            {
                self.stack.transform(op, params, self.selection.as_ref())?;
                if self
                    .selection
                    .as_ref()
                    .is_some_and(|m| (m.w, m.h) != self.size())
                {
                    self.selection = None;
                }
            }
            catalog::Reach::Geometry => {
                let out = catalog::run(
                    op,
                    params,
                    &self.stack.flattened(),
                    self.selection.as_ref(),
                    images,
                )?;
                self.stack = layers::Stack::new(out);
                self.selection = None;
            }
        }
        // L-3: a command that changes nothing is no history step.
        if self.stack == before.stack {
            return Ok(label);
        }
        self.record(before);
        self.history.push(label.clone());
        self.dirty = true;
        Ok(label)
    }

    /// Builds a selection shape and combines it with the current one
    /// (spec/Selection.agda).
    pub fn select(&mut self, shape: Mask, combine: Combine, feather: usize, label: &str) {
        let new = workspace::combine(self.selection.clone(), shape, combine, feather);
        self.set_selection(label, new);
    }

    pub fn select_rect(&self, r: Rect) -> Mask {
        let (w, h) = self.size();
        workspace::rect_mask(w, h, r)
    }

    pub fn select_ellipse(&self, r: Rect) -> Mask {
        let (w, h) = self.size();
        workspace::ellipse_mask(w, h, r)
    }

    pub fn select_polygon(&self, pts: &[(i32, i32)]) -> Mask {
        let (w, h) = self.size();
        selection::rasterize_polygon(w, h, pts)
    }

    /// Similar colors of the active layer (Photoshop's default: the
    /// current layer only), or of the result on an adjustment layer.
    pub fn select_color(&self, seed: (usize, usize), tolerance: i32, contiguous: bool) -> Mask {
        let img = self
            .stack
            .active_pixels()
            .cloned()
            .unwrap_or_else(|| self.composite());
        selection::magic_wand(&img, seed, tolerance.max(1), Match::Rgb, contiguous)
    }

    pub fn invert_selection(&mut self) {
        let inv = workspace::invert(self.selection.clone());
        self.set_selection("Invert selection", inv);
    }
}

/// UX-148: Select › Modify, as Photoshop has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modify {
    /// Every pixel within the amount of the selection.
    Expand,
    /// Only the pixels farther than the amount from anything unselected.
    Contract,
    /// A pixel is selected when more than half of those within the amount
    /// were (jaggies rounded, lone pixels gone, small holes filled).
    Smooth,
    /// The band of that width centered on the selection's edge.
    Border,
}

impl Modify {
    pub const ALL: [Modify; 4] = [
        Modify::Expand,
        Modify::Contract,
        Modify::Smooth,
        Modify::Border,
    ];

    pub fn parse(s: &str) -> Option<Modify> {
        Some(match s {
            "expand" => Modify::Expand,
            "contract" => Modify::Contract,
            "smooth" => Modify::Smooth,
            "border" => Modify::Border,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Modify::Expand => crate::i18n::n_("Expand"),
            Modify::Contract => crate::i18n::n_("Contract"),
            Modify::Smooth => crate::i18n::n_("Smooth"),
            Modify::Border => crate::i18n::n_("Border"),
        }
    }

    /// The History label.
    pub fn label(self, amount: usize) -> String {
        use crate::i18n::en_args;
        let a: &[(&str, &dyn std::fmt::Display)] = &[("amount", &amount)];
        match self {
            Modify::Expand => en_args("Expand selection by {amount} px", a),
            Modify::Contract => en_args("Contract selection by {amount} px", a),
            Modify::Smooth => en_args("Smooth selection by {amount} px", a),
            Modify::Border => en_args("Border selection by {amount} px", a),
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Modify::Expand => {
                crate::i18n::n_("Grows the selection by this many pixels in every direction")
            }
            Modify::Contract => {
                crate::i18n::n_("Shrinks the selection by this many pixels from its edge")
            }
            Modify::Smooth => {
                crate::i18n::n_("Rounds the selection's jaggies: lone pixels go, small holes fill")
            }
            Modify::Border => {
                crate::i18n::n_("Selects a band this wide along the selection's edge")
            }
        }
    }
}

/// Squared Euclidean distance from every pixel to the nearest pixel that
/// is `true` (a large number where there is none): the exact transform
/// by lower envelopes of parabolas, a pass down the columns and one along
/// the rows, linear in the number of pixels.
fn distance_sq(inside: &[bool], w: usize, h: usize, ring: bool) -> Vec<f64> {
    // A one-pixel ring around the picture; `ring` says whether it counts as
    // a source (true for "unselected": the picture's edge is an edge, so
    // Select All then Contract gives an inset rectangle, as in Photoshop).
    let (pw, ph) = (w + 2, h + 2);
    let mut padded = vec![ring; pw * ph];
    for y in 0..h {
        padded[(y + 1) * pw + 1..(y + 1) * pw + 1 + w].copy_from_slice(&inside[y * w..(y + 1) * w]);
    }
    let d = distance_sq_raw(&padded, pw, ph);
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        out[y * w..(y + 1) * w].copy_from_slice(&d[(y + 1) * pw + 1..(y + 1) * pw + 1 + w]);
    }
    out
}

fn distance_sq_raw(inside: &[bool], w: usize, h: usize) -> Vec<f64> {
    const FAR: f64 = 1e15;
    let mut d: Vec<f64> = inside.iter().map(|&b| if b { 0.0 } else { FAR }).collect();
    let n = w.max(h);
    let (mut f, mut out, mut v, mut z) = (
        vec![0.0; n],
        vec![0.0; n],
        vec![0usize; n],
        vec![0.0; n + 1],
    );
    let transform = |f: &[f64], out: &mut [f64], v: &mut [usize], z: &mut [f64]| {
        let n = f.len();
        let mut k = 0usize;
        v[0] = 0;
        z[0] = f64::NEG_INFINITY;
        z[1] = f64::INFINITY;
        let sect = |q: usize, p: usize| {
            ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64))
        };
        for q in 1..n {
            let mut s = sect(q, v[k]);
            while k > 0 && s <= z[k] {
                k -= 1;
                s = sect(q, v[k]);
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
        }
        k = 0;
        for (q, o) in out.iter_mut().enumerate() {
            while z[k + 1] < q as f64 {
                k += 1;
            }
            let p = v[k];
            *o = (q as f64 - p as f64).powi(2) + f[p];
        }
    };
    for x in 0..w {
        for y in 0..h {
            f[y] = d[y * w + x];
        }
        transform(&f[..h], &mut out[..h], &mut v[..h], &mut z[..h + 1]);
        for y in 0..h {
            d[y * w + x] = out[y];
        }
    }
    for y in 0..h {
        let row = &mut d[y * w..(y + 1) * w];
        f[..w].copy_from_slice(row);
        transform(&f[..w], &mut out[..w], &mut v[..w], &mut z[..w + 1]);
        row.copy_from_slice(&out[..w]);
    }
    d
}

/// UX-148: the selection modified, as a hard mask (the soft edge, if any,
/// is decided first at half coverage). `amount` is in pixels; distances
/// are Euclidean, so a circle stays a circle.
pub fn modify_mask(m: &Mask, how: Modify, amount: usize) -> Mask {
    let (w, h) = (m.w, m.h);
    let inside: Vec<bool> = m.data.iter().map(|&v| v >= 128).collect();
    let r = amount as f64;
    let data: Vec<u8> = match how {
        Modify::Expand => {
            let d = distance_sq(&inside, w, h, false);
            d.iter()
                .map(|&d| if d <= r * r { 255 } else { 0 })
                .collect()
        }
        Modify::Contract => {
            let outside: Vec<bool> = inside.iter().map(|b| !b).collect();
            let d = distance_sq(&outside, w, h, true);
            inside
                .iter()
                .zip(&d)
                .map(|(&i, &d)| if i && d > r * r { 255 } else { 0 })
                .collect()
        }
        Modify::Border => {
            // The band: the inner half (rounded up) from the inside, the
            // outer half from the outside, measured to the other side.
            let outside: Vec<bool> = inside.iter().map(|b| !b).collect();
            let to_out = distance_sq(&outside, w, h, true);
            let to_in = distance_sq(&inside, w, h, false);
            let (inner, outer) = (amount.div_ceil(2) as f64, (amount / 2) as f64);
            inside
                .iter()
                .zip(to_out.iter().zip(&to_in))
                .map(|(&i, (&o, &n))| {
                    let band = if i {
                        o <= inner * inner
                    } else {
                        n <= outer * outer
                    };
                    if band { 255 } else { 0 }
                })
                .collect()
        }
        Modify::Smooth => {
            // Box counts by running sums (as feather_mask), then a majority.
            let rad = amount;
            let mut a: Vec<u32> = inside.iter().map(|&b| b as u32).collect();
            let mut total = vec![1u32; w * h];
            for pass in 0..2 {
                let mut b = vec![0u32; w * h];
                let mut t = vec![0u32; w * h];
                if pass == 0 {
                    let mut prefix = vec![0u32; w + 1];
                    for y in 0..h {
                        for x in 0..w {
                            prefix[x + 1] = prefix[x] + a[y * w + x];
                        }
                        for x in 0..w {
                            let (x0, x1) = (x.saturating_sub(rad), (x + rad).min(w - 1));
                            b[y * w + x] = prefix[x1 + 1] - prefix[x0];
                            t[y * w + x] = (x1 - x0 + 1) as u32;
                        }
                    }
                } else {
                    let mut prefix = vec![0u32; h + 1];
                    let mut tprefix = vec![0u32; h + 1];
                    for x in 0..w {
                        for y in 0..h {
                            prefix[y + 1] = prefix[y] + a[y * w + x];
                            tprefix[y + 1] = tprefix[y] + total[y * w + x];
                        }
                        for y in 0..h {
                            let (y0, y1) = (y.saturating_sub(rad), (y + rad).min(h - 1));
                            b[y * w + x] = prefix[y1 + 1] - prefix[y0];
                            t[y * w + x] = tprefix[y1 + 1] - tprefix[y0];
                        }
                    }
                }
                a = b;
                total = t;
            }
            a.iter()
                .zip(&total)
                .map(|(&n, &t)| if 2 * n > t { 255 } else { 0 })
                .collect()
        }
    };
    Mask { w, h, data }
}

/// Softens a mask's edges by `r` pixels (two box blurs).
pub fn feather_mask(m: &Mask, r: usize) -> Mask {
    let (w, h) = (m.w, m.h);
    let mut a: Vec<u32> = m.data.iter().map(|&v| v as u32).collect();
    let r = r.min(w.max(h));
    let rad = r.div_ceil(2).max(1);
    for _ in 0..2 {
        // Horizontal then vertical box means with edge clamping, by running
        // sums: the time does not grow with the radius.
        let mut b = vec![0u32; a.len()];
        let mut prefix = vec![0u32; w + 1];
        for y in 0..h {
            let row = &a[y * w..(y + 1) * w];
            for x in 0..w {
                prefix[x + 1] = prefix[x] + row[x];
            }
            for x in 0..w {
                let (x0, x1) = (x.saturating_sub(rad), (x + rad).min(w - 1));
                b[y * w + x] = (prefix[x1 + 1] - prefix[x0]) / (x1 - x0 + 1) as u32;
            }
        }
        // Column sums of the rows inside the window, moved down a row at a time.
        let mut col = vec![0u32; w];
        let (mut lo, mut hi) = (0usize, 0usize); // rows lo..hi are in the sums
        for y in 0..h {
            let (y0, y1) = (y.saturating_sub(rad), (y + rad).min(h - 1));
            while hi <= y1 {
                for x in 0..w {
                    col[x] += b[hi * w + x];
                }
                hi += 1;
            }
            while lo < y0 {
                for x in 0..w {
                    col[x] -= b[lo * w + x];
                }
                lo += 1;
            }
            let n = (y1 - y0 + 1) as u32;
            for x in 0..w {
                a[y * w + x] = col[x] / n;
            }
        }
    }
    Mask {
        w,
        h,
        data: a.into_iter().map(|v| v.min(255) as u8).collect(),
    }
}

/// An area-averaged copy no larger than `max_side` (for previews).
pub fn thumbnail(img: &Image, max_side: usize) -> Image {
    let max_side = max_side.max(16);
    let k = img.w.max(img.h).div_ceil(max_side).max(1);
    if k == 1 {
        return img.clone();
    }
    let (w, h) = (img.w.div_ceil(k), img.h.div_ceil(k));
    let mut out = Image::new(w, h, [0, 0, 0]);
    for ty in 0..h {
        for tx in 0..w {
            let mut s = [0u32; 3];
            let mut n = 0;
            for y in ty * k..((ty + 1) * k).min(img.h) {
                for x in tx * k..((tx + 1) * k).min(img.w) {
                    let p = img.get(x, y);
                    for c in 0..3 {
                        s[c] += p[c] as u32;
                    }
                    n += 1;
                }
            }
            out.set(
                tx,
                ty,
                [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8],
            );
        }
    }
    out
}

/// Dims what is outside the selection and draws its edge, so an agent can
/// see what it selected.
pub fn show_selection(img: &Image, m: &Mask) -> Image {
    let mut out = img.clone();
    for i in 0..out.px.len() {
        let v = m.data[i] as u32;
        let p = out.px[i];
        // Unselected: darken to 35% and tint blue.
        let k = 90 + 165 * v / 255;
        out.px[i] = [
            (p[0] as u32 * k / 255) as u8,
            (p[1] as u32 * k / 255) as u8,
            ((p[2] as u32 * k + 60 * (255 - v)) / 255).min(255) as u8,
        ];
    }
    let edge = selection::outline(&Mask {
        w: m.w,
        h: m.h,
        data: m
            .data
            .iter()
            .map(|&v| if v >= 128 { 255 } else { 0 })
            .collect(),
    });
    for (i, &e) in edge.data.iter().enumerate() {
        if e != 0 {
            out.px[i] = [255, 220, 0];
        }
    }
    out
}

/// Facts about an image an agent needs to judge it without looking.
pub fn stats(img: &Image, m: Option<&Mask>) -> Value {
    let mut hist = [0u64; 256];
    let mut sum = [0u64; 3];
    let mut n = 0u64;
    for (i, p) in img.px.iter().enumerate() {
        if m.is_some_and(|m| m.data[i] < 128) {
            continue;
        }
        let l = (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
        hist[l as usize] += 1;
        for c in 0..3 {
            sum[c] += p[c] as u64;
        }
        n += 1;
    }
    let n = n.max(1);
    let pct = |q: f64| {
        let target = (q * n as f64) as u64;
        let mut acc = 0;
        for (v, &c) in hist.iter().enumerate() {
            acc += c;
            if acc > target {
                return v;
            }
        }
        255
    };
    let mean = [sum[0] / n, sum[1] / n, sum[2] / n];
    serde_json::json!({
        "pixels": n,
        "mean_rgb": mean,
        "mean_color": catalog::to_hex([mean[0] as u8, mean[1] as u8, mean[2] as u8]),
        "luminance_percentiles": {"p1": pct(0.01), "p10": pct(0.10), "p50": pct(0.50), "p90": pct(0.90), "p99": pct(0.99)},
        "clipped_shadows_pct": (hist[0] * 1000 / n) as f64 / 10.0,
        "clipped_highlights_pct": (hist[255] * 1000 / n) as f64 / 10.0,
    })
}

/// Several open documents, addressed by id; the last opened is current.
#[derive(Default)]
pub struct Session {
    docs: BTreeMap<String, Document>,
    pub current: Option<String>,
    next: usize,
}

impl Session {
    /// Puts `doc` in under the id `id` and makes it current.
    pub fn insert(&mut self, id: String, doc: Document) {
        self.docs.insert(id.clone(), doc);
        self.current = Some(id);
    }

    pub fn add(&mut self, doc: Document) -> String {
        self.next += 1;
        let name = doc
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let id = workspace::make_id(&name, self.next as u64);
        self.docs.insert(id.clone(), doc);
        self.current = Some(id.clone());
        id
    }

    pub fn get(&mut self, id: Option<&str>) -> Result<(String, &mut Document), String> {
        let id = match id {
            Some(i) => i.to_string(),
            None => self
                .current
                .clone()
                .ok_or("no image is open; use open_image or new_image first")?,
        };
        if !self.docs.contains_key(&id) {
            let open: Vec<_> = self.docs.keys().cloned().collect();
            return Err(format!("no open image `{id}`; open: {}", open.join(", ")));
        }
        let d = self.docs.get_mut(&id).expect("checked above");
        Ok((id, d))
    }

    pub fn close(&mut self, id: &str) -> bool {
        let gone = self.docs.remove(id).is_some();
        if self.current.as_deref() == Some(id) {
            self.current = self.docs.keys().next_back().cloned();
        }
        gone
    }

    /// An open image by id, for operations that combine images.
    pub fn image(&self, id: &str) -> Option<Image> {
        self.docs.get(id).map(|d| d.composite())
    }

    pub fn list(&self) -> Vec<(String, &Document)> {
        self.docs.iter().map(|(k, v)| (k.clone(), v)).collect()
    }
}

pub fn pixel(img: &Image, x: usize, y: usize) -> Option<Rgb> {
    (x < img.w && y < img.h).then(|| img.get(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_round_trip() {
        let mut d = Document::new(Image::new(4, 4, [10, 10, 10]), None);
        let p = serde_json::json!({"color": "#ff0000"});
        d.apply(
            "fill",
            p.as_object().unwrap(),
            &catalog::Images::new(),
            Default::default(),
        )
        .unwrap();
        assert_eq!(d.composite().get(0, 0), [255, 0, 0]);
        d.undo().unwrap();
        assert_eq!(d.composite().get(0, 0), [10, 10, 10]);
        d.redo().unwrap();
        assert_eq!(d.composite().get(0, 0), [255, 0, 0]);
        assert_eq!(d.history.len(), 1);
    }

    #[test]
    /// spec/Selection.agda: subtract-from-whole; it is still a history step.
    fn subtract_from_nothing_does_nothing() {
        let mut d = Document::new(Image::new(10, 10, [0, 0, 0]), None);
        let r = d.select_rect(Rect {
            x: 0,
            y: 0,
            w: 5,
            h: 10,
        });
        d.select(r, Combine::Subtract, 0, "Subtract");
        assert!(d.selection.is_none());
    }

    #[test]
    fn thumbnail_fits() {
        let t = thumbnail(&Image::new(1000, 300, [1, 2, 3]), 256);
        assert!(t.w <= 256 && t.h <= 256);
        assert_eq!(t.get(0, 0), [1, 2, 3]);
    }

    /// Feathering by running sums gives exactly what summing every window
    /// gave (the slow form is kept here as the reference), at any radius.
    #[test]
    fn feather_by_running_sums_equals_summing_each_window() {
        let slow = |m: &Mask, r: usize| {
            let (w, h) = (m.w, m.h);
            let mut a: Vec<u32> = m.data.iter().map(|&v| v as u32).collect();
            let rad = r.min(w.max(h)).div_ceil(2).max(1);
            for _ in 0..2 {
                let mut b = vec![0u32; a.len()];
                for y in 0..h {
                    for x in 0..w {
                        let (x0, x1) = (x.saturating_sub(rad), (x + rad).min(w - 1));
                        let s: u32 = (x0..=x1).map(|i| a[y * w + i]).sum();
                        b[y * w + x] = s / (x1 - x0 + 1) as u32;
                    }
                }
                for y in 0..h {
                    for x in 0..w {
                        let (y0, y1) = (y.saturating_sub(rad), (y + rad).min(h - 1));
                        let s: u32 = (y0..=y1).map(|i| b[i * w + x]).sum();
                        a[y * w + x] = s / (y1 - y0 + 1) as u32;
                    }
                }
            }
            a.into_iter().map(|v| v.min(255) as u8).collect::<Vec<u8>>()
        };
        let mut seed = 99u32;
        for (w, h) in [(1, 1), (7, 5), (40, 33), (3, 60)] {
            let data = (0..w * h)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    if seed >> 30 == 0 {
                        255
                    } else {
                        (seed >> 24) as u8
                    }
                })
                .collect();
            let m = Mask { w, h, data };
            for r in [0, 1, 2, 5, 17, 100] {
                assert_eq!(feather_mask(&m, r).data, slow(&m, r), "{w}x{h} r{r}");
            }
        }
    }

    #[test]
    fn feather_softens_edges() {
        let mut m = Mask::empty(20, 1);
        for v in &mut m.data[10..] {
            *v = 255;
        }
        let f = feather_mask(&m, 4);
        assert!(f.data[10] > 0 && f.data[10] < 255);
        assert_eq!(f.data[0], 0);
    }
}

#[cfg(test)]
mod modify_tests {
    use super::*;

    fn square(w: usize, h: usize, x0: usize, y0: usize, side: usize) -> Mask {
        let mut m = Mask {
            w,
            h,
            data: vec![0; w * h],
        };
        for y in y0..y0 + side {
            for x in x0..x0 + side {
                m.data[y * w + x] = 255;
            }
        }
        m
    }

    fn count(m: &Mask) -> usize {
        m.data.iter().filter(|&&v| v == 255).count()
    }

    /// The squared distance transform agrees with the obvious search.
    #[test]
    fn distance_transform_is_exact() {
        let (w, h) = (23, 17);
        let mut inside = vec![false; w * h];
        for &(x, y) in &[(3, 4), (20, 2), (11, 15), (0, 0), (22, 16)] {
            inside[y * w + x] = true;
        }
        let d = distance_sq(&inside, w, h, false);
        for y in 0..h {
            for x in 0..w {
                let want = (0..w * h)
                    .filter(|&i| inside[i])
                    .map(|i| {
                        let (px, py) = ((i % w) as f64, (i / w) as f64);
                        (px - x as f64).powi(2) + (py - y as f64).powi(2)
                    })
                    .fold(f64::INFINITY, f64::min);
                assert_eq!(d[y * w + x], want, "({x}, {y})");
            }
        }
        let none = distance_sq(&[false; 6], 3, 2, false);
        assert!(none.iter().all(|&d| d > 1e12));
        let ring = distance_sq(&[false; 6], 3, 2, true);
        assert_eq!(ring, vec![1.0; 6], "every pixel is 1 from the ring");
    }

    /// UX-148: Expand grows by the amount in every direction (round
    /// corners), Contract shrinks from the edge but not from the canvas
    /// border, Border is a band of the width, Smooth drops lone pixels and
    /// fills small holes; empty results are empty.
    #[test]
    fn modify_expands_contracts_borders_and_smooths() {
        let m = square(40, 40, 10, 10, 10); // 10..20
        let e = modify_mask(&m, Modify::Expand, 3);
        assert_eq!(e.data[10 * 40 + 7], 255, "3 to the left of the edge");
        assert_eq!(e.data[10 * 40 + 6], 0, "4 is out");
        assert_eq!(
            e.data[7 * 40 + 7],
            0,
            "the corner is round: (3, 3) is 4.2 away"
        );
        assert_eq!(e.data[8 * 40 + 8], 255, "(2, 2) is 2.8 away");
        assert!(count(&e) > 100 && count(&e) < 16 * 16);
        let c = modify_mask(&m, Modify::Contract, 2);
        assert_eq!(count(&c), 6 * 6, "two pixels off each side");
        assert_eq!(c.data[12 * 40 + 12], 255);
        assert_eq!(c.data[11 * 40 + 12], 0);
        assert_eq!(count(&modify_mask(&m, Modify::Contract, 5)), 0, "gone");
        // Contract then expand stays inside the square and reaches its
        // sides again (only the corners are rounded off, as in Photoshop).
        let back = modify_mask(&modify_mask(&m, Modify::Contract, 3), Modify::Expand, 3);
        assert!(
            back.data
                .iter()
                .zip(&m.data)
                .all(|(b, o)| *b == 0 || *o == 255)
        );
        assert_eq!(back.data[10 * 40 + 15], 255, "the top side's middle");
        assert_eq!(back.data[10 * 40 + 10], 0, "the corner is rounded");
        // The picture's edge counts as an edge: Select All then Contract
        // is an inset rectangle (Photoshop's frame recipe).
        let edge = square(20, 20, 0, 0, 10);
        let ce = modify_mask(&edge, Modify::Contract, 2);
        assert_eq!(ce.data[0], 0, "the canvas corner shrinks too");
        assert_eq!(ce.data[2 * 20 + 2], 255);
        assert_eq!(count(&ce), 6 * 6);
        let all = Mask::full(30, 20);
        let inset = modify_mask(&all, Modify::Contract, 4);
        assert_eq!(
            inset.bounds(),
            Rect {
                x: 4,
                y: 4,
                w: 22,
                h: 12
            }
        );
        assert_eq!(count(&inset), 22 * 12);
        let frame = modify_mask(&all, Modify::Border, 4);
        assert_eq!(
            count(&frame),
            30 * 20 - 26 * 16,
            "a 2-px band inside the edge"
        );
        // Border: a band of 4, two in and two out, along the square's edge.
        let b = modify_mask(&m, Modify::Border, 4);
        assert_eq!(b.data[15 * 40 + 8], 255, "2 outside");
        assert_eq!(b.data[15 * 40 + 7], 0, "3 outside");
        assert_eq!(b.data[15 * 40 + 11], 255, "2 inside");
        assert_eq!(b.data[15 * 40 + 12], 0, "3 inside");
        assert_eq!(b.data[15 * 40 + 15], 0, "the middle is not in the band");
        let b1 = modify_mask(&m, Modify::Border, 1);
        assert_eq!(
            b1.data[15 * 40 + 10],
            255,
            "a 1-pixel border is the inner edge"
        );
        assert_eq!(b1.data[15 * 40 + 9], 0);
        // Smooth: a lone pixel goes, a one-pixel hole fills, the square stays.
        let mut noisy = m.clone();
        noisy.data[30 * 40 + 30] = 255;
        noisy.data[15 * 40 + 15] = 0;
        let s = modify_mask(&noisy, Modify::Smooth, 2);
        assert_eq!(s.data[30 * 40 + 30], 0);
        assert_eq!(s.data[15 * 40 + 15], 255);
        assert_eq!(
            s.data[10 * 40 + 10],
            0,
            "a corner of the square is rounded off"
        );
        assert_eq!(s.data[10 * 40 + 15], 255, "the edge's middle stays");
        assert_eq!(s.data[9 * 40 + 15], 0);
        // A soft edge is decided at half coverage first.
        let mut soft = m.clone();
        soft.data[10 * 40 + 9] = 127;
        soft.data[10 * 40 + 10] = 128;
        assert_eq!(modify_mask(&soft, Modify::Expand, 0).data, m.data);
        // Through the workspace: nothing left, or no selection, is None.
        assert!(workspace::modify(Some(m.clone()), Modify::Contract, 5).is_none());
        assert!(workspace::modify(None, Modify::Expand, 5).is_none());
        assert_eq!(
            workspace::modify(Some(m.clone()), Modify::Expand, 1).map(|r| count(&r)),
            Some(10 * 10 + 4 * 10)
        );
        assert_eq!(Modify::parse("smooth"), Some(Modify::Smooth));
        assert_eq!(Modify::Border.label(8), "Border selection by 8 px");
    }
}

#[cfg(test)]
mod deep_tests {
    use super::*;
    use crate::depth::{Deep, Rgb16};
    use layers::Content;
    use serde_json::json;

    /// A document whose only layer holds `v` at 16 bits.
    fn deep_doc(w: usize, h: usize, v: &[Rgb16]) -> Document {
        let (img, deep) = Deep::from_u16(w, h, v);
        let mut doc = Document::new(img, None);
        doc.stack.layers[0].deep = Some(deep);
        doc
    }

    fn samples(doc: &Document) -> Vec<Rgb16> {
        let l = &doc.stack.layers[doc.stack.active];
        let Content::Pixels { img, .. } = &l.content else {
            panic!("pixels")
        };
        l.fractions().expect("a 16-bit layer").to_u16(img)
    }

    /// Every 16-bit step of a ramp between levels 60 and 100.
    fn ramp(n: usize) -> Vec<Rgb16> {
        (0..n)
            .map(|i| {
                let v = (60.0 * 257.0 + (40.0 * 257.0) * i as f64 / (n - 1) as f64) as u16;
                [v; 3]
            })
            .collect()
    }

    fn levels(black: i64, white: i64) -> Map<String, Value> {
        json!({"in_black": black, "in_white": white})
            .as_object()
            .unwrap()
            .clone()
    }

    /// L-111: a strong stretch of a smooth 16-bit ramp has no bands; the
    /// same stretch of its 8-bit copy has one band a level.
    #[test]
    fn a_strong_stretch_of_a_16_bit_ramp_has_no_bands() {
        let n = 4096;
        let mut doc = deep_doc(n, 1, &ramp(n));
        let mut eight = Document::new(doc.composite(), None);
        let none = catalog::Images::new();
        doc.apply("levels", &levels(60, 100), &none, blend::Mix::default())
            .unwrap();
        eight
            .apply("levels", &levels(60, 100), &none, blend::Mix::default())
            .unwrap();
        let out = samples(&doc);
        let mut distinct: Vec<u16> = out.iter().map(|p| p[0]).collect();
        distinct.dedup();
        let mut bands: Vec<u8> = eight.composite().px.iter().map(|p| p[0]).collect();
        bands.dedup();
        assert!(bands.len() <= 41, "{}", bands.len());
        assert!(distinct.len() > 2000, "{} steps", distinct.len());
        // Monotone, and within a level of the exact curve.
        for (i, w) in out.windows(2).enumerate() {
            assert!(w[0][0] <= w[1][0], "step {i}");
        }
        for (i, p) in out.iter().enumerate() {
            let x = ramp(n)[i][0] as f64 / 257.0;
            let want = ((x - 60.0) / 40.0 * 255.0).clamp(0.0, 255.0) * 257.0;
            assert!(
                (p[0] as f64 - want).abs() <= 257.0,
                "{i}: {} vs {want}",
                p[0]
            );
        }
        // The layer's 8-bit picture is the 16-bit samples cut down to
        // levels; the visible result is them rounded.
        let Content::Pixels { img, .. } = &doc.stack.layers[0].content else {
            panic!("pixels")
        };
        for ((px, s), shown) in img.px.iter().zip(&out).zip(&doc.composite().px) {
            assert_eq!(px[0] as u32, s[0] as u32 / 257);
            assert_eq!(shown[0] as u32, (s[0] as u32 * 255 + 32767) / 65535);
        }
    }

    /// L-111: Undo and Redo give the fractions back.
    #[test]
    fn undo_and_redo_restore_the_fractions() {
        let n = 512;
        let mut doc = deep_doc(n, 1, &ramp(n));
        let before = samples(&doc);
        let none = catalog::Images::new();
        doc.apply("levels", &levels(60, 100), &none, blend::Mix::default())
            .unwrap();
        let after = samples(&doc);
        assert_ne!(before, after);
        doc.undo();
        assert_eq!(samples(&doc), before);
        doc.redo();
        assert_eq!(samples(&doc), after);
    }

    /// L-111: an operation through a selection leaves the other samples
    /// exactly as they were.
    #[test]
    fn a_selection_leaves_the_other_samples_alone() {
        let n = 400;
        let mut doc = deep_doc(n, 1, &ramp(n));
        let before = samples(&doc);
        let mut sel = Mask::empty(n, 1);
        for v in &mut sel.data[200..] {
            *v = 255;
        }
        doc.selection = Some(sel);
        doc.apply(
            "levels",
            &levels(60, 100),
            &catalog::Images::new(),
            blend::Mix::default(),
        )
        .unwrap();
        let after = samples(&doc);
        assert_eq!(after[..200], before[..200]);
        assert_ne!(after[200..], before[200..]);
    }

    /// L-111: an 8-bit edit keeps the fractions of the pixels it did not
    /// touch.
    #[test]
    fn an_8_bit_edit_keeps_the_untouched_fractions() {
        let n = 64;
        let mut doc = deep_doc(n, 1, &ramp(n));
        let before = samples(&doc);
        let Content::Pixels { img, .. } = &doc.stack.layers[0].content else {
            panic!("pixels")
        };
        let mut img = img.clone();
        img.px[10] = [7, 8, 9];
        doc.commit("Paint", img);
        let after = samples(&doc);
        assert_eq!(after[10], [7 * 257, 8 * 257, 9 * 257]);
        for i in (0..n).filter(|&i| i != 10) {
            assert_eq!(after[i], before[i], "{i}");
        }
    }

    /// L-114: Image › Mode makes every pixel layer 16-bit (exact) or 8-bit;
    /// a step iff a layer changes; Undo restores.
    #[test]
    fn mode_sets_the_bits_of_every_pixel_layer() {
        let mut doc = Document::new(Image::new(8, 8, [10, 200, 30]), None);
        doc.layer(&layers::LayerCmd::New).unwrap();
        assert_eq!(doc.stack.deep_mode(), Some(false));
        assert_eq!(
            doc.layer(&layers::LayerCmd::SetBits(crate::depth::Bits::B8))
                .unwrap(),
            None
        );
        let label = doc
            .layer(&layers::LayerCmd::SetBits(crate::depth::Bits::B16))
            .unwrap();
        assert_eq!(label.as_deref(), Some("16 Bits/Channel"));
        assert_eq!(doc.stack.deep_mode(), Some(true));
        assert!(doc.stack.layers.iter().all(|l| l.is_deep()));
        // Exactly the same samples.
        assert_eq!(
            samples_of(&doc.stack, 0)[0],
            [10 * 257, 200 * 257, 30 * 257]
        );
        assert_eq!(
            doc.layer(&layers::LayerCmd::SetBits(crate::depth::Bits::B16))
                .unwrap(),
            None
        );
        doc.layer(&layers::LayerCmd::SetBits(crate::depth::Bits::B8))
            .unwrap();
        assert_eq!(doc.stack.deep_mode(), Some(false));
        doc.undo();
        assert_eq!(doc.stack.deep_mode(), Some(true));
        // A mix has no depth.
        doc.layer(&layers::LayerCmd::New).unwrap();
        assert_eq!(doc.stack.deep_mode(), None);
    }

    /// L-113: an 8-bit stack and its 16-bit copy composite to the same
    /// picture, with blend modes, opacity, masks and transparency.
    #[test]
    fn a_16_bit_copy_composites_like_the_8_bit_stack() {
        let (w, h) = (24, 16);
        let mut bottom = Image::new(w, h, [0; 3]);
        let mut top = Image::new(w, h, [0; 3]);
        for i in 0..w * h {
            bottom.px[i] = [(i * 5) as u8, (i * 3) as u8, 200u8.wrapping_sub(i as u8)];
            top.px[i] = [(i * 11) as u8, 255 - (i * 2) as u8, (i * 7) as u8];
        }
        let mut stack = layers::Stack::new(bottom);
        let mut alpha = Mask::full(w, h);
        for (i, a) in alpha.data.iter_mut().enumerate() {
            *a = (i * 9 % 256) as u8;
        }
        stack
            .apply_cmd(&layers::LayerCmd::Paste { img: top, alpha }, None)
            .unwrap();
        stack
            .apply_cmd(&layers::LayerCmd::Opacity(70), None)
            .unwrap();
        for mode in [
            blend::BlendMode::Normal,
            blend::BlendMode::Multiply,
            blend::BlendMode::Overlay,
            blend::BlendMode::SoftLight,
            blend::BlendMode::Difference,
        ] {
            stack
                .apply_cmd(&layers::LayerCmd::Blend(mode), None)
                .unwrap();
            let (flat8, alpha8) = stack.composite_rgba(None);
            let mut deep = stack.clone();
            assert!(deep.set_deep(true));
            assert!(deep.is_deep());
            let (v, alpha16) = deep.composite_16(false);
            assert_eq!(alpha16, alpha8);
            for (p8, p16) in flat8.px.iter().zip(&v) {
                for c in 0..3 {
                    let back = (p16[c] as u32 * 255 + 32767) / 65535;
                    assert!(
                        (back as i32 - p8[c] as i32).abs() <= 0,
                        "{mode:?}: {} vs {}",
                        back,
                        p8[c]
                    );
                }
            }
            // And flattened, a 16-bit layer with those samples.
            let mut f = deep.clone();
            assert!(f.flatten());
            assert!(f.layers[0].is_deep());
        }
    }

    /// L-113: merging a 16-bit layer with an 8-bit one gives a 16-bit layer;
    /// two 8-bit layers stay 8-bit.
    #[test]
    fn merging_carries_the_bits() {
        let n = 128;
        let mut doc = deep_doc(n, 1, &ramp(n));
        doc.layer(&layers::LayerCmd::Paste {
            img: Image::new(n, 1, [9, 9, 9]),
            alpha: Mask::empty(n, 1),
        })
        .unwrap();
        assert_eq!(doc.stack.deep_mode(), None);
        let before = samples_of(&doc.stack, 0);
        doc.layer(&layers::LayerCmd::MergeDown).unwrap();
        assert_eq!(doc.stack.layers.len(), 1);
        assert!(doc.stack.layers[0].is_deep());
        // The upper layer is empty: the samples are untouched, to within 1.
        for (a, b) in samples(&doc).iter().zip(&before) {
            for c in 0..3 {
                assert!(a[c].abs_diff(b[c]) <= 1);
            }
        }
        let mut plain = Document::new(Image::new(4, 4, [1, 2, 3]), None);
        plain.layer(&layers::LayerCmd::New).unwrap();
        plain.layer(&layers::LayerCmd::MergeDown).unwrap();
        assert!(!plain.stack.is_deep());
    }

    fn samples_of(stack: &layers::Stack, k: usize) -> Vec<Rgb16> {
        let l = &stack.layers[k];
        let Content::Pixels { img, .. } = &l.content else {
            panic!("pixels")
        };
        l.fractions().expect("a 16-bit layer").to_u16(img)
    }

    /// L-112: a move by whole pixels, a crop and a quarter turn carry every
    /// bit; a resize leaves a 16-bit layer of exact levels.
    #[test]
    fn geometry_carries_the_bits_or_leaves_exact_levels() {
        let (w, h) = (16, 8);
        let v: Vec<Rgb16> = (0..w * h)
            .map(|i| {
                [
                    (i * 401 + 77) as u16,
                    (i * 131 + 5) as u16,
                    65535 - (i * 97) as u16,
                ]
            })
            .collect();
        let none = catalog::Images::new();
        let mix = blend::Mix::default();
        // A move.
        let mut doc = deep_doc(w, h, &v);
        doc.layer(&layers::LayerCmd::Offset(3, 2)).unwrap();
        let moved = samples(&doc);
        assert_eq!(moved[2 * w + 3], v[0]);
        assert_eq!(moved[5 * w + 10], v[3 * w + 7]);
        // A crop.
        let mut doc = deep_doc(w, h, &v);
        doc.apply(
            "crop",
            json!({"x": 4, "y": 1, "width": 8, "height": 5})
                .as_object()
                .unwrap(),
            &none,
            mix,
        )
        .unwrap();
        let cropped = samples(&doc);
        assert_eq!(cropped.len(), 40);
        assert_eq!(cropped[0], v[w + 4]);
        assert_eq!(cropped[39], v[5 * w + 11]);
        // A quarter turn, and back.
        let mut doc = deep_doc(w, h, &v);
        doc.apply(
            "rotate",
            json!({"degrees": 90}).as_object().unwrap(),
            &none,
            mix,
        )
        .unwrap();
        assert_eq!((doc.size()), (h, w));
        doc.apply(
            "rotate",
            json!({"degrees": -90}).as_object().unwrap(),
            &none,
            mix,
        )
        .unwrap();
        assert_eq!(samples(&doc), v);
        // A resize: still 16-bit, exact levels.
        let mut doc = deep_doc(w, h, &v);
        doc.apply(
            "resize",
            json!({"width": 8, "height": 4}).as_object().unwrap(),
            &none,
            mix,
        )
        .unwrap();
        assert!(doc.stack.layers[0].is_deep());
        for s in samples(&doc) {
            assert!(s.iter().all(|c| c % 257 == 0), "{s:?}");
        }
    }

    /// L-111: an adjustment layer over a 16-bit layer computes at 16 bits.
    #[test]
    fn an_adjustment_layer_over_a_16_bit_layer_has_no_bands() {
        let n = 2048;
        let mut doc = deep_doc(n, 1, &ramp(n));
        doc.layer(&layers::LayerCmd::AddAdjustment {
            op: "levels",
            params: levels(60, 100),
        })
        .unwrap();
        let (v, _) = doc.stack.composite_16(false);
        let mut distinct: Vec<u16> = v.iter().map(|p| p[0]).collect();
        distinct.dedup();
        assert!(distinct.len() > 1000, "{} steps", distinct.len());
        // The screen sees 8 bits.
        let shown = doc.stack.composite_rgba(None).0;
        let mut bands: Vec<u8> = shown.px.iter().map(|p| p[0]).collect();
        bands.dedup();
        assert!(bands.len() <= 256);
    }

    /// L-110: memory: a 16-bit pixel layer is 6 bytes a pixel for the color
    /// and 1 for coverage; Undo counts it.
    #[test]
    fn a_16_bit_layer_counts_its_fractions() {
        let (w, h) = (100, 80);
        let eight = Document::new(Image::new(w, h, [1, 2, 3]), None);
        let mut deep = Document::new(Image::new(w, h, [1, 2, 3]), None);
        deep.layer(&layers::LayerCmd::SetBits(crate::depth::Bits::B16))
            .unwrap();
        assert_eq!(eight.stack.bytes(), w * h * 4);
        assert_eq!(deep.stack.bytes(), w * h * 7);
        // 24 megapixels: 168 MB with coverage, against 96 MB.
        assert_eq!(24_000_000 * 7, 168_000_000);
    }
}
