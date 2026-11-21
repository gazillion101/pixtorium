//! The layer stack of an image: structure as in spec/Layers.agda ("copy
//! Photoshop"), and compositing.
//!
//! Compositing works in floating point and, like Photoshop by default,
//! blends gamma-encoded (sRGB) values. Pixel layers carry their own
//! transparency (`alpha`); every layer may have a mask (255 = shown), an
//! opacity and a blend mode. Adjustment layers apply a catalog operation
//! to everything below them, non-destructively.

use serde_json::{Map, Value};

use super::blend::BlendMode;
use super::catalog;
use crate::core::{Image, Mask, Rect};
use crate::ops::transform::{Affine, Shape};

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// Pixels with their own coverage (255 = opaque).
    Pixels { img: Image, alpha: Mask },
    /// A catalog operation applied to what is below.
    Adjustment {
        op: &'static str,
        params: Map<String, Value>,
    },
    /// L-100: a group: its contents are the deeper layers directly below.
    Group,
}

/// L-18 (spec/Layers.agda `Locks`): Photoshop's four layer locks,
/// any together. Transparency keeps edits to the opaque pixels (coverage
/// does not change); image pixels refuses edits of the pixels; position
/// refuses moving them; all refuses every change but the name, the
/// visibility and the place in the stack. Transparency and image pixels
/// exist for pixel layers only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Locks {
    pub alpha: bool,
    pub image: bool,
    pub position: bool,
    pub all: bool,
}

/// One of the four locks (L-18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockKind {
    Alpha,
    Image,
    Position,
    All,
}

impl LockKind {
    pub const ALL: [LockKind; 4] = [
        LockKind::Alpha,
        LockKind::Image,
        LockKind::Position,
        LockKind::All,
    ];

    /// Its name for agents and the oracle.
    pub fn name(self) -> &'static str {
        match self {
            LockKind::Alpha => "alpha",
            LockKind::Image => "pixels",
            LockKind::Position => "position",
            LockKind::All => "all",
        }
    }

    pub fn parse(s: &str) -> Option<LockKind> {
        LockKind::ALL.into_iter().find(|k| k.name() == s)
    }

    /// As the Layers panel names it.
    pub fn title(self) -> &'static str {
        match self {
            LockKind::Alpha => crate::i18n::n_("Lock transparent pixels"),
            LockKind::Image => crate::i18n::n_("Lock image pixels"),
            LockKind::Position => crate::i18n::n_("Lock position"),
            LockKind::All => crate::i18n::n_("Lock all"),
        }
    }
}

impl Locks {
    pub fn get(self, k: LockKind) -> bool {
        match k {
            LockKind::Alpha => self.alpha,
            LockKind::Image => self.image,
            LockKind::Position => self.position,
            LockKind::All => self.all,
        }
    }

    pub fn any(self) -> bool {
        self.alpha || self.image || self.position || self.all
    }

    /// The pixels may not change (image pixels, or all).
    pub fn pixels(self) -> bool {
        self.image || self.all
    }

    /// The layer may not move (position, or all).
    pub fn place(self) -> bool {
        self.position || self.all
    }

    /// Coverage may not change (transparency; all refuses the edit itself).
    pub fn coverage(self) -> bool {
        self.alpha || self.all
    }
}

/// L-18: what an edit refused by a lock says.
pub const PIXELS_LOCKED: &str = crate::i18n::n_(
    "The layer's pixels are locked; turn off Lock image pixels (or Lock all) in Layers to edit them.",
);
pub const POSITION_LOCKED: &str = crate::i18n::n_(
    "The layer's position is locked; turn off Lock position (or Lock all) in Layers to move it.",
);
pub const ALL_LOCKED: &str =
    crate::i18n::n_("The layer is locked; turn off Lock all in Layers to change it.");
/// M-13: the image-pixels lock lets the layer move but not change shape.
pub const PIXELS_LOCKED_TRANSFORM: &str = crate::i18n::n_(
    "The layer's pixels are locked: it can be moved but not scaled or turned; turn off Lock image pixels in Layers to transform it.",
);
pub const BELOW_LOCKED: &str =
    crate::i18n::n_("The layer below is locked; nothing can be merged into it.");

/// A layer: its data behind a shared pointer, copied only when changed
/// (L-140). Cloning a stack for an undo step, or duplicating a layer, then
/// shares the pixels instead of copying them (a duplicate of a 100-megapixel
/// layer took 2 s of copying at the 8th layer and kept 1.2 GB more). Reads
/// go through `Deref`; writing through `DerefMut` makes a private copy first
/// if the data is shared.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer(std::sync::Arc<LayerData>);

impl std::ops::Deref for Layer {
    type Target = LayerData;
    fn deref(&self) -> &LayerData {
        &self.0
    }
}

impl std::ops::DerefMut for Layer {
    fn deref_mut(&mut self) -> &mut LayerData {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl Layer {
    /// Whether the two handles hold the same data (nothing has been copied).
    pub fn shares_data_with(&self, other: &Layer) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }

    /// The data, taking it from the handle when nothing else shares it.
    pub fn into_data(self) -> LayerData {
        std::sync::Arc::try_unwrap(self.0).unwrap_or_else(|a| (*a).clone())
    }
}

impl From<LayerData> for Layer {
    fn from(d: LayerData) -> Layer {
        Layer(std::sync::Arc::new(d))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerData {
    /// Identity (spec/Layers.agda `ident`).
    pub id: u64,
    pub name: String,
    pub visible: bool,
    /// 0..=100 %.
    pub opacity: u8,
    pub blend: BlendMode,
    /// Layer mask: 255 shows the layer, 0 hides it.
    pub mask: Option<Mask>,
    pub content: Content,
    /// A text layer: its pixels are rendered from this, and it can be
    /// edited as text until they are painted on (then it is plain pixels,
    /// as Photoshop rasterizes type).
    pub text: Option<crate::text::TextSpec>,
    /// L-18: its locks.
    pub lock: Locks,
    /// L-19: clipped to the nearest unclipped layer below (its base): it
    /// shows only where the base does, in the base's opacity and blend
    /// mode. Never on the bottom layer.
    pub clipped: bool,
    /// L-100: how many groups it is inside (0: none).
    pub depth: u8,
    /// L-102: a group's contents shown in Layers (true for other layers).
    pub expanded: bool,
    /// L-110: the fractions that make a pixel layer 16 bits per channel.
    pub deep: Option<crate::depth::Deep>,
    /// L-120: the light of a floating-point pixel layer.
    pub light: Option<crate::depth::Light>,
    /// L-130: its layer styles, at most one of each kind (adjustment layers
    /// have none).
    pub styles: Vec<super::styles::LayerStyle>,
}

impl LayerData {
    pub fn is_pixels(&self) -> bool {
        matches!(self.content, Content::Pixels { .. })
    }

    pub fn is_adjustment(&self) -> bool {
        matches!(self.content, Content::Adjustment { .. })
    }

    /// L-100: a group.
    pub fn is_group(&self) -> bool {
        matches!(self.content, Content::Group)
    }

    /// L-18: a lock turned over; transparency and image pixels only on a
    /// pixel layer (not a text one). Whether it changed.
    pub fn toggle_lock(&mut self, k: LockKind) -> bool {
        // Transparency and image pixels: pixel layers and groups (for
        // their contents).
        let plain = (self.is_pixels() && self.text.is_none()) || self.is_group();
        let l = &mut self.lock;
        match k {
            LockKind::Alpha if plain => l.alpha = !l.alpha,
            LockKind::Image if plain => l.image = !l.image,
            LockKind::Position => l.position = !l.position,
            LockKind::All => l.all = !l.all,
            _ => return false,
        }
        true
    }

    fn bytes(&self) -> usize {
        let m = self.mask.as_ref().map_or(0, |m| m.data.len());
        m + match &self.content {
            Content::Pixels { img, alpha } => {
                img.px.len() * 3
                    + alpha.data.len()
                    + self.deep.as_ref().map_or(0, crate::depth::Deep::bytes)
                    + self.light.as_ref().map_or(0, crate::depth::Light::bytes)
            }
            Content::Adjustment { .. } | Content::Group => 64,
        }
    }

    /// L-110: the fractions of a 16-bit pixel layer, if they still belong
    /// to its pixels (an 8-bit edit that did not carry them makes the layer
    /// 8 bits again).
    pub fn fractions(&self) -> Option<&crate::depth::Deep> {
        match (&self.content, &self.deep) {
            (Content::Pixels { img, .. }, Some(d)) if d.matches(img) => Some(d),
            _ => None,
        }
    }

    /// L-110: is this a 16-bit pixel layer?
    pub fn is_deep(&self) -> bool {
        self.fractions().is_some()
    }

    /// L-120: the light of a float pixel layer, if it still belongs to its
    /// pixels.
    pub fn light(&self) -> Option<&crate::depth::Light> {
        match (&self.content, &self.light) {
            (Content::Pixels { img, .. }, Some(l)) if l.matches(img) => Some(l),
            _ => None,
        }
    }

    /// L-110, L-120: what the layer holds per channel (8 for other kinds).
    pub fn bits(&self) -> crate::depth::Bits {
        if self.light().is_some() {
            crate::depth::Bits::B32
        } else if self.is_deep() {
            crate::depth::Bits::B16
        } else {
            crate::depth::Bits::B8
        }
    }

    /// L-112: after something changed the pixels in a way that cannot carry
    /// the fractions or the light (resampling, a new size), a layer keeps
    /// its depth, its samples the new levels.
    fn keep_depth(&mut self, was: crate::depth::Bits) {
        use crate::depth::{Bits, Deep, Light};
        let img = match &self.content {
            Content::Pixels { img, .. } => Some(img),
            _ => None,
        };
        self.deep = img.filter(|_| was == Bits::B16).map(Deep::exact);
        self.light = img.filter(|_| was == Bits::B32).map(Light::exact);
    }
}

/// The layers of an image, bottom to top, and the active one.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub w: usize,
    pub h: usize,
    pub layers: Vec<Layer>,
    pub active: usize,
    next: u64,
    /// F-13: the photo's details from the file it came from, written back
    /// on save; not a layer rule, so not in the spec.
    pub metadata: crate::formats::metadata::Metadata,
    /// F-4: the picture's color space, an embedded ICC profile (an RGB
    /// matrix/curve one that is not sRGB); `None` is sRGB. Not a layer
    /// rule, so not in the spec.
    pub profile: Option<std::sync::Arc<Vec<u8>>>,
}

/// Every byte is 255; eight at a time, as a large picture's alpha is
/// millions of bytes and is checked when its texture is redone (UX-200).
fn all_255(data: &[u8]) -> bool {
    let chunks = data.chunks_exact(8);
    let rest = chunks.remainder();
    chunks
        .into_iter()
        .all(|c| u64::from_ne_bytes(c.try_into().unwrap()) == u64::MAX)
        && rest.iter().all(|&a| a == 255)
}

/// L-140: a clipping base's effects kept out of the group it draws:
/// those below it, and its interior ones.
#[derive(Default)]
struct BaseEffects {
    below: Vec<crate::formats::psd_style::EffectLayer>,
    late: Vec<crate::formats::psd_style::EffectLayer>,
}

impl Stack {
    /// F-4: the name of the picture's color space when it is not sRGB.
    pub fn profile_name(&self) -> Option<String> {
        let p = self.profile.as_ref()?;
        Some(crate::formats::icc::name(p).unwrap_or_else(|| "RGB".into()))
    }

    /// F-4: the picture converted to sRGB (every pixel layer, 8 or 16 bits),
    /// without its profile; itself when it is sRGB already.
    pub fn in_srgb(&self) -> std::borrow::Cow<'_, Stack> {
        let Some(t) = self
            .profile
            .as_ref()
            .and_then(crate::formats::icc::to_screen)
        else {
            return std::borrow::Cow::Borrowed(self);
        };
        let mut out = self.clone();
        out.profile = None;
        for l in &mut out.layers {
            let deep = l.deep.take();
            if let Content::Pixels { img, .. } = &mut l.content {
                match deep {
                    Some(d) => {
                        let v: Vec<crate::depth::Rgb16> =
                            d.to_u16(img).into_iter().map(|p| t.pixel16(p)).collect();
                        let (i, d) = crate::depth::Deep::from_u16(img.w, img.h, &v);
                        *img = i;
                        l.deep = Some(d);
                    }
                    None => *img = t.image(img),
                }
            }
        }
        std::borrow::Cow::Owned(out)
    }

    /// W-24: a stack from its parts (a task's bytes), the next new
    /// layer's identity after the highest there.
    pub fn from_parts(w: usize, h: usize, layers: Vec<Layer>, active: usize) -> Stack {
        let next = layers.iter().map(|l| l.id + 1).max().unwrap_or(0);
        Stack {
            w,
            h,
            layers,
            active,
            next,
            metadata: Default::default(),
            profile: None,
        }
    }
}

/// `new` where `sel` selects (in proportion to how much), `old` elsewhere;
/// all of `new` with no selection.
fn within(old: &Mask, new: Mask, sel: Option<&Mask>) -> Mask {
    let Some(sel) = sel.filter(|s| s.w == old.w && s.h == old.h) else {
        return new;
    };
    let data = old
        .data
        .iter()
        .zip(&new.data)
        .zip(&sel.data)
        .map(|((&o, &n), &k)| {
            ((o as u32 * (255 - k as u32) + n as u32 * k as u32 + 127) / 255) as u8
        })
        .collect();
    Mask {
        w: old.w,
        h: old.h,
        data,
    }
}

/// A mask's fall-off made steeper: the middle gray stays, a quarter of the
/// way each side already is hidden or shown.
fn harden(m: &Mask) -> Mask {
    Mask {
        w: m.w,
        h: m.h,
        data: m
            .data
            .iter()
            .map(|&v| ((v as i32 - 128) * 4 + 128).clamp(0, 255) as u8)
            .collect(),
    }
}

fn opaque(w: usize, h: usize) -> Mask {
    Mask {
        w,
        h,
        data: vec![255; w * h],
    }
}

impl Stack {
    /// A new image: one opaque layer (Photoshop's Background).
    pub fn new(img: Image) -> Stack {
        let (w, h) = (img.w, img.h);
        Stack {
            w,
            h,
            layers: vec![Layer::from(LayerData {
                styles: Vec::new(),
                id: 0,
                name: crate::i18n::default_name("Background", &[]),
                visible: true,
                opacity: 100,
                blend: BlendMode::Normal,
                mask: None,
                content: Content::Pixels {
                    alpha: opaque(w, h),
                    img,
                },
                text: None,
                lock: Default::default(),
                clipped: false,
                depth: 0,
                expanded: true,
                deep: None,
                light: None,
            })],
            active: 0,
            next: 1,
            metadata: Default::default(),
            profile: None,
        }
    }

    /// Layers read from a file (bottom first); identities are renumbered.
    pub fn from_layers(w: usize, h: usize, mut layers: Vec<Layer>, active: usize) -> Stack {
        for (i, l) in layers.iter_mut().enumerate() {
            l.id = i as u64;
        }
        let next = layers.len() as u64;
        let active = active.min(layers.len().saturating_sub(1));
        Stack {
            w,
            h,
            layers,
            active,
            next,
            metadata: Default::default(),
            profile: None,
        }
    }

    pub fn active_layer(&self) -> &Layer {
        &self.layers[self.active]
    }

    pub fn active_layer_mut(&mut self) -> &mut Layer {
        &mut self.layers[self.active]
    }

    /// Memory held by the pixels, for undo budgets.
    pub fn bytes(&self) -> usize {
        self.layers.iter().map(|l| l.bytes()).sum()
    }

    /// Only one plain, opaque, visible pixel layer: the composite is that
    /// layer's image (the fast path while painting).
    pub fn is_simple(&self) -> bool {
        self.layers.len() == 1 && {
            let l = &self.layers[0];
            l.visible
                && l.opacity == 100
                && l.mask.is_none()
                && matches!(&l.content, Content::Pixels { alpha, .. } if all_255(&alpha.data))
        }
    }

    fn fresh_name(&self) -> String {
        crate::i18n::default_name("Layer {n}", &[("n", &self.next)])
    }

    // ------------------------------------------------- structure (spec)
    // Each returns whether the stack changed (an unchanged stack is no
    // history step).

    /// An empty, transparent layer directly above the active one.
    pub fn new_layer(&mut self) -> bool {
        let layer = Layer::from(LayerData {
            styles: Vec::new(),
            id: self.next,
            name: self.fresh_name(),
            visible: true,
            opacity: 100,
            blend: BlendMode::Normal,
            mask: None,
            content: Content::Pixels {
                img: Image::new(self.w, self.h, [255, 255, 255]),
                alpha: Mask::empty(self.w, self.h),
            },
            text: None,
            lock: Default::default(),
            clipped: false,
            depth: 0,
            expanded: true,
            deep: None,
            light: None,
        });
        self.push(layer);
        true
    }

    /// L-10 (paste): a new pixel layer above the active one, with `img`
    /// where `alpha` covers; false when it is not the picture's size.
    pub fn paste_layer(&mut self, img: Image, alpha: Mask) -> bool {
        if (img.w, img.h) != (self.w, self.h) || (alpha.w, alpha.h) != (self.w, self.h) {
            return false;
        }
        let layer = Layer::from(LayerData {
            styles: Vec::new(),
            id: self.next,
            name: self.fresh_name(),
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
        });
        self.push(layer);
        true
    }

    /// A text layer directly above the active one.
    pub fn new_text(&mut self, spec: crate::text::TextSpec) -> bool {
        let (img, alpha) = crate::text::render(&spec, self.w, self.h);
        let layer = Layer::from(LayerData {
            styles: Vec::new(),
            id: self.next,
            name: spec.title(),
            visible: true,
            opacity: 100,
            blend: BlendMode::Normal,
            mask: None,
            content: Content::Pixels { img, alpha },
            text: Some(spec),
            lock: Default::default(),
            clipped: false,
            depth: 0,
            expanded: true,
            deep: None,
            light: None,
        });
        self.push(layer);
        true
    }

    /// An adjustment layer directly above the active one.
    pub fn new_adjustment(
        &mut self,
        op: &'static str,
        title: &str,
        params: Map<String, Value>,
    ) -> bool {
        let layer = Layer::from(LayerData {
            styles: Vec::new(),
            id: self.next,
            name: title.to_string(),
            visible: true,
            opacity: 100,
            blend: BlendMode::Normal,
            mask: None,
            content: Content::Adjustment { op, params },
            text: None,
            lock: Default::default(),
            clipped: false,
            depth: 0,
            expanded: true,
            deep: None,
            light: None,
        });
        self.push(layer);
        true
    }

    // L-100 (spec/Layers.agda): groups as an outline. A group's contents
    // are the layers directly below its entry that are deeper than it.

    fn depth_at(&self, k: usize) -> usize {
        self.layers.get(k).map_or(0, |l| l.depth as usize)
    }

    fn group_at(&self, k: usize) -> bool {
        self.layers.get(k).is_some_and(|l| l.is_group())
    }

    /// The bottom of the unit topped at `a`: a group with its contents, or a
    /// layer alone (spec `start`).
    pub fn start(&self, a: usize) -> usize {
        if a == 0 || !self.group_at(a) {
            return a;
        }
        let d = self.depth_at(a);
        let mut k = a;
        while k > 0 && self.depth_at(k - 1) > d {
            k -= 1;
        }
        k
    }

    /// The positions of the unit topped at `a`.
    pub fn unit(&self, a: usize) -> std::ops::RangeInclusive<usize> {
        self.start(a)..=a
    }

    /// L-19 with groups: the unit topped at `a` has a sibling below it.
    fn has_lower(&self, a: usize) -> bool {
        let b = self.start(a);
        b > 0 && self.depth_at(b - 1) == self.depth_at(a)
    }

    /// L-19: a unit with no sibling below is never clipped (spec `tidy`).
    fn tidy(&mut self) {
        let keep: Vec<bool> = (0..self.layers.len()).map(|i| self.has_lower(i)).collect();
        for (l, k) in self.layers.iter_mut().zip(keep) {
            l.clipped &= k;
        }
    }

    /// L-18 with groups: the active layer's locks and those of every group
    /// it is inside (spec `inherited`).
    pub fn active_locks(&self) -> Locks {
        let mut l = self.active_layer().lock;
        let mut d = self.depth_at(self.active);
        for y in &self.layers[self.active + 1..] {
            if (y.depth as usize) < d {
                l.alpha |= y.lock.alpha;
                l.image |= y.lock.image;
                l.position |= y.lock.position;
                l.all |= y.lock.all;
                d = y.depth as usize;
            }
        }
        l
    }

    /// L-19 (spec/Layers.agda `inGroup`): a layer made now lands inside a
    /// clipping group (the active layer, or the sibling above it, is
    /// clipped).
    fn in_group(&self) -> bool {
        let a = self.active;
        self.layers[a].clipped
            || self
                .layers
                .get(a + 1)
                .is_some_and(|l| l.clipped && l.depth == self.layers[a].depth)
    }

    /// A new layer above the active one, on its level; inside a clipping
    /// group it joins it (L-19); with an open group active it goes into the
    /// group, on top of its contents (L-100).
    fn push(&mut self, mut layer: Layer) {
        let a = self.active;
        let g = &self.layers[a];
        if g.is_group() && g.expanded {
            layer.depth = g.depth + 1;
            layer.clipped = false;
            layer.id = self.next;
            self.next += 1;
            self.layers.insert(a, layer);
            return;
        }
        layer.clipped = self.in_group();
        layer.depth = g.depth;
        self.insert_above(layer);
    }

    /// L-19: Create / Release clipping mask on the active layer; only onto
    /// a sibling below (nothing on the bottom layer or a group's bottom).
    pub fn toggle_clip(&mut self) -> bool {
        if !self.has_lower(self.active) {
            return false;
        }
        let l = &mut *self.layers[self.active];
        l.clipped = !l.clipped;
        true
    }

    fn insert_above(&mut self, mut layer: Layer) {
        layer.id = self.next;
        self.next += 1;
        self.layers.insert(self.active + 1, layer);
        self.active += 1;
    }

    /// A copy of the active layer (a group: with its contents, every copy
    /// with a new identity) directly above it (L-11, L-100).
    pub fn duplicate(&mut self) -> bool {
        let a = self.active;
        let mut copy: Vec<Layer> = self.layers[self.unit(a)].to_vec();
        for l in copy.iter_mut() {
            l.id = self.next;
            self.next += 1;
        }
        if let Some(top) = copy.last_mut() {
            top.name = crate::i18n::default_name("{name} copy", &[("name", &top.name)]);
        }
        let n = copy.len();
        self.layers.splice(a + 1..a + 1, copy);
        self.active = a + n;
        true
    }

    /// Delete the active layer (a group: with its contents); never all of
    /// the stack; the one below becomes active, or the new bottom one
    /// (L-12, L-100). Deleting a base releases the layers clipped to it
    /// (L-19).
    pub fn delete(&mut self) -> bool {
        let a = self.active;
        let b = self.start(a);
        if b == 0 && a + 1 == self.layers.len() {
            return false;
        }
        if !self.layers[a].clipped {
            let d = self.layers[a].depth;
            for l in self.layers[a + 1..].iter_mut() {
                if !l.clipped || l.depth != d {
                    break;
                }
                l.clipped = false;
            }
        }
        self.layers.drain(b..=a);
        self.active = b.saturating_sub(1);
        self.tidy();
        true
    }

    /// L-13, L-100: up a place (with a group's contents): out of the group
    /// at its top, into an open group above, over a closed one.
    pub fn move_up(&mut self) -> bool {
        let a = self.active;
        let Some(y) = self.layers.get(a + 1) else {
            return false;
        };
        let (b, d, e) = (self.start(a), self.depth_at(a), y.depth as usize);
        let shift = |ls: &mut [Layer], by: i64| {
            for l in ls {
                l.depth = (l.depth as i64 + by) as u8;
            }
        };
        if e < d {
            // Out of the group, above its entry.
            let entry = self.layers.remove(a + 1);
            self.layers.insert(b, entry);
            shift(&mut self.layers[b + 1..=a + 1], -1);
            self.active = a + 1;
        } else if d < e {
            // A sibling group above: its contents start here.
            let mut t = a + 1;
            while t < self.layers.len() && self.depth_at(t) > d {
                t += 1;
            }
            if self.layers.get(t).is_some_and(|g| g.expanded) {
                shift(&mut self.layers[b..=a], 1);
            } else {
                // Over the closed group and its contents.
                self.layers[b..=t].rotate_left(a + 1 - b);
                self.active = t;
            }
        } else if y.is_group() && y.expanded {
            shift(&mut self.layers[b..=a], 1);
        } else {
            self.layers[b..=a + 1].rotate_right(1);
            self.active = a + 1;
        }
        self.tidy();
        true
    }

    /// L-13, L-100: down a place: out of the group at its bottom, into an
    /// open group below (on top of its contents), under a closed one.
    pub fn move_down(&mut self) -> bool {
        let a = self.active;
        let b = self.start(a);
        if b == 0 {
            return false;
        }
        let c = b - 1;
        let d = self.depth_at(a);
        let y = &self.layers[c];
        let shift = |ls: &mut [Layer], by: i64| {
            for l in ls {
                l.depth = (l.depth as i64 + by) as u8;
            }
        };
        if (y.depth as usize) < d {
            shift(&mut self.layers[b..=a], -1);
        } else if y.is_group() && y.expanded {
            shift(&mut self.layers[b..=a], 1);
            self.layers[c..=a].rotate_left(1);
            self.active = a - 1;
        } else if y.is_group() {
            let s = self.start(c);
            self.layers[s..=a].rotate_right(a + 1 - b);
            self.active = s + (a - b);
        } else {
            self.layers[c..=a].rotate_left(1);
            self.active = a - 1;
        }
        self.tidy();
        true
    }

    /// L-13 (drag), L-100: the active layer (a group: with its contents)
    /// taken out and put back at `k` (past the top: the top) on the level
    /// of the layer then above it (inside it when that is an open group,
    /// below the whole of it when a closed one); false when nothing moves.
    pub fn move_to(&mut self, k: usize) -> bool {
        let a = self.active;
        let b = self.start(a);
        let d = self.depth_at(a);
        let unit: Vec<Layer> = self.layers.drain(b..=a).collect();
        let rest = Stack {
            layers: std::mem::take(&mut self.layers),
            ..self.clone()
        };
        let k = k.min(rest.layers.len());
        let (p, e) = match rest.layers.get(k) {
            None => (k, 0),
            Some(y) if y.is_group() && y.expanded => (k, y.depth as usize + 1),
            Some(y) if y.is_group() => (rest.start(k), y.depth as usize),
            Some(y) => (k, y.depth as usize),
        };
        let n = unit.len();
        let mut layers = rest.layers;
        let moved = unit.into_iter().map(|mut l| {
            l.depth = (l.depth as usize - d + e) as u8;
            l
        });
        layers.splice(p..p, moved);
        let same = p == b && e == d;
        self.layers = layers;
        self.active = p + n - 1;
        if same {
            return false;
        }
        self.tidy();
        true
    }

    /// Merge the active layer into the one below on its level, which keeps
    /// its identity, place, name and level and becomes active; nothing on
    /// the bottom layer, below a group or at a group's bottom (L-14). A
    /// group is merged into one layer in its place (Merge group, L-100).
    pub fn merge_down(&mut self) -> bool {
        let a = self.active;
        if self.group_at(a) {
            let b = self.start(a);
            let part = Stack {
                w: self.w,
                h: self.h,
                layers: self.layers[b..=a]
                    .iter()
                    .map(|l| {
                        Layer::from(LayerData {
                            clipped: if l.depth == self.layers[a].depth {
                                false
                            } else {
                                l.clipped
                            },
                            ..(**l).clone()
                        })
                    })
                    .collect(),
                active: a - b,
                next: 0,
                metadata: Default::default(),
                profile: None,
            };
            let (rgb, alpha, deep, light) = part.composite_with_depth();
            let g = &self.layers[a];
            let merged = Layer::from(LayerData {
                styles: Vec::new(),
                id: g.id,
                name: g.name.clone(),
                visible: true,
                opacity: 100,
                blend: BlendMode::Normal,
                mask: None,
                content: Content::Pixels { img: rgb, alpha },
                text: None,
                lock: Default::default(),
                clipped: g.clipped,
                depth: g.depth,
                expanded: true,
                deep,
                light,
            });
            self.layers.splice(b..=a, [merged]);
            self.active = b;
            self.tidy();
            return true;
        }
        if a == 0 {
            return false;
        }
        let (lo, hi) = (a - 1, a);
        let below = &self.layers[lo];
        if below.is_group() || below.depth != self.layers[hi].depth {
            return false;
        }
        // The merged pixels: the two layers composited alone, as they look
        // together (the upper one clipped to the lower when it is clipped);
        // the result keeps the lower one's place in its clipping group
        // (L-19).
        let pair = Stack {
            w: self.w,
            h: self.h,
            layers: vec![
                Layer::from(LayerData {
                    clipped: false,
                    depth: 0,
                    ..(*self.layers[lo]).clone()
                }),
                Layer::from(LayerData {
                    depth: 0,
                    ..(*self.layers[hi]).clone()
                }),
            ],
            active: 0,
            next: 0,
            metadata: Default::default(),
            profile: None,
        };
        let (rgb, alpha, deep, light) = pair.composite_with_depth();
        let below = &mut self.layers[lo];
        below.content = Content::Pixels { img: rgb, alpha };
        below.deep = deep;
        below.light = light;
        // L-136: its styles, and the upper layer's, are drawn into the pixels.
        below.styles.clear();
        below.text = None;
        below.mask = None;
        below.opacity = 100;
        below.blend = BlendMode::Normal;
        below.visible = true;
        self.layers.remove(hi);
        self.active = lo;
        self.tidy();
        true
    }

    /// L-100 (Ctrl+G): the active layer (a group: with its contents) put in
    /// a new open Pass Through group, which takes its place and is active.
    pub fn group(&mut self, name: String) -> bool {
        let a = self.active;
        let b = self.start(a);
        let d = self.layers[a].depth;
        for l in &mut self.layers[b..=a] {
            l.depth += 1;
        }
        let g = Layer::from(LayerData {
            styles: Vec::new(),
            id: self.next,
            name,
            visible: true,
            opacity: 100,
            blend: BlendMode::PassThrough,
            mask: None,
            content: Content::Group,
            text: None,
            lock: Default::default(),
            clipped: false,
            depth: d,
            expanded: true,
            deep: None,
            light: None,
        });
        self.next += 1;
        self.layers.insert(a + 1, g);
        self.active = a + 1;
        self.tidy();
        true
    }

    /// L-101 (Shift+Ctrl+G; Delete › group only): the group's entry goes,
    /// its contents rise a level in its place; the top of them is active.
    pub fn ungroup(&mut self) -> bool {
        let a = self.active;
        if !self.group_at(a) || self.layers.len() == 1 {
            return false;
        }
        let b = self.start(a);
        for l in &mut self.layers[b..a] {
            let l = &mut **l;
            l.depth -= 1;
        }
        self.layers.remove(a);
        self.active = a.saturating_sub(1);
        self.tidy();
        true
    }

    /// L-102: the group at `k` shown open or closed in Layers.
    pub fn fold(&mut self, k: usize) -> bool {
        match self.layers.get_mut(k) {
            Some(l) if l.is_group() => {
                l.expanded = !l.expanded;
                true
            }
            _ => false,
        }
    }

    /// L-60: moves the active layer by (dx, dy): a text layer's text (it
    /// stays editable), a pixel layer's pixels (what moves out is gone),
    /// and the layer mask with it; an adjustment layer only has its mask.
    /// A group moves with everything inside it (L-100).
    fn offset_active(&mut self, dx: i64, dy: i64) -> bool {
        let (w, h) = (self.w, self.h);
        if dx == 0 && dy == 0 {
            return false;
        }
        let mut moved = false;
        for k in self.unit(self.active) {
            moved |= offset_layer(&mut self.layers[k], w, h, dx, dy);
        }
        moved
    }
}

/// L-60: one layer moved by (dx, dy): its pixels or text and its mask.
fn offset_layer(layer: &mut Layer, w: usize, h: usize, dx: i64, dy: i64) -> bool {
    let l = &mut **layer;
    {
        if matches!(l.content, Content::Adjustment { .. } | Content::Group) && l.mask.is_none() {
            return false;
        }
        if let Some(m) = &mut l.mask {
            // What an adjustment layer's mask uncovers is hidden (M-12).
            let bg = if matches!(l.content, Content::Adjustment { .. }) {
                0
            } else {
                255
            };
            m.data = shifted(&m.data, w, h, dx, dy, bg);
        }
        if let Some(t) = &mut l.text {
            t.x = (t.x as i64 + dx).clamp(-100_000, 100_000) as i32;
            t.y = (t.y as i64 + dy).clamp(-100_000, 100_000) as i32;
            let (img, alpha) = crate::text::render(t, w, h);
            l.content = Content::Pixels { img, alpha };
            return true;
        }
        match &mut l.content {
            Content::Pixels { img, alpha } => {
                // L-112: a move by whole pixels carries the fractions.
                let deep = l.deep.take().filter(|d| d.matches(img));
                let light = l.light.take().filter(|d| d.matches(img));
                img.px = shifted(&img.px, w, h, dx, dy, [255, 255, 255]);
                alpha.data = shifted(&alpha.data, w, h, dx, dy, 0);
                l.deep = deep.map(|d| {
                    crate::depth::Deep::new(
                        img,
                        shifted(&d.lo, w, h, dx, dy, [crate::depth::EXACT; 3]),
                    )
                });
                // L-122: and the light.
                l.light = light.map(|d| {
                    let white = [half::f16::ONE; 3];
                    crate::depth::Light::for_image(img, shifted(&d.px, w, h, dx, dy, white))
                });
                true
            }
            Content::Adjustment { .. } | Content::Group => l.mask.is_some(),
        }
    }
}

impl Stack {
    /// M-7: the content of layer `k`: the opaque pixels of a pixel layer
    /// (as its mask shows them), what an adjustment layer's mask shows;
    /// a group has nothing of its own. `None` when there is nothing.
    pub fn content_bounds(&self, k: usize) -> Option<Rect> {
        let l = self.layers.get(k)?;
        match &l.content {
            Content::Pixels { alpha, .. } => match &l.mask {
                Some(m) => {
                    let shown = Mask {
                        w: alpha.w,
                        h: alpha.h,
                        data: alpha
                            .data
                            .iter()
                            .zip(&m.data)
                            .map(|(a, m)| (*a).min(*m))
                            .collect(),
                    };
                    catalog::mask_bounds(&shown)
                }
                None => catalog::mask_bounds(alpha),
            },
            Content::Adjustment { .. } => l.mask.as_ref().and_then(catalog::mask_bounds),
            Content::Group => None,
        }
    }

    /// The bounds of everything in the unit topped at `a` (L-100: a group
    /// with its contents).
    pub fn unit_bounds(&self, a: usize) -> Option<Rect> {
        self.unit(a)
            .filter_map(|k| self.content_bounds(k))
            .reduce(|a, b| {
                let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
                let (x1, y1) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
                Rect {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                }
            })
    }

    /// A copy `f` times smaller on each side, every layer's pixels,
    /// coverage and mask averaged over `f` × `f` blocks: for a quick look
    /// at a transform while it is dragged on a big picture.
    pub fn reduced(&self, f: usize) -> Stack {
        let f = f.max(1);
        let (w, h) = (self.w.div_ceil(f).max(1), self.h.div_ceil(f).max(1));
        let mut s = self.clone();
        s.w = w;
        s.h = h;
        for l in &mut s.layers {
            if let Some(m) = &l.mask {
                l.mask = Some(shrink_mask(m, f, w, h));
            }
            if let Content::Pixels { img, alpha } = &mut l.content {
                *img = shrink_image(img, f, w, h);
                *alpha = shrink_mask(alpha, f, w, h);
                l.deep = None;
            }
        }
        s
    }

    /// M-11: a transform with `selection` moves the selected pixels only:
    /// on a plain pixel layer (text and adjustment layers ignore it).
    pub fn transform_lifts(&self, selection: Option<&Mask>) -> bool {
        let l = self.active_layer();
        selection.is_some_and(|m| (m.w, m.h) == (self.w, self.h))
            && l.is_pixels()
            && l.text.is_none()
    }

    /// M-7, M-14: what a transform of the active layer turns about, and
    /// what its frame encloses: the selection on a plain pixel layer,
    /// otherwise the content of the layer (or group with its contents).
    pub fn transform_bounds(&self, selection: Option<&Mask>) -> Option<Rect> {
        if self.transform_lifts(selection) {
            return selection.and_then(catalog::mask_bounds);
        }
        self.unit_bounds(self.active)
    }

    /// L-61: the active layer (or group, with its contents) under `t`
    /// about its content's center, as `LayerCmd::Transform`. Whether
    /// anything changed, and the selection where it went when the selected
    /// pixels were transformed (M-11).
    pub fn transform_active(
        &mut self,
        t: &Affine,
        selection: Option<&Mask>,
    ) -> Result<(bool, Option<Mask>), String> {
        if !t.is_valid() {
            return Err("the transform's numbers must be finite, and its scale not 0".into());
        }
        if t.is_identity() {
            return Ok((false, None));
        }
        let lifts = self.transform_lifts(selection);
        // A move by whole pixels is the exact move (L-60).
        if t.is_whole_move() && !lifts {
            return Ok((self.offset_active(t.dx as i64, t.dy as i64), None));
        }
        let (w, h) = (self.w, self.h);
        // A layer with nothing in it turns about the image's center (it
        // still changes, as a move does: L-61, as L-60).
        let bounds = self
            .transform_bounds(selection)
            .unwrap_or(Rect { x: 0, y: 0, w, h });
        let c = crate::ops::transform::center_of(bounds);
        if lifts {
            let sel = selection.expect("a selection lifts");
            let bottom = self.active == 0 || self.active_locks().alpha;
            let l = &mut *self.layers[self.active];
            let was_deep = l.bits();
            let Content::Pixels { img, alpha } = &mut l.content else {
                unreachable!("a plain pixel layer");
            };
            // The selected pixels lifted out (soft edges as coverage,
            // M-11), the hole they leave as Clear makes it (L-72).
            let mut lifted = alpha.clone();
            for (a, s) in lifted.data.iter_mut().zip(&sel.data) {
                *a = (*a as u32 * *s as u32 / 255) as u8;
            }
            let (timg, talpha) = crate::ops::transform::affine_layer(img, &lifted, t, c);
            for (i, s) in sel.data.iter().enumerate() {
                let k = *s as u32;
                if k == 0 {
                    continue;
                }
                if bottom {
                    for ch in img.px[i].iter_mut() {
                        *ch = ((*ch as u32 * (255 - k) + 255 * k) / 255) as u8;
                    }
                } else {
                    alpha.data[i] = (alpha.data[i] as u32 * (255 - k) / 255) as u8;
                }
            }
            // Placed over what is left.
            for i in 0..w * h {
                let ta = talpha.data[i] as u32;
                if ta == 0 {
                    continue;
                }
                let ua = alpha.data[i] as u32 * (255 - ta) / 255;
                let oa = ta + ua;
                for ch in 0..3 {
                    img.px[i][ch] =
                        ((timg.px[i][ch] as u32 * ta + img.px[i][ch] as u32 * ua) / oa) as u8;
                }
                alpha.data[i] = oa as u8;
            }
            l.keep_depth(was_deep);
            let moved = crate::ops::transform::affine_mask(sel, t, c, 0);
            return Ok((true, Some(moved)));
        }
        let shape = t.shape();
        let mut changed = false;
        for k in self.unit(self.active) {
            changed |= transform_layer(&mut self.layers[k], w, h, t, c, shape);
        }
        Ok((changed, None))
    }
}

/// `m` averaged over `f` × `f` blocks into `w` × `h`.
pub fn shrink_mask(m: &Mask, f: usize, w: usize, h: usize) -> Mask {
    let mut out = Mask::empty(w, h);
    for y in 0..h {
        let (y0, y1) = (y * f, ((y + 1) * f).min(m.h));
        for x in 0..w {
            let (x0, x1) = (x * f, ((x + 1) * f).min(m.w));
            let (mut sum, mut n) = (0u32, 0u32);
            for yy in y0..y1 {
                for v in &m.data[yy * m.w + x0..yy * m.w + x1] {
                    sum += *v as u32;
                    n += 1;
                }
            }
            out.data[y * w + x] = (sum / n.max(1)) as u8;
        }
    }
    out
}

/// `img` averaged over `f` × `f` blocks into `w` × `h`.
pub fn shrink_image(img: &Image, f: usize, w: usize, h: usize) -> Image {
    let mut out = Image::new(w, h, [0, 0, 0]);
    for y in 0..h {
        let (y0, y1) = (y * f, ((y + 1) * f).min(img.h));
        for x in 0..w {
            let (x0, x1) = (x * f, ((x + 1) * f).min(img.w));
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            for yy in y0..y1 {
                for p in &img.px[yy * img.w + x0..yy * img.w + x1] {
                    for c in 0..3 {
                        sum[c] += p[c] as u32;
                    }
                    n += 1;
                }
            }
            let n = n.max(1);
            out.px[y * w + x] = [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8];
        }
    }
    out
}

/// L-61: one layer under `t` about `c`: its pixels or text and its mask;
/// a text layer stays text under a move or a proportional scale (M-10)
/// and is pixels otherwise (L-52). Whether it had anything to transform.
fn transform_layer(
    l: &mut Layer,
    w: usize,
    h: usize,
    t: &Affine,
    c: (f64, f64),
    shape: Shape,
) -> bool {
    if matches!(l.content, Content::Adjustment { .. } | Content::Group) && l.mask.is_none() {
        return false;
    }
    if let Some(m) = &l.mask {
        // A pixel layer's mask shows what it uncovers (the pixels there
        // are transparent anyway); an adjustment layer's mask is all it
        // has, so what it uncovers is hidden (M-12).
        let bg = if matches!(l.content, Content::Adjustment { .. }) {
            0
        } else {
            255
        };
        l.mask = Some(crate::ops::transform::affine_mask(m, t, c, bg));
    }
    if let Some(spec) = &mut l.text {
        if shape != Shape::Turned {
            // The text's place and size follow (its box's corner moves as
            // every point does; its size scales).
            let (nx, ny) = t.apply(c, (spec.x as f64, spec.y as f64));
            spec.x = nx.round().clamp(-100_000.0, 100_000.0) as i32;
            spec.y = ny.round().clamp(-100_000.0, 100_000.0) as i32;
            spec.size = (spec.size as f64 * t.sx).clamp(1.0, 5000.0) as f32;
            let (img, alpha) = crate::text::render(spec, w, h);
            l.content = Content::Pixels { img, alpha };
            return true;
        }
        l.text = None;
    }
    let was_deep = l.bits();
    match &mut l.content {
        Content::Pixels { img, alpha } => {
            let (ni, na) = crate::ops::transform::affine_layer(img, alpha, t, c);
            *img = ni;
            *alpha = na;
            l.keep_depth(was_deep);
            true
        }
        Content::Adjustment { .. } | Content::Group => l.mask.is_some(),
    }
}

impl Stack {
    /// One layer of the visible result (unavailable with one layer).
    pub fn flatten(&mut self) -> bool {
        // L-15: a single plain pixel layer is already flat.
        if let [l] = &self.layers[..]
            && l.visible
            && l.text.is_none()
            && matches!(l.content, Content::Pixels { .. })
            && l.mask.is_none()
            && l.opacity >= 100
            && l.blend == BlendMode::Normal
        {
            return false;
        }
        // L-123: flattened as light when any layer holds light.
        if self.has_light() {
            let (v, _) = self.composite_light(true);
            let (img, light) = crate::depth::Light::from_samples(self.w, self.h, v);
            let id = self.next;
            self.next += 1;
            *self = Stack {
                next: self.next,
                metadata: std::mem::take(&mut self.metadata),
                profile: self.profile.take(),
                ..Stack::new(img)
            };
            self.layers[0].id = id;
            self.layers[0].light = Some(light);
            return true;
        }
        // L-113: flattened at 16 bits when any layer is.
        let deep = self.is_deep().then(|| {
            let (v, _) = self.composite_16(true);
            crate::depth::Deep::from_u16(self.w, self.h, &v)
        });
        let img = match &deep {
            Some((img, _)) => img.clone(),
            None => self.flattened(),
        };
        let id = self.next;
        self.next += 1;
        *self = Stack {
            next: self.next,
            metadata: std::mem::take(&mut self.metadata),
            profile: self.profile.take(),
            ..Stack::new(img)
        };
        self.layers[0].id = id;
        self.layers[0].deep = deep.map(|(_, d)| d);
        true
    }

    /// Make the layer at `k` (from the bottom) active. Not a history step.
    pub fn select(&mut self, k: usize) -> bool {
        if k >= self.layers.len() || k == self.active {
            return false;
        }
        self.active = k;
        true
    }

    /// Show or hide the layer at `k`. Not a history step.
    pub fn toggle(&mut self, k: usize) -> bool {
        match self.layers.get_mut(k) {
            Some(l) => {
                l.visible = !l.visible;
                true
            }
            None => false,
        }
    }

    // -------------------------------------------------------- compositing

    fn full(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.w,
            h: self.h,
        }
    }

    /// The visible result over white (for export and agents). With a 16-bit
    /// layer, the 16-bit result rounded to levels (L-113).
    pub fn flattened(&self) -> Image {
        if self.is_deep() || self.has_light() {
            let (v, _) = self.composite_16(true);
            return rounded(self.w, self.h, &v);
        }
        self.composite_over(None, self.full(), false)
    }

    /// The visible result over a checkerboard where transparent (for the
    /// screen); `active_override` stands in for the active layer's pixels.
    pub fn display(&self, active_override: Option<&Image>) -> Image {
        self.composite_over(active_override, self.full(), true)
    }

    /// Part of `display` (painting updates only what it touched).
    pub fn display_region(&self, active_override: Option<&Image>, r: Rect) -> Image {
        self.composite_over(active_override, r, true)
    }

    fn composite_over(&self, active_override: Option<&Image>, r: Rect, checker: bool) -> Image {
        let (mut out, alpha) = self.composite_region(active_override, r);
        for_rows(&mut out.px, r.w, |y, row| {
            let gy = r.y + y;
            for (x, p) in row.iter_mut().enumerate() {
                let a = alpha.data[y * r.w + x] as u32;
                if a == 255 {
                    continue;
                }
                let gx = r.x + x;
                let b = if !checker || ((gx / 8) + (gy / 8)) % 2 == 1 {
                    255
                } else {
                    204
                };
                for c in p.iter_mut() {
                    *c = ((*c as u32 * a + b * (255 - a) + 127) / 255) as u8;
                }
            }
        });
        out
    }

    /// Composites every visible layer: color (straight, not
    /// premultiplied) and coverage.
    pub fn composite_rgba(&self, active_override: Option<&Image>) -> (Image, Mask) {
        if active_override.is_none() && (self.is_deep() || self.has_light()) {
            let (v, alpha) = self.composite_16(false);
            return (rounded(self.w, self.h, &v), alpha);
        }
        self.composite_region(active_override, self.full())
    }

    /// `composite_rgba` of the rectangle `r` only.
    pub fn composite_region(&self, active_override: Option<&Image>, r: Rect) -> (Image, Mask) {
        let acc = self.composite_acc(active_override, r, false);
        let mut rgb = Image::new(r.w, r.h, [0, 0, 0]);
        let mut alpha = Mask::empty(r.w, r.h);
        for_rows(&mut rgb.px, r.w, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let c = acc[y * r.w + x];
                let a = c[3].clamp(0.0, 1.0);
                if a > 0.0 {
                    *p = [0, 1, 2].map(|k| ((c[k] / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                }
            }
        });
        for_rows(&mut alpha.data, r.w, |y, row| {
            for (x, v) in row.iter_mut().enumerate() {
                *v = (acc[y * r.w + x][3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        });
        (rgb, alpha)
    }

    /// Premultiplied color and coverage of every visible layer, 0..1;
    /// `deep`: 16-bit layers contribute their fractions (L-110).
    fn composite_acc(&self, active_override: Option<&Image>, r: Rect, deep: bool) -> Vec<[f32; 4]> {
        let lut = unit_lut();
        let n = r.w * r.h;
        let mut acc = vec![[0f32; 4]; n];
        let top = self.layers.iter().map(|l| l.depth).min().unwrap_or(0);
        self.composite_level(
            &mut acc,
            0,
            self.layers.len(),
            top,
            active_override,
            r,
            lut,
            deep,
        );
        acc
    }

    /// L-114, L-121: every pixel layer (not text) 8-bit, 16-bit or float;
    /// whether any layer changed depth. Light above white going to 8 or 16
    /// bits is cut at white.
    pub fn set_bits(&mut self, to: crate::depth::Bits) -> bool {
        use crate::depth::{Bits, Deep, Light};
        let mut changed = false;
        for l in &mut self.layers {
            let l = &mut **l;
            if l.text.is_some() || !l.is_pixels() {
                continue;
            }
            let was = l.bits();
            if was == to {
                continue;
            }
            let Content::Pixels { img, .. } = &mut l.content else {
                continue;
            };
            match to {
                Bits::B8 => {
                    l.deep = None;
                    l.light = None;
                }
                Bits::B16 => {
                    l.deep = Some(match l.light.take().filter(|d| d.matches(img)) {
                        Some(light) => {
                            let (i, d) = Deep::from_u16(img.w, img.h, &light.to_u16());
                            *img = i;
                            d
                        }
                        None => Deep::exact(img),
                    });
                }
                Bits::B32 => {
                    l.light = Some(match l.deep.take().filter(|d| d.matches(img)) {
                        Some(d) => Light::from_deep(img, &d),
                        None => Light::exact(img),
                    });
                }
            }
            changed = true;
        }
        changed
    }

    /// L-114: the depth every pixel layer has (not text), `None` with a
    /// mix.
    pub fn bits_mode(&self) -> Option<crate::depth::Bits> {
        let mut seen = self
            .layers
            .iter()
            .filter(|l| l.is_pixels() && l.text.is_none())
            .map(|l| l.bits());
        let first = seen.next()?;
        seen.all(|d| d == first).then_some(first)
    }

    /// L-114: [`Stack::bits_mode`] as it was asked before floats: all 16-bit
    /// (`Some(true)`) or all 8-bit.
    pub fn deep_mode(&self) -> Option<bool> {
        match self.bits_mode()? {
            crate::depth::Bits::B8 => Some(false),
            crate::depth::Bits::B16 => Some(true),
            crate::depth::Bits::B32 => None,
        }
    }

    /// L-114 with two depths, as before (tests and callers of 16 bits).
    pub fn set_deep(&mut self, deep: bool) -> bool {
        self.set_bits(if deep {
            crate::depth::Bits::B16
        } else {
            crate::depth::Bits::B8
        })
    }

    /// L-120: does any layer hold light?
    pub fn has_light(&self) -> bool {
        self.layers.iter().any(|l| l.light().is_some())
    }

    /// The visible result as straight color and coverage, with the fractions
    /// when any layer holds 16 bits (L-113), or the light when any holds
    /// light (L-123).
    pub fn composite_with_depth(
        &self,
    ) -> (
        Image,
        Mask,
        Option<crate::depth::Deep>,
        Option<crate::depth::Light>,
    ) {
        if self.has_light() {
            let (v, alpha) = self.composite_light(false);
            let (img, light) = crate::depth::Light::from_samples(self.w, self.h, v);
            return (img, alpha, None, Some(light));
        }
        if !self.is_deep() {
            let (rgb, alpha) = self.composite_rgba(None);
            return (rgb, alpha, None, None);
        }
        let (v, alpha) = self.composite_16(false);
        let (img, deep) = crate::depth::Deep::from_u16(self.w, self.h, &v);
        (img, alpha, Some(deep), None)
    }

    /// L-123: the visible result as light, straight color and coverage
    /// (over white where the picture is transparent, when `over_white`).
    pub fn composite_light(&self, over_white: bool) -> (Vec<crate::depth::RgbLight>, Mask) {
        let r = self.full();
        let acc = self.composite_acc(None, r, true);
        let mut rgb = vec![[half::f16::ZERO; 3]; acc.len()];
        let mut alpha = Mask::empty(r.w, r.h);
        for_rows(&mut rgb, r.w, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let c = acc[y * r.w + x];
                let a = c[3].clamp(0.0, 1.0);
                *p = [0, 1, 2].map(|k| {
                    let e = if over_white {
                        c[k] + (1.0 - a)
                    } else if a > 0.0 {
                        c[k] / a
                    } else {
                        0.0
                    };
                    half::f16::from_f32(crate::depth::decode(e.max(0.0)))
                });
            }
        });
        for_rows(&mut alpha.data, r.w, |y, row| {
            for (x, v) in row.iter_mut().enumerate() {
                *v = (acc[y * r.w + x][3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        });
        (rgb, alpha)
    }

    /// L-110: does any layer hold 16 bits?
    pub fn is_deep(&self) -> bool {
        self.layers.iter().any(|l| l.is_deep())
    }

    /// L-113: the visible result at 16 bits, straight color and coverage
    /// (color over white where the picture is transparent, when `over_white`).
    pub fn composite_16(&self, over_white: bool) -> (Vec<crate::depth::Rgb16>, Mask) {
        let r = self.full();
        let acc = self.composite_acc(None, r, true);
        let mut rgb = vec![[0u16; 3]; acc.len()];
        let mut alpha = Mask::empty(r.w, r.h);
        for_rows(&mut rgb, r.w, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let c = acc[y * r.w + x];
                let a = c[3].clamp(0.0, 1.0);
                *p = [0, 1, 2].map(|k| {
                    let v = if over_white {
                        c[k] + (1.0 - a)
                    } else if a > 0.0 {
                        c[k] / a
                    } else {
                        0.0
                    };
                    (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
                });
            }
        });
        for_rows(&mut alpha.data, r.w, |y, row| {
            for (x, v) in row.iter_mut().enumerate() {
                *v = (acc[y * r.w + x][3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        });
        (rgb, alpha)
    }

    /// L-100: the siblings at `depth` among positions `lo..hi`, bottom to
    /// top, onto `acc`: each a layer, or a group with its contents; L-19:
    /// a base and the siblings clipped to it as one clipping group.
    #[allow(clippy::too_many_arguments)]
    fn composite_level(
        &self,
        acc: &mut [[f32; 4]],
        lo: usize,
        hi: usize,
        depth: u8,
        active_override: Option<&Image>,
        r: Rect,
        lut: [f32; 256],
        deep: bool,
    ) {
        // The units: (bottom, top), the top at this depth.
        let mut units = Vec::new();
        let mut i = lo;
        while i < hi {
            let mut t = i;
            while t + 1 < hi && self.layers[t].depth > depth {
                t += 1;
            }
            units.push((i, t));
            i = t + 1;
        }
        let mut u = 0;
        while u < units.len() {
            let mut end = u + 1;
            while end < units.len() && self.layers[units[end].1].clipped {
                end += 1;
            }
            let (bs, bt) = units[u];
            let base = &self.layers[bt];
            if end == u + 1 || base.is_adjustment() {
                for &(s, t) in &units[u..end] {
                    let l = &self.layers[t];
                    if l.visible && l.opacity > 0 {
                        let op = l.opacity.min(100) as f32 / 100.0;
                        self.draw_unit(
                            acc,
                            s,
                            t,
                            active_override,
                            r,
                            lut,
                            deep,
                            l.blend,
                            op,
                            false,
                            None,
                        );
                    }
                }
            } else if base.visible && base.opacity > 0 {
                // The base alone, then each clipped sibling over its color
                // only, then the base's interior effects over them (L-140),
                // then its shadows and glows onto what is below and the
                // group over them in the base's mode and opacity
                // (Photoshop).
                let n = r.w * r.h;
                let mut g = vec![[0f32; 4]; n];
                let mut split = BaseEffects::default();
                self.draw_unit(
                    &mut g,
                    bs,
                    bt,
                    active_override,
                    r,
                    lut,
                    deep,
                    BlendMode::Normal,
                    1.0,
                    false,
                    Some(&mut split),
                );
                for &(s, t) in &units[u + 1..end] {
                    let l = &self.layers[t];
                    if l.visible && l.opacity > 0 {
                        let op = l.opacity.min(100) as f32 / 100.0;
                        self.draw_unit(
                            &mut g,
                            s,
                            t,
                            active_override,
                            r,
                            lut,
                            deep,
                            l.blend,
                            op,
                            true,
                            None,
                        );
                    }
                }
                for e in &split.late {
                    self.put_effect(&mut g, e, r, 1.0, true);
                }
                let op = base.opacity.min(100) as f32 / 100.0;
                for e in &split.below {
                    self.put_effect(acc, e, r, op, false);
                }
                let mode = if base.blend == BlendMode::PassThrough {
                    BlendMode::Normal
                } else {
                    base.blend
                };
                for (px, q) in acc.iter_mut().zip(&g) {
                    if q[3] <= 0.0 {
                        continue;
                    }
                    let s = [q[0] / q[3], q[1] / q[3], q[2] / q[3]];
                    composite_px(px, s, q[3] * op, mode);
                }
            }
            u = end;
        }
    }

    /// A unit (a layer, or the group topped at `t` with its contents from
    /// `s`) drawn into `acc` in `mode` at `op` (`keep`: color only, L-19).
    #[allow(clippy::too_many_arguments)]
    fn draw_unit(
        &self,
        acc: &mut [[f32; 4]],
        s: usize,
        t: usize,
        active_override: Option<&Image>,
        r: Rect,
        lut: [f32; 256],
        deep: bool,
        mode: BlendMode,
        op: f32,
        keep: bool,
        mut split: Option<&mut BaseEffects>,
    ) {
        let g = &self.layers[t];
        // L-140: a layer with styles: the styles below it onto what is below,
        // then the layer in its mode, then the styles above it, each style
        // in its own blend mode and opacity times the layer's (as Photoshop
        // draws them, and as separate layers would).
        // A clipped layer (`keep`) clips its styles too: they change the color
        // where the base shows and never the coverage. `split` takes a
        // base's effects below it, drawn under its clipping group, and its
        // interior effects, drawn over its clipped layers.
        if !g.is_adjustment() && g.styles.iter().any(|st| st.enabled) {
            let full = self.full();
            let mut own = vec![[0f32; 4]; self.w * self.h];
            self.draw_unit_plain(
                &mut own,
                s,
                t,
                active_override,
                full,
                lut,
                deep,
                BlendMode::Normal,
                1.0,
                false,
            );
            let solid: Option<Vec<f32>> = match &g.content {
                Content::Pixels { alpha, .. } => {
                    Some(alpha.data.iter().map(|v| *v as f32 / 255.0).collect())
                }
                _ => None,
            };
            let effects = self.effects_of(&own, solid.as_deref(), &g.styles);
            let mode = if mode == BlendMode::PassThrough {
                BlendMode::Normal
            } else {
                mode
            };
            let (below, above): (Vec<_>, Vec<_>) = effects.into_iter().partition(|e| !e.above);
            for e in below {
                match split.as_deref_mut() {
                    Some(b) => b.below.push(e),
                    None => self.put_effect(acc, &e, r, op, keep),
                }
            }
            for y in 0..r.h {
                for x in 0..r.w {
                    let q = own[(r.y + y) * self.w + r.x + x];
                    if q[3] > 0.0 {
                        let sc = [q[0] / q[3], q[1] / q[3], q[2] / q[3]];
                        put_px(&mut acc[y * r.w + x], sc, q[3] * op, mode, keep);
                    }
                }
            }
            for e in above {
                match split.as_deref_mut() {
                    Some(b) if e.interior() => b.late.push(e),
                    _ => self.put_effect(acc, &e, r, op, keep),
                }
            }
            return;
        }
        self.draw_unit_plain(acc, s, t, active_override, r, lut, deep, mode, op, keep);
    }

    /// One drawn style onto `acc` in its blend mode at its opacity times
    /// `op` (`keep`: color only, L-19).
    fn put_effect(
        &self,
        acc: &mut [[f32; 4]],
        e: &crate::formats::psd_style::EffectLayer,
        r: Rect,
        op: f32,
        keep: bool,
    ) {
        for y in 0..r.h {
            for x in 0..r.w {
                let i = (r.y + y) * self.w + r.x + x;
                let a = e.alpha.data[i] as f32 / 255.0 * e.opacity * op;
                if a > 0.0 {
                    let c = e.img.px[i];
                    put_px(
                        &mut acc[y * r.w + x],
                        [
                            c[0] as f32 / 255.0,
                            c[1] as f32 / 255.0,
                            c[2] as f32 / 255.0,
                        ],
                        a,
                        e.blend,
                        keep,
                    );
                }
            }
        }
    }

    /// The styles of a layer drawn from `own` (premultiplied, the layer
    /// alone): below it first, then above it (L-141).
    fn effects_of(
        &self,
        own: &[[f32; 4]],
        solid: Option<&[f32]>,
        styles: &[super::styles::LayerStyle],
    ) -> Vec<crate::formats::psd_style::EffectLayer> {
        let (w, h) = (self.w, self.h);
        let cover: Vec<f32> = own.iter().map(|p| p[3]).collect();
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for (i, a) in cover.iter().enumerate() {
            if *a > 0.0 {
                let (x, y) = (i % w, i / w);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
        if x1 <= x0 {
            return Vec::new();
        }
        let bounds = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
        super::style_draw::render(styles, &cover, solid, w, h, bounds)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_unit_plain(
        &self,
        acc: &mut [[f32; 4]],
        s: usize,
        t: usize,
        active_override: Option<&Image>,
        r: Rect,
        lut: [f32; 256],
        deep: bool,
        mode: BlendMode,
        op: f32,
        keep: bool,
    ) {
        let g = &self.layers[t];
        if !g.is_group() {
            let mode = if mode == BlendMode::PassThrough {
                BlendMode::Normal
            } else {
                mode
            };
            self.draw(acc, t, active_override, r, lut, deep, mode, op, keep);
            return;
        }
        let inner = g.depth + 1;
        let mask = g.mask.as_ref();
        let k = |i: usize| -> f32 {
            let (x, y) = (i % r.w, i / r.w);
            op * mask.map_or(1.0, |m| lut[m.data[(r.y + y) * self.w + r.x + x] as usize])
        };
        if mode == BlendMode::PassThrough && !keep {
            // L-100: the contents straight onto what is below, then faded
            // back toward it by the group's opacity and mask.
            let before = (op < 1.0 || mask.is_some()).then(|| acc.to_vec());
            self.composite_level(acc, s, t, inner, active_override, r, lut, deep);
            if let Some(before) = before {
                for (i, (px, b)) in acc.iter_mut().zip(&before).enumerate() {
                    let f = k(i);
                    for c in 0..4 {
                        px[c] = b[c] + (px[c] - b[c]) * f;
                    }
                }
            }
            return;
        }
        // Normal (or another mode): the group drawn on its own, then onto
        // what is below in its mode, opacity and mask.
        let mut own = vec![[0f32; 4]; r.w * r.h];
        self.composite_level(&mut own, s, t, inner, active_override, r, lut, deep);
        let mode = if mode == BlendMode::PassThrough {
            BlendMode::Normal
        } else {
            mode
        };
        for (i, (px, q)) in acc.iter_mut().zip(&own).enumerate() {
            if q[3] <= 0.0 {
                continue;
            }
            let a_s = q[3] * k(i);
            if a_s <= 0.0 {
                continue;
            }
            let sc = [q[0] / q[3], q[1] / q[3], q[2] / q[3]];
            if keep {
                let a = px[3];
                if a <= 0.0 {
                    continue;
                }
                let b = [px[0] / a, px[1] / a, px[2] / a];
                let m = blend_f(mode, b, sc);
                for c in 0..3 {
                    px[c] = (b[c] + (m[c] - b[c]) * a_s) * a;
                }
            } else {
                composite_px(px, sc, a_s, mode);
            }
        }
    }

    /// Draws layer `li` into `acc` (premultiplied) in `mode` at opacity
    /// `op`; `keep` (a clipped layer, L-19): it changes the color under it
    /// and never the coverage, so it shows only where the base does.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        acc: &mut [[f32; 4]],
        li: usize,
        active_override: Option<&Image>,
        r: Rect,
        lut: [f32; 256],
        deep: bool,
        mode: BlendMode,
        op: f32,
        keep: bool,
    ) {
        let layer = &self.layers[li];
        let mask = layer.mask.as_ref();
        match &layer.content {
            Content::Pixels { img, alpha } => {
                let (img, fractions, light) = match active_override {
                    Some(o) if li == self.active && o.w == self.w && o.h == self.h => {
                        (o, None, None)
                    }
                    _ => (
                        img,
                        layer.fractions().filter(|_| deep),
                        layer.light().filter(|_| deep),
                    ),
                };
                let fractions = fractions.map(|d| &d.lo);
                let light = light.map(|d| &d.px);
                for_rows(acc, r.w, |y, row| {
                    let base = (r.y + y) * self.w + r.x;
                    for (x, px) in row.iter_mut().enumerate() {
                        let i = base + x;
                        let mut a_s = lut[alpha.data[i] as usize] * op;
                        if let Some(m) = mask {
                            a_s *= lut[m.data[i] as usize];
                        }
                        if a_s <= 0.0 {
                            continue;
                        }
                        let p = img.px[i];
                        let s = match (fractions, light) {
                            // L-123: light, encoded with the curve carried
                            // on above white.
                            (_, Some(lp)) => {
                                lp[i].map(|v| crate::depth::encode(v.to_f32().max(0.0)))
                            }
                            // L-110: a 16-bit layer's samples to the last bit.
                            (Some(lo), None) => [0, 1, 2]
                                .map(|c| crate::depth::level(p[c], lo[i][c]) * (1.0 / 255.0)),
                            (None, None) => {
                                [lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]]
                            }
                        };
                        if keep {
                            let a = px[3];
                            if a <= 0.0 {
                                continue;
                            }
                            let b = [px[0] / a, px[1] / a, px[2] / a];
                            let m = blend_f(mode, b, s);
                            for c in 0..3 {
                                px[c] = (b[c] + (m[c] - b[c]) * a_s) * a;
                            }
                        } else {
                            composite_px(px, s, a_s, mode);
                        }
                    }
                });
            }
            // Drawn as a whole by `draw_unit` (L-100).
            Content::Group => {}
            Content::Adjustment { op: name, params } => {
                let Some(operation) = catalog::find(name) else {
                    return;
                };
                // What is below, as an image (straight color); for a 16-bit
                // stack, with the fractions (L-110).
                let mut below = Image::new(r.w, r.h, [0, 0, 0]);
                let mut below_lo = deep.then(|| vec![[crate::depth::EXACT; 3]; r.w * r.h]);
                for (i, p) in below.px.iter_mut().enumerate() {
                    let c = acc[i];
                    if c[3] > 0.0 {
                        let x = [0, 1, 2].map(|k| (c[k] / c[3]).clamp(0.0, 1.0) * 255.0);
                        match below_lo.as_mut() {
                            Some(lo) => {
                                for k in 0..3 {
                                    (p[k], lo[i][k]) = crate::depth::from_level(x[k]);
                                }
                            }
                            None => *p = x.map(|v| (v + 0.5) as u8),
                        }
                    }
                }
                let adjusted_lo;
                let adjusted = match below_lo {
                    Some(lo) => {
                        let d = crate::depth::Deep::new(&below, lo);
                        let at = cached_run(operation, params, &below);
                        let near = cached_run(operation, params, &crate::depth::neighbor(&below));
                        let (Some(at), Some(near)) = (at, near) else {
                            return;
                        };
                        if (at.w, at.h) != (r.w, r.h) || (near.w, near.h) != (r.w, r.h) {
                            return;
                        }
                        let (img, deep) = d.merge(&at, &near);
                        adjusted_lo = Some(deep.lo);
                        img
                    }
                    None => {
                        adjusted_lo = None;
                        let Some(adjusted) = cached_run(operation, params, &below) else {
                            return;
                        };
                        adjusted
                    }
                };
                if (adjusted.w, adjusted.h) != (r.w, r.h) {
                    return;
                }
                // The adjusted color replaces what is below where the layer
                // shows; coverage stays.
                for_rows(acc, r.w, |y, row| {
                    let base = (r.y + y) * self.w + r.x;
                    for (x, px) in row.iter_mut().enumerate() {
                        if px[3] <= 0.0 {
                            continue;
                        }
                        let mut k = op;
                        if let Some(m) = mask {
                            k *= lut[m.data[base + x] as usize];
                        }
                        if k <= 0.0 {
                            continue;
                        }
                        let a = px[3];
                        let b = [px[0] / a, px[1] / a, px[2] / a];
                        let j = y * r.w + x;
                        let p = adjusted.px[j];
                        let s = match &adjusted_lo {
                            Some(lo) => [0, 1, 2]
                                .map(|c| crate::depth::level(p[c], lo[j][c]) * (1.0 / 255.0)),
                            None => [lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]],
                        };
                        let m = blend_f(mode, b, s);
                        for c in 0..3 {
                            px[c] = (b[c] + (m[c] - b[c]) * k) * a;
                        }
                    }
                });
            }
        }
    }

    /// The bounds of the active pixel layer's visible content, if any.
    pub fn active_bounds(&self) -> Option<Rect> {
        match &self.active_layer().content {
            Content::Pixels { alpha, .. } => catalog::mask_bounds(alpha),
            Content::Adjustment { .. } | Content::Group => None,
        }
    }
}

/// Painting on a partly transparent layer (see `Stack::paint_alpha`):
/// `img`/`alpha` are the layer; `before`, `after` and the weights `w` cover
/// the rectangle at `at`.
pub fn paint_alpha(
    img: &mut Image,
    alpha: &mut Mask,
    before: &Image,
    after: &Image,
    w: &Mask,
    at: (usize, usize),
) -> bool {
    let mut changed = false;
    for y in 0..w.h {
        for x in 0..w.w {
            let c = w.data[y * w.w + x] as f32 / 255.0;
            if c <= 0.0 {
                continue;
            }
            let i = (at.1 + y) * img.w + at.0 + x;
            let a0 = alpha.data[i] as f32 / 255.0;
            if a0 >= 1.0 {
                continue;
            }
            let a1 = a0 + c * (1.0 - a0);
            let (b, r) = (before.get(x, y), after.get(x, y));
            // after = before·(1−c) + laid·c  ⇒  laid.
            let mut px = [0u8; 3];
            for ch in 0..3 {
                let bf = b[ch] as f32;
                let laid = ((r[ch] as f32 - bf * (1.0 - c)) / c).clamp(0.0, 255.0);
                px[ch] = ((laid * c + bf * a0 * (1.0 - c)) / a1)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            let a_new = (a1 * 255.0).round() as u8;
            changed |= img.px[i] != px || alpha.data[i] != a_new;
            img.px[i] = px;
            alpha.data[i] = a_new;
        }
    }
    changed
}

/// A geometric change of one image: `(image, color for uncovered areas
/// or None for the operation's own)` → the changed image.
pub type GeometryFn<'a> = dyn Fn(&Image, Option<[u8; 3]>) -> Result<Image, String> + 'a;

/// Something done to the layer stack (other than editing pixels).
#[derive(Clone, Debug)]
pub enum LayerCmd {
    New,
    Duplicate,
    Delete,
    MoveUp,
    MoveDown,
    /// L-13 (drag): the active layer to this position (from the
    /// bottom; past the top is the top); it stays active.
    MoveTo(usize),
    /// L-10 (paste, as Photoshop's): a new pixel layer directly above the
    /// active one, holding `img` where `alpha` covers; active. The same
    /// stack change as New layer (spec/Layers.agda `new-layer`).
    Paste {
        img: Image,
        alpha: Mask,
    },
    MergeDown,
    Flatten,
    /// Make the layer at this position (from the bottom) active.
    Select(usize),
    /// Show or hide the layer at this position.
    Toggle(usize),
    Rename(String),
    /// 0..=100 %.
    Opacity(u8),
    Blend(BlendMode),
    /// An adjustment layer above the active one.
    AddAdjustment {
        op: &'static str,
        params: Map<String, Value>,
    },
    /// Change the active adjustment layer's parameters.
    SetAdjustment(Map<String, Value>),
    /// A mask from the selection (or showing everything with none).
    MaskFromSelection,
    DeleteMask,
    InvertMask,
    /// Matches the active layer's colors to the layers below, around it
    /// (strength 0..100).
    MatchBelow(u8),
    /// Refines the active layer's mask edges to follow the picture
    /// (radius in pixels), only inside the selection when there is one.
    RefineMask(u8),
    /// Makes the mask's soft edges harder (a steeper fall-off between
    /// hidden and shown), only inside the selection when there is one.
    HardenMask,
    /// One of your looks: its adjustments as adjustment layers above the
    /// active one, in order (one history step).
    AddLook {
        name: String,
        steps: Vec<(&'static str, Map<String, Value>)>,
    },
    /// A text layer above the active one.
    NewText(crate::text::TextSpec),
    /// New text, font, color or place for the active text layer.
    SetText(crate::text::TextSpec),
    /// Moves the active layer (its pixels or text, and its mask) by
    /// (dx, dy) pixels.
    Offset(i64, i64),
    /// L-61 (move-tool.md M-7 to M-14): the active layer scaled, turned
    /// and moved about its content's center, resampled once; with a
    /// selection on a pixel layer, the selected pixels only (M-11).
    Transform(Affine),
    /// L-18: one lock of the active layer on or off (no History step).
    Lock(LockKind),
    /// L-19: Create / Release clipping mask on the active layer.
    Clip,
    /// L-100: Group (Ctrl+G) the active layer or group.
    Group,
    /// L-101: Ungroup (Shift+Ctrl+G), or Delete › group only.
    Ungroup,
    /// L-102: the group at this position opened or closed in Layers (no
    /// History step).
    Fold(usize),
    /// L-114: Image › Mode: every pixel layer 16-bit (`true`) or 8-bit.
    SetBits(crate::depth::Bits),
    /// L-131: one more layer style on the active layer (one of each kind).
    AddStyle(super::styles::StyleKind),
    /// L-132: the style of this one's kind replaced by it (its settings, or
    /// whether it is shown).
    EditStyle(super::styles::LayerStyle),
    /// L-133: the style of this kind taken off.
    RemoveStyle(super::styles::StyleKind),
    /// L-134: no styles left.
    ClearStyles,
    /// L-135: the copied layer's styles replace the active layer's.
    PasteStyles(Vec<super::styles::LayerStyle>),
    /// A generated picture (docs/requirements/assistant.md, AS-30;
    /// spec/Layers.agda L-90): `img` with coverage `alpha`, placed with
    /// its top left at `at`, as a pixel layer above the active one with a
    /// mask from the selection (showing all without one). `prompt` names
    /// the layer and the step.
    Place {
        img: Image,
        alpha: Mask,
        at: (usize, usize),
        prompt: String,
    },
}

impl LayerCmd {
    /// Is it a history step when it changes something? (spec/Layers.agda:
    /// selecting and showing/hiding are not.)
    pub fn is_step(&self) -> bool {
        !matches!(
            self,
            LayerCmd::Select(_) | LayerCmd::Toggle(_) | LayerCmd::Lock(_) | LayerCmd::Fold(_)
        )
    }

    pub fn label(&self) -> String {
        match self {
            LayerCmd::New => crate::i18n::n_("New layer").into(),
            LayerCmd::Paste { .. } => crate::i18n::n_("Paste").into(),
            LayerCmd::Duplicate => crate::i18n::n_("Duplicate layer").into(),
            LayerCmd::Delete => crate::i18n::n_("Delete layer").into(),
            LayerCmd::MoveUp | LayerCmd::MoveDown | LayerCmd::MoveTo(_) => {
                crate::i18n::n_("Layer order").into()
            }
            LayerCmd::MergeDown => crate::i18n::n_("Merge down").into(),
            LayerCmd::Flatten => crate::i18n::n_("Flatten image").into(),
            LayerCmd::Select(_) => crate::i18n::n_("Select layer").into(),
            LayerCmd::Toggle(_) => crate::i18n::n_("Layer visibility").into(),
            LayerCmd::Rename(_) => crate::i18n::n_("Rename layer").into(),
            LayerCmd::Opacity(_) => crate::i18n::n_("Layer opacity").into(),
            LayerCmd::Blend(_) => crate::i18n::n_("Blend mode").into(),
            LayerCmd::AddAdjustment { op, .. } => {
                format!(
                    "{}: {}",
                    crate::i18n::n_("New adjustment layer"),
                    catalog::find(op).map_or(*op, |o| o.title)
                )
            }
            LayerCmd::SetAdjustment(_) => crate::i18n::n_("Adjustment").into(),
            LayerCmd::MaskFromSelection => crate::i18n::n_("Add layer mask").into(),
            LayerCmd::DeleteMask => crate::i18n::n_("Delete layer mask").into(),
            LayerCmd::InvertMask => crate::i18n::n_("Invert layer mask").into(),
            LayerCmd::MatchBelow(_) => crate::i18n::n_("Match colors").into(),
            LayerCmd::RefineMask(_) => crate::i18n::n_("Refine mask edge").into(),
            LayerCmd::HardenMask => crate::i18n::n_("Harden mask edge").into(),
            LayerCmd::AddLook { name, .. } => format!("{}: {name}", crate::i18n::n_("Look")),
            LayerCmd::NewText(_) => crate::i18n::n_("New text layer").into(),
            LayerCmd::SetText(_) => crate::i18n::n_("Edit text").into(),
            LayerCmd::Offset(..) => crate::i18n::n_("Move layer").into(),
            LayerCmd::Transform(t) if t.shape() == Shape::Moved => {
                crate::i18n::n_("Move layer").into()
            }
            LayerCmd::Transform(_) => crate::i18n::n_("Transform layer").into(),
            LayerCmd::Place { prompt, .. } => {
                format!("{}: {}", crate::i18n::n_("Generate"), short(prompt))
            }
            LayerCmd::Lock(k) => k.title().into(),
            LayerCmd::Clip => crate::i18n::n_("Clipping mask").into(),
            LayerCmd::Group => crate::i18n::n_("Group layers").into(),
            LayerCmd::Ungroup => crate::i18n::n_("Ungroup layers").into(),
            LayerCmd::Fold(_) => crate::i18n::n_("Open or close group").into(),
            LayerCmd::AddStyle(_) => crate::i18n::n_("Add layer style").into(),
            LayerCmd::EditStyle(_) => crate::i18n::n_("Change layer style").into(),
            LayerCmd::RemoveStyle(_) => crate::i18n::n_("Remove layer style").into(),
            LayerCmd::ClearStyles => crate::i18n::n_("Clear layer style").into(),
            LayerCmd::PasteStyles(_) => crate::i18n::n_("Paste layer style").into(),
            LayerCmd::SetBits(crate::depth::Bits::B32) => crate::i18n::n_("32 Bits/Channel").into(),
            LayerCmd::SetBits(crate::depth::Bits::B16) => crate::i18n::n_("16 Bits/Channel").into(),
            LayerCmd::SetBits(crate::depth::Bits::B8) => crate::i18n::n_("8 Bits/Channel").into(),
        }
    }
}

/// The first words of a prompt, for a name.
pub fn short(prompt: &str) -> String {
    let p = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if p.chars().count() <= 40 {
        p
    } else {
        format!("{}…", p.chars().take(39).collect::<String>().trim_end())
    }
}

/// L-130: only pixel, text and group layers have styles.
const NO_STYLES_ON_ADJUSTMENTS: &str = "adjustment layers have no layer styles";

impl Stack {
    /// The active layer, which must be able to have styles (L-130).
    fn styled_layer(&mut self) -> Result<&mut Layer, String> {
        let l = self.active_layer_mut();
        if l.is_adjustment() {
            return Err(crate::i18n::en_args(NO_STYLES_ON_ADJUSTMENTS, &[]));
        }
        Ok(l)
    }

    /// L-131: one more style, of a kind the layer does not have yet; in the
    /// order the kinds are drawn in.
    pub fn add_style(&mut self, kind: super::styles::StyleKind) -> Result<bool, String> {
        let l = self.styled_layer()?;
        if l.styles.iter().any(|s| s.kind == kind) {
            return Err(crate::i18n::en_args(
                "the layer has this style already",
                &[],
            ));
        }
        l.styles.push(super::styles::LayerStyle::new(kind));
        super::styles::in_drawing_order(&mut l.styles);
        Ok(true)
    }

    /// L-132: the style of this kind replaced; whether it changed.
    pub fn edit_style(&mut self, style: &super::styles::LayerStyle) -> Result<bool, String> {
        let l = self.styled_layer()?;
        let Some(slot) = l.styles.iter_mut().find(|s| s.kind == style.kind) else {
            return Err(crate::i18n::en_args("the layer has no such style", &[]));
        };
        let changed = *slot != *style;
        *slot = style.clone();
        Ok(changed)
    }

    /// L-133: a style taken off.
    pub fn remove_style(&mut self, kind: super::styles::StyleKind) -> Result<bool, String> {
        let l = self.styled_layer()?;
        let before = l.styles.len();
        l.styles.retain(|s| s.kind != kind);
        if l.styles.len() == before {
            return Err(crate::i18n::en_args("the layer has no such style", &[]));
        }
        Ok(true)
    }

    /// L-134: no styles left; whether there were any.
    pub fn clear_styles(&mut self) -> Result<bool, String> {
        let l = self.styled_layer()?;
        let had = !l.styles.is_empty();
        l.styles.clear();
        Ok(had)
    }

    /// L-135: the copied styles replace the layer's (one of each kind, in
    /// drawing order); whether they differ.
    pub fn paste_styles(&mut self, copied: &[super::styles::LayerStyle]) -> Result<bool, String> {
        let l = self.styled_layer()?;
        let new = super::styles::one_of_each(copied);
        let changed = l.styles != new;
        l.styles = new;
        Ok(changed)
    }

    /// L-18 (spec/Layers.agda): why the active layer's locks refuse `cmd`,
    /// if they do. Lock all protects the whole layer, so deleting it and
    /// merging it down are refused too; duplicating, reordering, renaming,
    /// hiding, grouping, clipping, flattening and new layers never are.
    pub fn refused(&self, cmd: &LayerCmd) -> Option<&'static str> {
        // L-100: a group's locks hold for everything inside it.
        let l = self.active_locks();
        match cmd {
            LayerCmd::Opacity(_)
            | LayerCmd::Blend(_)
            | LayerCmd::SetAdjustment(_)
            | LayerCmd::MaskFromSelection
            | LayerCmd::DeleteMask
            | LayerCmd::InvertMask
            | LayerCmd::RefineMask(_)
            | LayerCmd::HardenMask
            | LayerCmd::SetText(_)
            | LayerCmd::Delete
            | LayerCmd::MergeDown
            | LayerCmd::AddStyle(_)
            | LayerCmd::EditStyle(_)
            | LayerCmd::RemoveStyle(_)
            | LayerCmd::ClearStyles
            | LayerCmd::PasteStyles(_)
                if l.all =>
            {
                Some(ALL_LOCKED)
            }
            LayerCmd::MatchBelow(_) if l.pixels() => Some(PIXELS_LOCKED),
            LayerCmd::Offset(..) | LayerCmd::Transform(_) if l.place() => Some(POSITION_LOCKED),
            // M-13: the image-pixels lock allows a move alone.
            LayerCmd::Transform(t) if l.pixels() && t.shape() != Shape::Moved => {
                Some(PIXELS_LOCKED_TRANSFORM)
            }
            // (A group merges into itself, L-100.)
            LayerCmd::MergeDown
                if !self.active_layer().is_group()
                    && self.active > 0
                    && self.layers[self.active - 1].lock.any() =>
            {
                Some(BELOW_LOCKED)
            }
            _ => None,
        }
    }

    /// Runs a layer command; returns whether anything changed. `selection`
    /// is the image's selection (for masks).
    pub fn apply_cmd(&mut self, cmd: &LayerCmd, selection: Option<&Mask>) -> Result<bool, String> {
        self.apply_cmd_sel(cmd, selection)
            .map(|(changed, _)| changed)
    }

    /// [`apply_cmd`](Self::apply_cmd), and the selection as the command
    /// leaves it when it moves it (M-11: a transform of selected pixels
    /// takes the selection along); `None` when it is unchanged.
    pub fn apply_cmd_sel(
        &mut self,
        cmd: &LayerCmd,
        selection: Option<&Mask>,
    ) -> Result<(bool, Option<Mask>), String> {
        if let Some(why) = self.refused(cmd) {
            return Err(why.into());
        }
        if let LayerCmd::Transform(t) = cmd {
            return self.transform_active(t, selection);
        }
        Ok((self.apply_plain(cmd, selection)?, None))
    }

    fn apply_plain(&mut self, cmd: &LayerCmd, selection: Option<&Mask>) -> Result<bool, String> {
        Ok(match cmd {
            LayerCmd::Transform(_) => unreachable!("transforms run through apply_cmd_sel"),
            LayerCmd::Lock(k) => self.active_layer_mut().toggle_lock(*k),
            LayerCmd::Clip => self.toggle_clip(),
            LayerCmd::Group => {
                let n = self.layers.iter().filter(|l| l.is_group()).count() + 1;
                self.group(crate::i18n::default_name("Group {n}", &[("n", &n)]))
            }
            LayerCmd::Ungroup => self.ungroup(),
            LayerCmd::Fold(k) => self.fold(*k),
            LayerCmd::SetBits(b) => self.set_bits(*b),
            LayerCmd::AddStyle(k) => self.add_style(*k)?,
            LayerCmd::EditStyle(s) => self.edit_style(s)?,
            LayerCmd::RemoveStyle(k) => self.remove_style(*k)?,
            LayerCmd::ClearStyles => self.clear_styles()?,
            LayerCmd::PasteStyles(v) => self.paste_styles(v)?,
            LayerCmd::New => self.new_layer(),
            LayerCmd::Paste { img, alpha } => self.paste_layer(img.clone(), alpha.clone()),
            LayerCmd::Duplicate => self.duplicate(),
            LayerCmd::Delete => self.delete(),
            LayerCmd::MoveUp => self.move_up(),
            LayerCmd::MoveDown => self.move_down(),
            LayerCmd::MoveTo(k) => self.move_to(*k),
            LayerCmd::MergeDown => self.merge_down(),
            LayerCmd::Flatten => self.flatten(),
            LayerCmd::Select(k) => {
                if *k >= self.layers.len() {
                    return Err(format!(
                        "there is no layer {k} (layers are 0..{})",
                        self.layers.len() - 1
                    ));
                }
                self.select(*k)
            }
            LayerCmd::Toggle(k) => {
                if *k >= self.layers.len() {
                    return Err(format!(
                        "there is no layer {k} (layers are 0..{})",
                        self.layers.len() - 1
                    ));
                }
                self.toggle(*k)
            }
            LayerCmd::Rename(name) => {
                let l = self.active_layer_mut();
                let changed = l.name != *name;
                l.name = name.clone();
                changed
            }
            LayerCmd::Opacity(o) => {
                let l = self.active_layer_mut();
                let o = (*o).min(100);
                let changed = l.opacity != o;
                l.opacity = o;
                changed
            }
            LayerCmd::Blend(b) => {
                // L-100: Pass Through is for groups.
                if *b == BlendMode::PassThrough && !self.active_layer().is_group() {
                    return Ok(false);
                }
                let l = self.active_layer_mut();
                let changed = l.blend != *b;
                l.blend = *b;
                changed
            }
            LayerCmd::AddAdjustment { op, params } => {
                let operation = catalog::find(op).ok_or(format!("unknown operation `{op}`"))?;
                if operation.reach != catalog::Reach::Pixels {
                    return Err(format!(
                        "{} changes the image's size; it cannot be an adjustment layer",
                        operation.title
                    ));
                }
                // As in Photoshop (Apply Image, Calculations): another
                // image is used once, not kept in a layer.
                if catalog::uses_other_images(operation) {
                    return Err(format!(
                        "{} works with another open image, so it cannot be an adjustment layer; apply it as an operation instead",
                        operation.title
                    ));
                }
                // Validate the parameters now rather than at every redraw.
                catalog::run(
                    operation,
                    params,
                    &Image::new(2, 2, [128, 128, 128]),
                    None,
                    &catalog::Images::new(),
                )?;
                {
                    self.new_adjustment(
                        operation.name,
                        &crate::i18n::default_text("operation", operation.title),
                        params.clone(),
                    );
                    // As in Photoshop: with a selection, the new adjustment
                    // applies inside it (its mask is the selection).
                    if let Some(m) = selection.filter(|m| (m.w, m.h) == (self.w, self.h)) {
                        self.active_layer_mut().mask = Some(m.clone());
                    }
                    true
                }
            }
            LayerCmd::NewText(spec) => {
                if spec.text.trim().is_empty() {
                    return Err(crate::i18n::en_args("give some text", &[]));
                }
                self.new_text(spec.clone())
            }
            LayerCmd::SetText(spec) => {
                let (w, h) = (self.w, self.h);
                let l = self.active_layer_mut();
                let Some(old) = l.text.clone() else {
                    return Err(crate::i18n::en_args(
                        "the active layer is not a text layer",
                        &[],
                    ));
                };
                if spec.text.trim().is_empty() {
                    return Err(crate::i18n::en_args("give some text", &[]));
                }
                if old == *spec {
                    return Ok(false);
                }
                // A name that followed the text keeps following it.
                if l.name == old.title() {
                    l.name = spec.title();
                }
                let (img, alpha) = crate::text::render(spec, w, h);
                l.content = Content::Pixels { img, alpha };
                l.text = Some(spec.clone());
                true
            }
            LayerCmd::Offset(dx, dy) => self.offset_active(*dx, *dy),
            LayerCmd::Place {
                img,
                alpha,
                at,
                prompt,
            } => {
                if (img.w, img.h) != (alpha.w, alpha.h) {
                    return Err("the picture and its coverage differ in size".into());
                }
                if at.0 >= self.w || at.1 >= self.h {
                    return Err(crate::i18n::en_args(
                        "the picture would be placed outside the image",
                        &[],
                    ));
                }
                let (w, h) = (self.w, self.h);
                // F-4: a generated picture is sRGB; into this one's space.
                let img = &crate::formats::icc::into_space(img.clone(), self.profile.as_ref());
                let mut px = Image::new(w, h, [255, 255, 255]);
                let mut cov = Mask::empty(w, h);
                for y in 0..img.h.min(h - at.1) {
                    for x in 0..img.w.min(w - at.0) {
                        px.set(at.0 + x, at.1 + y, img.get(x, y));
                        cov.data[(at.1 + y) * w + at.0 + x] = alpha.data[y * img.w + x];
                    }
                }
                // L-90: masked by the selection; showing all without one.
                let mask = match selection.filter(|m| (m.w, m.h) == (w, h)) {
                    Some(m) => m.clone(),
                    None => Mask::full(w, h),
                };
                let layer = Layer::from(LayerData {
                    styles: Vec::new(),
                    id: self.next,
                    name: crate::i18n::default_name(
                        "Generated: {prompt}",
                        &[("prompt", &short(prompt))],
                    ),
                    visible: true,
                    opacity: 100,
                    blend: BlendMode::Normal,
                    mask: Some(mask),
                    content: Content::Pixels {
                        img: px,
                        alpha: cov,
                    },
                    text: None,
                    lock: Default::default(),
                    clipped: false,
                    depth: 0,
                    expanded: true,
                    deep: None,
                    light: None,
                });
                self.push(layer);
                true
            }
            LayerCmd::AddLook { name, steps } => {
                let mut added = Vec::new();
                for (op, params) in steps {
                    let operation = catalog::find(op).ok_or(format!("unknown operation `{op}`"))?;
                    if !crate::engine::looks::suits_a_look(operation) {
                        return Err(crate::i18n::en_args(
                            "{title} can't be part of a look",
                            &[("title", &operation.title)],
                        ));
                    }
                    catalog::check(operation, params)?;
                    added.push((operation, params));
                }
                if added.is_empty() {
                    return Ok(false);
                }
                for (operation, params) in added {
                    let title = format!(
                        "{name} · {}",
                        crate::i18n::default_text("operation", operation.title)
                    );
                    self.new_adjustment(operation.name, &title, params.clone());
                    if let Some(m) = selection.filter(|m| (m.w, m.h) == (self.w, self.h)) {
                        self.active_layer_mut().mask = Some(m.clone());
                    }
                }
                true
            }
            LayerCmd::SetAdjustment(new) => match &mut self.active_layer_mut().content {
                Content::Adjustment { op, params } => {
                    let operation = catalog::find(op).ok_or("unknown operation")?;
                    catalog::run(
                        operation,
                        new,
                        &Image::new(2, 2, [128, 128, 128]),
                        None,
                        &catalog::Images::new(),
                    )?;
                    let changed = params != new;
                    *params = new.clone();
                    changed
                }
                Content::Pixels { .. } | Content::Group => {
                    return Err(crate::i18n::en_args(
                        "the active layer is not an adjustment layer",
                        &[],
                    ));
                }
            },
            LayerCmd::MaskFromSelection => {
                // L-40: a layer has one mask (Photoshop: unavailable then).
                if self.active_layer().mask.is_some() {
                    return Err(crate::i18n::en_args("this layer has a mask already", &[]));
                }
                let m = selection.cloned().unwrap_or_else(|| opaque(self.w, self.h));
                self.active_layer_mut().mask = Some(m);
                true
            }
            LayerCmd::DeleteMask => self.active_layer_mut().mask.take().is_some(),
            LayerCmd::InvertMask => match &mut self.active_layer_mut().mask {
                Some(m) => {
                    for v in &mut m.data {
                        *v = 255 - *v;
                    }
                    true
                }
                None => false,
            },
            LayerCmd::MatchBelow(strength) => self.match_below(*strength as f32 / 100.0)?,
            LayerCmd::RefineMask(radius) => {
                let Some(mask) = self.active_layer().mask.clone() else {
                    return Err(crate::i18n::en_args(
                        "refine mask: this layer has no mask",
                        &[],
                    ));
                };
                let picture = self.flattened();
                let refined =
                    crate::ops::develop::guided::refine_mask(&picture, &mask, *radius as usize);
                let refined = within(&mask, refined, selection);
                let changed = refined.data != mask.data;
                self.active_layer_mut().mask = Some(refined);
                changed
            }
            LayerCmd::HardenMask => {
                let Some(mask) = self.active_layer().mask.clone() else {
                    return Err(crate::i18n::en_args(
                        "harden mask: this layer has no mask",
                        &[],
                    ));
                };
                let harder = harden(&mask);
                let harder = within(&mask, harder, selection);
                let changed = harder.data != mask.data;
                self.active_layer_mut().mask = Some(harder);
                changed
            }
        })
    }

    /// The active pixel layer takes on the color and brightness of the
    /// layers below it, measured around where the layer has content.
    fn match_below(&mut self, strength: f32) -> Result<bool, String> {
        use crate::ops::develop::matching;
        if self.active == 0 {
            return Err(crate::i18n::en_args(
                "match colors: there are no layers below this one",
                &[],
            ));
        }
        let Content::Pixels { img, alpha } = &self.layers[self.active].content else {
            return Err(crate::i18n::en_args(
                "match colors works on a pixel layer",
                &[],
            ));
        };
        // The layer's own colors, by its coverage (and mask).
        let mut weight = alpha.clone();
        if let Some(m) = &self.layers[self.active].mask {
            for (w, v) in weight.data.iter_mut().zip(&m.data) {
                *w = ((*w as u32 * *v as u32) / 255) as u8;
            }
        }
        let Some(bounds) = catalog::mask_bounds(&weight) else {
            return Err(crate::i18n::en_args(
                "match colors: the layer is empty",
                &[],
            ));
        };
        let from = matching::stats(img, Some(&weight))
            .ok_or_else(|| crate::i18n::en_args("match colors: the layer is empty", &[]))?;
        // The scene below, around the layer's content (half its size more
        // on each side).
        let below = Stack {
            w: self.w,
            h: self.h,
            layers: self.layers[..self.active].to_vec(),
            active: 0,
            next: 0,
            metadata: Default::default(),
            profile: None,
        };
        let (scene, cover) = below.composite_rgba(None);
        let (mx, my) = (bounds.w / 2, bounds.h / 2);
        let (x0, y0) = (bounds.x.saturating_sub(mx), bounds.y.saturating_sub(my));
        let (x1, y1) = (
            (bounds.x + bounds.w + mx).min(self.w),
            (bounds.y + bounds.h + my).min(self.h),
        );
        let mut around = Mask::empty(self.w, self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * self.w + x;
                // The scene, not the element itself where it covers it.
                around.data[i] =
                    ((cover.data[i] as u32 * (255 - weight.data[i] as u32)) / 255) as u8;
            }
        }
        let to = matching::stats(&scene, Some(&around))
            .ok_or_else(|| crate::i18n::en_args("match colors: nothing below this layer", &[]))?;
        let out = matching::transfer(img, &from, &to, strength, true);
        let l = &mut *self.layers[self.active];
        let mut changed = false;
        if let Content::Pixels { img, .. } = &mut l.content
            && *img != out
        {
            l.deep = l.deep.as_ref().and_then(|d| d.after_edit(img, &out));
            l.light = l.light.as_ref().and_then(|d| d.after_edit(img, &out));
            *img = out;
            changed = true;
            // L-52: a text layer whose pixels change is pixels.
            l.text = None;
        }
        Ok(changed)
    }

    /// Applies a geometry operation (resize, rotate, crop) to every layer:
    /// pixels, transparency and masks.
    pub fn transform(
        &mut self,
        op: &catalog::Operation,
        params: &Map<String, Value>,
        selection: Option<&Mask>,
    ) -> Result<(), String> {
        let empty = catalog::Images::new();
        if op.name == "frame" {
            return self.add_frame(op, params);
        }
        if op.name == "frequency_separation" {
            return self.add_frequency_separation(op, params);
        }
        let params = &catalog::resolve_auto(op, params, &self.flattened())?;
        // The seams are found once on the whole picture and applied to every
        // layer, its transparency and its mask, so they stay together.
        if op.name == "content_aware_scale" {
            let args = catalog::Args::new(op, params, &empty)?;
            let plan = super::fx::seam_plan(&args, &self.flattened(), selection)?;
            return self.map_geometry(&|img, _| Ok(plan.apply(img)));
        }
        self.map_geometry_with(catalog::keeps_samples(op, params), &|img, bg| {
            let mut p = params.clone();
            // G-4: only a picture's colors are filled in; its transparency
            // and masks (given a background) are turned only.
            // With the fill on, they turn on the same grown canvas.
            if bg.is_some() && p.get("corners").and_then(Value::as_str) == Some("fill_in") {
                p.insert("corners".into(), Value::String("color".into()));
            }
            if let Some([r, g, b]) = bg
                && op.params.iter().any(|q| q.name == "background")
            {
                p.insert(
                    "background".into(),
                    Value::String(format!("#{r:02x}{g:02x}{b:02x}")),
                );
            }
            catalog::run(op, &p, img, selection, &empty)
        })
    }

    /// UX-369: Frequency separation: the active pixel layer becomes its
    /// blur (the colors and tones, "low frequency") and a layer above it
    /// holds the detail around middle gray in Linear light ("high
    /// frequency"), which gives the picture back as it was; each can be
    /// retouched alone.
    pub fn add_frequency_separation(
        &mut self,
        op: &catalog::Operation,
        params: &Map<String, Value>,
    ) -> Result<(), String> {
        let empty = catalog::Images::new();
        let a = catalog::Args::new(op, params, &empty)?;
        let radius = a.int("radius")?.max(1) as f32;
        if self.active_locks().pixels() {
            return Err(PIXELS_LOCKED.into());
        }
        let layer = self.active_layer();
        if layer.text.is_some() || !layer.is_pixels() {
            return Err(crate::i18n::en_args(
                "frequency separation works on a pixel layer: select one",
                &[],
            ));
        }
        if layer.fractions().is_some() || layer.light().is_some() {
            return Err(crate::i18n::en_args(
                "frequency separation works on 8-bit layers (Image › Mode › 8 Bits/Channel)",
                &[],
            ));
        }
        let name = layer.name.clone();
        let Content::Pixels { img, alpha } = &layer.content else {
            unreachable!("checked above")
        };
        let alpha = alpha.clone();
        // The colors under transparent pixels would run into the blur.
        let source = bleed_hidden(img, &alpha).unwrap_or_else(|| img.clone());
        let low = crate::ops::filters::gaussian_blur(&source, source.rect(), radius);
        // Linear light is the backdrop plus twice the layer, less one: the
        // detail is half the difference, around middle gray.
        let mut high = source.clone();
        for ((h, o), l) in high.px.iter_mut().zip(&source.px).zip(&low.px) {
            *h = std::array::from_fn(|c| ((o[c] as i16 - l[c] as i16 + 255) / 2) as u8);
        }
        let k = self.active;
        if let Content::Pixels { img, .. } = &mut self.layers[k].content {
            *img = low;
        }
        self.layers[k].name =
            crate::i18n::default_name("{name}: low frequency", &[("name", &name)]);
        if !self.paste_layer(high, alpha) {
            return Err("frequency separation: the layer did not fit".into());
        }
        let top = self.active;
        self.layers[top].name =
            crate::i18n::default_name("{name}: high frequency", &[("name", &name)]);
        self.layers[top].blend = BlendMode::LinearLight;
        Ok(())
    }

    /// UX-208: Frames: every layer on a canvas grown for the frame
    /// and the mat (the new area transparent, white on the bottom layer),
    /// and a new layer "Frame" above the active one, with a hole over the
    /// picture.
    pub fn add_frame(
        &mut self,
        op: &catalog::Operation,
        params: &Map<String, Value>,
    ) -> Result<(), String> {
        let empty = catalog::Images::new();
        let a = catalog::Args::new(op, params, &empty)?;
        let (n, img, alpha) = catalog::frame_layer(&a, self.w, self.h)?;
        self.map_geometry(&|img, bg| Ok(catalog::grown(img, n, bg.unwrap_or([255, 255, 255]))))?;
        if !self.paste_layer(img, alpha) {
            return Err("frame: the layers did not grow as expected".into());
        }
        let k = self.active;
        self.layers[k].name = crate::i18n::default_name("Frame", &[]);
        Ok(())
    }

    /// Applies the same geometric change to every layer. `f(image, bg)`
    /// makes it; `bg` overrides the color of uncovered areas (None: the
    /// operation's own). Uncovered areas are transparent, except on the
    /// bottom layer (as in Photoshop); masks show them.
    pub fn map_geometry(&mut self, f: &GeometryFn<'_>) -> Result<(), String> {
        self.map_geometry_with(false, f)
    }

    /// [`map_geometry`](Self::map_geometry); `exact`: `f` only moves samples
    /// (a crop, a turn by a quarter), so a 16-bit layer's fractions move with
    /// them (L-112); else they become exact levels.
    pub fn map_geometry_with(&mut self, exact: bool, f: &GeometryFn<'_>) -> Result<(), String> {
        let as_image = |m: &Mask| Image {
            w: m.w,
            h: m.h,
            px: m.data.iter().map(|&v| [v, v, v]).collect(),
        };
        let as_mask = |i: Image| Mask {
            w: i.w,
            h: i.h,
            data: i.px.iter().map(|p| p[0]).collect(),
        };
        let mut layers = self.layers.clone();
        let (mut w, mut h) = (self.w, self.h);
        for (k, l) in layers.iter_mut().enumerate() {
            let l = &mut **l;
            if let Content::Pixels { img, alpha } = &mut l.content {
                let deep = l.deep.take().filter(|d| d.matches(img));
                let light = l.light.take().filter(|d| d.matches(img));
                // L-122: whole-pixel geometry moves the light with the
                // pixels, as two byte planes of its bits.
                let moved_light = match &light {
                    Some(d) if exact => {
                        let plane = |hi: bool| Image {
                            w: img.w,
                            h: img.h,
                            px: d
                                .px
                                .iter()
                                .map(|p| {
                                    p.map(|v| {
                                        let b = v.to_bits();
                                        if hi { (b >> 8) as u8 } else { b as u8 }
                                    })
                                })
                                .collect(),
                        };
                        let one = half::f16::ONE.to_bits();
                        let hi = f(&plane(true), Some([(one >> 8) as u8; 3]))?;
                        let lo = f(&plane(false), Some([one as u8; 3]))?;
                        Some((hi, lo))
                    }
                    _ => None,
                };
                let out = f(img, None)?;
                // #652: a change that is not a move of whole pixels (a resize,
                // a canvas change, a turn by an angle) resamples the light as
                // a gain over the new picture, as an Ultra HDR file keeps it.
                let regained = match (&light, exact) {
                    (Some(d), false) => regain_light(img, d, &out, f)?,
                    _ => None,
                };
                let a = f(
                    &as_image(alpha),
                    Some(if k == 0 { [255; 3] } else { [0; 3] }),
                )?;
                let lo = match &deep {
                    Some(d) if exact => Some(f(
                        &Image {
                            w: img.w,
                            h: img.h,
                            px: d.lo.clone(),
                        },
                        Some([crate::depth::EXACT; 3]),
                    )?),
                    _ => None,
                };
                (w, h) = (out.w, out.h);
                *img = out;
                *alpha = as_mask(a);
                l.deep = match (deep, lo) {
                    (Some(_), Some(lo)) if (lo.w, lo.h) == (img.w, img.h) => {
                        Some(crate::depth::Deep::new(img, lo.px))
                    }
                    (Some(_), _) => Some(crate::depth::Deep::exact(img)),
                    _ => None,
                };
                l.light = match (light, moved_light) {
                    (Some(_), Some((hi, lo)))
                        if (hi.w, hi.h) == (img.w, img.h) && (lo.w, lo.h) == (img.w, img.h) =>
                    {
                        let px = hi
                            .px
                            .iter()
                            .zip(&lo.px)
                            .map(|(a, b)| {
                                std::array::from_fn(|c| {
                                    half::f16::from_bits(((a[c] as u16) << 8) | b[c] as u16)
                                })
                            })
                            .collect();
                        // The 8-bit picture is the moved one already.
                        Some(crate::depth::Light::for_image(img, px))
                    }
                    (Some(_), _) => Some(match regained {
                        Some(px) if px.len() == img.px.len() => {
                            crate::depth::Light::for_image(img, px)
                        }
                        _ => crate::depth::Light::exact(img),
                    }),
                    _ => None,
                };
            }
            if let Some(m) = &mut l.mask {
                *m = as_mask(f(&as_image(m), Some([255; 3]))?);
            }
        }
        if layers.iter().all(|l| !l.is_pixels()) {
            // Only adjustment layers (cannot happen: the bottom one has
            // pixels); keep the size.
            return Ok(());
        }
        // L-80: when anything changed, text is kept as pixels from here on.
        if layers != self.layers || (w, h) != (self.w, self.h) {
            for l in &mut layers {
                l.text = None;
            }
        }
        self.layers = layers;
        self.w = w;
        self.h = h;
        Ok(())
    }

    /// After a fill or paint on the active pixel layer: where it applied
    /// with weight `w` (0..255), the layer becomes that much more opaque,
    /// and its color is what the fill laid down there (Photoshop: painting
    /// on a transparent layer). `before` is the layer's color before,
    /// `after` what the operation produced over it.
    pub fn paint_alpha(&mut self, before: &Image, after: &Image, w: &Mask, at: (usize, usize)) {
        // L-18: transparency locked (here or on a group around it),
        // coverage stays as it is.
        if self.active_locks().coverage() {
            return;
        }
        let l = &mut *self.layers[self.active];
        if let Content::Pixels { img, alpha } = &mut l.content {
            let deep = l.deep.take().filter(|d| d.matches(img));
            let light = l.light.take().filter(|d| d.matches(img));
            let old = light.as_ref().map(|_| img.clone());
            // L-52: painted on, a text layer is pixels.
            if paint_alpha(img, alpha, before, after, w, at) {
                l.text = None;
            }
            // L-110: the pixels it laid color on are exact levels.
            l.deep = deep.map(|mut d| {
                for y in 0..before.h {
                    for x in 0..before.w {
                        if w.data[y * w.w + x] > 0 {
                            d.lo[(at.1 + y) * img.w + at.0 + x] = [crate::depth::EXACT; 3];
                        }
                    }
                }
                crate::depth::Deep::new(img, d.lo)
            });
            // L-122: painting lays colors up to white.
            l.light = match (light, old) {
                (Some(d), Some(o)) => d.after_edit(&o, img),
                _ => None,
            };
        }
    }

    /// UX-122, L-70: Clear the active layer inside `w` (0 = outside,
    /// 255 = fully inside; None = everywhere). On a layer above the bottom
    /// one the area becomes transparent (as much as `w`); on the bottom layer
    /// it becomes white (Photoshop fills Background with the background
    /// color, white by default). A text layer that changes is pixels (L-52);
    /// an adjustment layer is not a pixel layer. Whether anything changed.
    pub fn clear_active(&mut self, w: Option<&Mask>) -> Result<bool, String> {
        let locks = self.active_locks();
        if locks.pixels() {
            return Err(PIXELS_LOCKED.into());
        }
        let l = &mut *self.layers[self.active];
        // L-18: with transparency locked it whitens, as on the bottom layer
        // (Photoshop fills with the background color).
        let bottom = self.active == 0 || locks.alpha;
        let Content::Pixels { img, alpha } = &mut l.content else {
            return Err(crate::i18n::en_args(
                "the active layer is an adjustment layer; select a pixel layer",
                &[],
            ));
        };
        let was = (img.clone(), alpha.clone());
        for (i, a) in alpha.data.iter_mut().enumerate() {
            let k = w.map_or(255u32, |m| m.data[i] as u32);
            if k == 0 {
                continue;
            }
            if bottom {
                let p = &mut img.px[i];
                for c in p.iter_mut() {
                    *c = ((*c as u32 * (255 - k) + 255 * k) / 255) as u8;
                }
            } else {
                *a = (*a as u32 * (255 - k) / 255) as u8;
            }
        }
        let changed = (img.clone(), alpha.clone()) != was;
        if changed {
            l.text = None;
            l.deep = l.deep.as_ref().and_then(|d| d.after_edit(&was.0, img));
            l.light = l.light.as_ref().and_then(|d| d.after_edit(&was.0, img));
        }
        Ok(changed)
    }

    #[doc(hidden)]
    /// For benchmarks: the active layer half opaque everywhere.
    pub fn raise_test_alpha(&mut self) {
        if let Some(a) = self.active_alpha_mut() {
            a.data.fill(128);
        }
    }

    /// UX-205: the active layer can be made transparent (not the bottom
    /// layer, nor one with its transparency locked).
    pub fn can_clear(&self) -> bool {
        self.active != 0 && !self.active_locks().alpha
    }

    /// The active pixel layer's transparency.
    pub fn active_alpha_mut(&mut self) -> Option<&mut Mask> {
        match &mut self.layers[self.active].content {
            Content::Pixels { alpha, .. } => Some(alpha),
            Content::Adjustment { .. } | Content::Group => None,
        }
    }

    /// The nearest pixel layer below the active one.
    pub fn pixel_layer_below(&self) -> Option<usize> {
        (0..self.active)
            .rev()
            .find(|&i| matches!(self.layers[i].content, Content::Pixels { .. }))
    }

    /// The active layer's pixels, when it is a pixel layer.
    pub fn active_pixels(&self) -> Option<&Image> {
        match &self.active_layer().content {
            Content::Pixels { img, .. } => Some(img),
            Content::Adjustment { .. } | Content::Group => None,
        }
    }

    /// The active pixel layer's transparency.
    pub fn active_alpha(&self) -> Option<&Mask> {
        match &self.active_layer().content {
            Content::Pixels { alpha, .. } => Some(alpha),
            Content::Adjustment { .. } | Content::Group => None,
        }
    }

    /// Replaces the active pixel layer's pixels.
    /// A copy with `new` as the active layer's pixels (what
    /// [`set_active_pixels`](Self::set_active_pixels) on a clone gives),
    /// without first copying the pixels it replaces: W-24, a large
    /// picture's stack is copied for Undo and for a job.
    pub fn with_active_pixels(&self, new: Image) -> Stack {
        let layers = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| match &l.content {
                Content::Pixels { img, alpha }
                    if i == self.active && (img.w, img.h) == (new.w, new.h) =>
                {
                    // Painted on: no longer editable as text.
                    let text = l.text.clone().filter(|_| *img == new);
                    let deep = l.deep.as_ref().and_then(|d| d.after_edit(img, &new));
                    Layer::from(LayerData {
                        styles: l.styles.clone(),
                        id: l.id,
                        name: l.name.clone(),
                        visible: l.visible,
                        opacity: l.opacity,
                        blend: l.blend,
                        mask: l.mask.clone(),
                        content: Content::Pixels {
                            img: new.clone(),
                            alpha: alpha.clone(),
                        },
                        text,
                        lock: l.lock,
                        clipped: l.clipped,
                        depth: l.depth,
                        expanded: l.expanded,
                        deep,
                        // L-122: the pixels left alone keep their light.
                        light: l.light.as_ref().and_then(|d| d.after_edit(img, &new)),
                    })
                }
                _ => l.clone(),
            })
            .collect();
        Stack {
            w: self.w,
            h: self.h,
            layers,
            active: self.active,
            next: self.next,
            metadata: self.metadata.clone(),
            profile: self.profile.clone(),
        }
    }

    /// [`set_active_pixels`](Self::set_active_pixels) with the fractions of
    /// the new pixels (L-110).
    pub fn set_active_pixels_deep(
        &mut self,
        new: Image,
        deep: crate::depth::Deep,
    ) -> Result<(), String> {
        self.set_active_pixels(new)?;
        self.layers[self.active].deep = Some(deep);
        Ok(())
    }

    /// L-122: the active layer's new light, from an operation that knows it,
    /// with its 8-bit picture.
    pub fn set_active_light(
        &mut self,
        new: Image,
        light: crate::depth::Light,
    ) -> Result<(), String> {
        self.set_active_pixels(new)?;
        self.layers[self.active].light = Some(light);
        Ok(())
    }

    pub fn set_active_pixels(&mut self, new: Image) -> Result<(), String> {
        let at = self.active;
        let l = &mut *self.layers[at];
        match &mut l.content {
            Content::Pixels { img, .. } if (img.w, img.h) == (new.w, new.h) => {
                // W-24: a layer that keeps nothing about its pixels (no
                // fractions, no light, no text) takes them as they are,
                // without comparing a large picture with its old self.
                if l.deep.is_none() && l.light.is_none() && l.text.is_none() {
                    *img = new;
                } else if *img != new {
                    // L-110: the pixels the edit left alone keep their
                    // fractions, the others are exact levels.
                    l.deep = l.deep.as_ref().and_then(|d| d.after_edit(img, &new));
                    // L-122: and their light.
                    l.light = l.light.as_ref().and_then(|d| d.after_edit(img, &new));
                    *img = new;
                    // Painted on: no longer editable as text.
                    l.text = None;
                }
                Ok(())
            }
            Content::Pixels { .. } => Err("the new pixels have another size".into()),
            Content::Adjustment { .. } => Err(crate::i18n::en_args(
                "the active layer is an adjustment layer; select a pixel layer",
                &[],
            )),
            Content::Group => Err(crate::i18n::en_args(
                "the active layer is a group; select a layer in it",
                &[],
            )),
        }
    }
}

/// The color of a layer's invisible pixels would otherwise leak into its
/// edges when a filter mixes neighbors (a white disc cut out on black blurs
/// with a gray rim inside its edge). For filtering, each fully transparent
/// pixel takes the color of the nearest pixel that shows; `None` when
/// nothing is transparent. With nothing showing the picture is as it is,
/// and [`restore_hidden`] puts every color back afterwards, so a filter
/// on an empty layer changes nothing (L-3).
pub fn bleed_hidden(img: &Image, alpha: &Mask) -> Option<Image> {
    let n = img.px.len();
    if alpha.data.len() != n || (alpha.w, alpha.h) != (img.w, img.h) {
        return None;
    }
    let shows = alpha.data.iter().filter(|&&a| a > 0).count();
    if shows == n {
        return None;
    }
    if shows == 0 {
        return Some(img.clone());
    }
    let (w, h) = (img.w, img.h);
    let mut out = img.clone();
    let mut done: Vec<bool> = alpha.data.iter().map(|&a| a > 0).collect();
    let mut queue: std::collections::VecDeque<usize> = (0..n).filter(|&i| done[i]).collect();
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % w, i / w);
        let mut go = |j: usize| {
            if !done[j] {
                done[j] = true;
                out.px[j] = out.px[i];
                queue.push_back(j);
            }
        };
        if x > 0 {
            go(i - 1);
        }
        if x + 1 < w {
            go(i + 1);
        }
        if y > 0 {
            go(i - w);
        }
        if y + 1 < h {
            go(i + w);
        }
    }
    Some(out)
}

/// Puts `orig`'s colors back under the fully transparent pixels of `out`.
pub fn restore_hidden(out: &mut Image, orig: &Image, alpha: &Mask) {
    if (out.w, out.h) != (orig.w, orig.h) || alpha.data.len() != out.px.len() {
        return;
    }
    for (i, &a) in alpha.data.iter().enumerate() {
        if a == 0 {
            out.px[i] = orig.px[i];
        }
    }
}

/// `src` moved by (dx, dy); what comes in from outside is `fill`.
fn shifted<T: Copy>(src: &[T], w: usize, h: usize, dx: i64, dy: i64, fill: T) -> Vec<T> {
    let mut out = vec![fill; src.len()];
    for y in 0..h as i64 {
        let sy = y - dy;
        if sy < 0 || sy >= h as i64 {
            continue;
        }
        for x in 0..w as i64 {
            let sx = x - dx;
            if sx >= 0 && sx < w as i64 {
                out[(y * w as i64 + x) as usize] = src[(sy * w as i64 + sx) as usize];
            }
        }
    }
    out
}

/// A fast fingerprint of an image's pixels.
fn fingerprint(img: &Image) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ ((img.w as u64) << 32 | img.h as u64);
    for p in &img.px {
        let v = (p[0] as u64) | (p[1] as u64) << 8 | (p[2] as u64) << 16;
        h = (h ^ v).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(5);
    }
    h
}

/// Runs an adjustment or live filter on what is below it, remembering the
/// last few results: slow filters (oil paint on a large photo) then run
/// only when their parameters or what is below them change, not at every
/// redraw.
fn cached_run(
    op: &catalog::Operation,
    params: &Map<String, Value>,
    below: &Image,
) -> Option<Image> {
    use std::hash::{Hash, Hasher};
    use std::sync::{Mutex, OnceLock};
    type Entry = (u64, std::sync::Arc<Image>);
    static CACHE: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();
    const KEEP: usize = 4;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    op.name.hash(&mut hasher);
    Value::Object(params.clone()).to_string().hash(&mut hasher);
    fingerprint(below).hash(&mut hasher);
    let key = hasher.finish();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Some((_, img)) = cache.lock().ok()?.iter().find(|(k, _)| *k == key) {
        return Some((**img).clone());
    }
    let out = catalog::run(op, params, below, None, &catalog::Images::new()).ok()?;
    if let Ok(mut c) = cache.lock() {
        c.retain(|(k, _)| *k != key);
        c.push((key, std::sync::Arc::new(out.clone())));
        while c.len() > KEEP {
            c.remove(0);
        }
    }
    Some(out)
}

/// 16-bit samples rounded to levels.
fn rounded(w: usize, h: usize, v: &[crate::depth::Rgb16]) -> Image {
    Image {
        w,
        h,
        px: v
            .iter()
            .map(|p| p.map(|c| ((c as u32 * 255 + 32767) / 65535) as u8))
            .collect(),
    }
}

/// v/255 for every byte.
fn unit_lut() -> [f32; 256] {
    std::array::from_fn(|v| v as f32 / 255.0)
}

/// Runs `f(row index, row)` over the rows (`width` items each) of `data`,
/// in parallel where there are threads.
fn for_rows<T: Send>(data: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync + Send) {
    if width == 0 {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        data.par_chunks_mut(width)
            .enumerate()
            .for_each(|(y, row)| f(y, row));
    }
    #[cfg(target_arch = "wasm32")]
    data.chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| f(y, row));
}

/// Source-over with a blend mode onto a premultiplied backdrop `px`
/// (r, g, b, a) (W3C Compositing and Blending); `s` is the straight source
/// color with coverage `a_s`.
#[inline]
/// [`composite_px`], or for a clipped layer (`keep`, L-19) the color changed
/// where there is coverage already and the coverage left as it is.
fn put_px(px: &mut [f32; 4], s: [f32; 3], a_s: f32, mode: BlendMode, keep: bool) {
    if !keep {
        return composite_px(px, s, a_s, mode);
    }
    let a = px[3];
    if a <= 0.0 {
        return;
    }
    let b = [px[0] / a, px[1] / a, px[2] / a];
    let m = blend_f(mode, b, s);
    for c in 0..3 {
        px[c] = (b[c] + (m[c] - b[c]) * a_s) * a;
    }
}

fn composite_px(px: &mut [f32; 4], s: [f32; 3], a_s: f32, mode: BlendMode) {
    let a_b = px[3];
    if mode == BlendMode::Normal || a_b <= 0.0 {
        for c in 0..3 {
            px[c] = a_s * s[c] + (1.0 - a_s) * px[c];
        }
    } else {
        let b = [px[0] / a_b, px[1] / a_b, px[2] / a_b];
        let mixed = blend_f(mode, b, s);
        for c in 0..3 {
            // Where the backdrop is transparent the source shows as is.
            let cs = (1.0 - a_b) * s[c] + a_b * mixed[c];
            px[c] = a_s * cs + (1.0 - a_s) * px[c];
        }
    }
    px[3] = a_s + a_b * (1.0 - a_s);
}

/// The blend modes on 0..1 floats (sRGB-encoded, as Photoshop by default).
pub fn blend_f(mode: BlendMode, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let sep = |f: &dyn Fn(f32, f32) -> f32| [0, 1, 2].map(|c| f(b[c], s[c]).clamp(0.0, 1.0));
    match mode {
        BlendMode::Normal => s,
        BlendMode::Darken => sep(&|b, s| b.min(s)),
        BlendMode::Lighten => sep(&|b, s| b.max(s)),
        BlendMode::Multiply => sep(&|b, s| b * s),
        BlendMode::Screen => sep(&|b, s| b + s - b * s),
        BlendMode::Add => sep(&|b, s| b + s),
        BlendMode::Subtract => sep(&|b, s| b - s),
        BlendMode::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        BlendMode::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        BlendMode::Color => set_lum(s, lum(b)),
        BlendMode::Luminosity => set_lum(b, lum(s)),
        BlendMode::DarkerColor | BlendMode::LighterColor => {
            super::blend::pick_color(mode == BlendMode::DarkerColor, b, s, lum(b), lum(s))
        }
        m => [0, 1, 2].map(|c| super::blend::separable(m, b[c], s[c])),
    }
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    if mx - mn <= 1e-6 {
        return [0.0; 3];
    }
    c.map(|v| (v - mn) * s / (mx - mn))
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    let c = c.map(|v| v + d);
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut c = c;
    if n < 0.0 && l - n > 1e-6 {
        c = c.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 && x - l > 1e-6 {
        c = c.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    c.map(|v| v.clamp(0.0, 1.0))
}

/// The offset of a gain (as in the Ultra HDR formula), so that black has one.
const GAIN_OFFSET: f32 = 1.0 / 64.0;

/// #652: the light of `old` (a picture with light `d`) for `new`, the picture
/// `f` makes of it by resampling or moving it: the gain of the light over the
/// 8-bit picture, per channel, is coded as a byte (a sixteenth of a stop each,
/// 64 being no gain), carried through `f` like a picture, and put back over
/// the new picture. `None` when `f` changes the size of what it is given
/// differently from the picture.
fn regain_light(
    old: &Image,
    d: &crate::depth::Light,
    new: &Image,
    f: &GeometryFn<'_>,
) -> Result<Option<Vec<crate::depth::RgbLight>>, String> {
    let lin = |v: u8| crate::depth::decode(v as f32 / 255.0);
    let coded = Image {
        w: old.w,
        h: old.h,
        px: old
            .px
            .iter()
            .zip(&d.px)
            .map(|(p, l)| {
                std::array::from_fn(|c| {
                    let g = (l[c].to_f32().max(0.0) + GAIN_OFFSET) / (lin(p[c]) + GAIN_OFFSET);
                    (g.log2() * 16.0 + 64.0).round().clamp(0.0, 255.0) as u8
                })
            })
            .collect(),
    };
    let moved = f(&coded, Some([64; 3]))?;
    if (moved.w, moved.h) != (new.w, new.h) {
        return Ok(None);
    }
    Ok(Some(
        new.px
            .iter()
            .zip(&moved.px)
            .map(|(p, g)| {
                std::array::from_fn(|c| {
                    let gain = ((g[c] as f32 - 64.0) / 16.0).exp2();
                    half::f16::from_f32(((lin(p[c]) + GAIN_OFFSET) * gain - GAIN_OFFSET).max(0.0))
                })
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    /// #652: the light of an HDR photo survives the geometry operations: a
    /// crop and a canvas change move it with the pixels, a resize resamples it
    /// (the brightest value stays far above white, not cut to it).
    #[test]
    fn geometry_keeps_the_light_of_an_hdr_photo() {
        let bytes = include_bytes!("../../assets/samples/shanghai_night_hdr.jpg");
        let (stack, _) = crate::formats::open_layers_noted(bytes, None).unwrap();
        assert!(stack.has_light());
        let peak = |s: &Stack| {
            s.composite_light(true)
                .0
                .iter()
                .flat_map(|p| p.iter().map(|v| v.to_f32()))
                .fold(0.0f32, f32::max)
        };
        let before = peak(&stack);
        assert!(before > 3.0, "{before}");
        let ops: [(&str, serde_json::Value); 3] = [
            ("resize", serde_json::json!({"width": 800})),
            (
                "crop",
                serde_json::json!({"x": 0, "y": 0, "width": 1620, "height": 1080}),
            ),
            (
                "canvas_size",
                serde_json::json!({"width": 1700, "height": 1100}),
            ),
        ];
        let mut failed = Vec::new();
        for (name, params) in ops {
            let mut s = stack.clone();
            let op = catalog::find(name).unwrap();
            let params = params.as_object().unwrap().clone();
            s.transform(op, &params, None).unwrap();
            let after = peak(&s);
            if !s.has_light() || after < before * 0.5 {
                failed.push(format!("{name}: peak {after} of {before}"));
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }
    /// L-140: a copy of a stack shares its layers; changing a layer of one
    /// copies only that layer, and never changes the other stack.
    #[test]
    fn a_copy_of_a_stack_shares_its_layers_until_one_changes() {
        let mut a = Stack::new(Image::new(8, 6, [10, 20, 30]));
        a.apply_cmd(&LayerCmd::Duplicate, None).unwrap();
        let mut b = a.clone();
        assert!(
            a.layers
                .iter()
                .zip(&b.layers)
                .all(|(x, y)| x.shares_data_with(y))
        );
        // Paint the top layer of the copy.
        if let Content::Pixels { img, .. } = &mut b.layers[1].content {
            img.set(0, 0, [200, 0, 0]);
        }
        assert!(
            !a.layers[1].shares_data_with(&b.layers[1]),
            "the changed one is its own"
        );
        assert!(
            a.layers[0].shares_data_with(&b.layers[0]),
            "the other is still shared"
        );
        let px = |s: &Stack, l: usize| match &s.layers[l].content {
            Content::Pixels { img, .. } => img.get(0, 0),
            _ => unreachable!(),
        };
        assert_eq!(px(&a, 1), [10, 20, 30], "the original is untouched");
        assert_eq!(px(&b, 1), [200, 0, 0]);
        // A rename of the copy is a change too, and copies the data.
        b.layers[0].name = "x".into();
        assert_eq!(a.layers[0].name, "Background");
    }

    /// `paint_alpha` says whether it changed anything, without copying the
    /// layer to find out (a fill on a 24 MP layer took 1.6 s for it).
    #[test]
    fn paint_alpha_reports_a_change() {
        let (w, h) = (4, 3);
        let before = Image::new(w, h, [10, 10, 10]);
        let after = Image::new(w, h, [200, 0, 0]);
        let mut img = before.clone();
        let mut alpha = Mask::empty(w, h);
        // Nowhere applied: nothing changes.
        assert!(!paint_alpha(
            &mut img,
            &mut alpha,
            &before,
            &after,
            &Mask::empty(w, h),
            (0, 0)
        ));
        // Applied fully on a transparent layer: it gains color and coverage.
        assert!(paint_alpha(
            &mut img,
            &mut alpha,
            &before,
            &after,
            &Mask::full(w, h),
            (0, 0)
        ));
        assert_eq!((img.px[0], alpha.data[0]), ([200, 0, 0], 255));
        // On an opaque layer it is left as it is.
        assert!(!paint_alpha(
            &mut img,
            &mut alpha,
            &before,
            &after,
            &Mask::full(w, h),
            (0, 0)
        ));
    }

    /// L-81: invisible pixels take the nearest visible color for
    /// filtering, and get their own back afterwards.
    #[test]
    fn hidden_pixels_take_the_nearest_color_and_get_theirs_back() {
        let (w, h) = (6, 1);
        let mut img = Image::new(w, h, [0, 0, 0]);
        img.px[2] = [200, 10, 10];
        img.px[3] = [10, 200, 10];
        let mut alpha = Mask::empty(w, h);
        alpha.data[2] = 255;
        alpha.data[3] = 128;
        let bled = bleed_hidden(&img, &alpha).unwrap();
        assert_eq!(bled.px[0], [200, 10, 10]);
        assert_eq!(bled.px[1], [200, 10, 10]);
        assert_eq!(bled.px[2], [200, 10, 10]);
        assert_eq!(bled.px[3], [10, 200, 10], "partly visible stays");
        assert_eq!(bled.px[4], [10, 200, 10]);
        assert_eq!(bled.px[5], [10, 200, 10]);
        let mut out = bled.clone();
        restore_hidden(&mut out, &img, &alpha);
        assert_eq!(out.px[0], [0, 0, 0]);
        assert_eq!(out.px[2], [200, 10, 10]);
        // Nothing transparent: nothing to do.
        assert!(bleed_hidden(&img, &Mask::full(w, h)).is_none());
        // Nothing visible: every color comes back, whatever the filter did.
        let empty = Mask::empty(w, h);
        let mut out = Image::new(w, h, [9, 9, 9]);
        assert!(bleed_hidden(&img, &empty).is_some());
        restore_hidden(&mut out, &img, &empty);
        assert_eq!(out, img);
    }

    use super::*;

    fn solid(c: [u8; 3]) -> Image {
        Image::new(4, 4, c)
    }

    fn set_pixels(s: &mut Stack, img: Image, a: u8) {
        s.layers[s.active].content = Content::Pixels {
            alpha: Mask {
                w: 4,
                h: 4,
                data: vec![a; 16],
            },
            img,
        };
    }

    /// UX-109: a border grows every layer; it is the color on the bottom
    /// layer and transparent above, so a layer above shows the border color
    /// of the one below.
    #[test]
    fn a_border_is_opaque_below_and_transparent_above() {
        let mut s = Stack::new(solid([10, 20, 30]));
        s.new_layer();
        set_pixels(&mut s, solid([200, 100, 50]), 255);
        let op = catalog::find("border").unwrap();
        let p = serde_json::json!({"size": 2, "background": "#ff0000"});
        s.transform(op, p.as_object().unwrap(), None).unwrap();
        assert_eq!((s.w, s.h), (8, 8));
        let flat = s.flattened();
        assert_eq!(flat.get(0, 0), [255, 0, 0], "the border");
        assert_eq!(flat.get(4, 4), [200, 100, 50], "the picture, as it was");
        let Content::Pixels { alpha, .. } = &s.layers[1].content else {
            panic!("pixels")
        };
        assert_eq!((alpha.data[0], alpha.data[4 * 8 + 4]), (0, 255));
    }

    /// UX-169: a larger canvas is the color on the bottom layer and
    /// transparent above, like a border.
    #[test]
    fn a_larger_canvas_is_opaque_below_and_transparent_above() {
        let mut s = Stack::new(solid([10, 20, 30]));
        s.new_layer();
        set_pixels(&mut s, solid([200, 100, 50]), 255);
        let op = catalog::find("canvas_size").unwrap();
        let p = serde_json::json!({"width": 7, "anchor": "left", "background": "#00ff00"});
        s.transform(op, p.as_object().unwrap(), None).unwrap();
        assert_eq!((s.w, s.h), (7, 4));
        let flat = s.flattened();
        assert_eq!(flat.get(6, 0), [0, 255, 0], "new area");
        assert_eq!(flat.get(0, 0), [200, 100, 50], "the picture, at the left");
        let Content::Pixels { alpha, .. } = &s.layers[1].content else {
            panic!("pixels")
        };
        assert_eq!((alpha.data[6], alpha.data[0]), (0, 255));
    }

    #[test]
    fn a_single_layer_composites_to_itself() {
        let s = Stack::new(solid([10, 200, 30]));
        assert!(s.is_simple());
        assert_eq!(s.flattened().get(1, 1), [10, 200, 30]);
    }

    #[test]
    fn new_layer_is_transparent_and_above() {
        let mut s = Stack::new(solid([10, 20, 30]));
        s.new_layer();
        assert_eq!((s.layers.len(), s.active), (2, 1));
        assert_eq!(
            s.flattened().get(0, 0),
            [10, 20, 30],
            "an empty layer shows nothing"
        );
    }

    #[test]
    fn opaque_layer_covers_and_opacity_mixes() {
        let mut s = Stack::new(solid([0, 0, 0]));
        s.new_layer();
        set_pixels(&mut s, solid([200, 100, 50]), 255);
        assert_eq!(s.flattened().get(0, 0), [200, 100, 50]);
        s.layers[1].opacity = 50;
        assert_eq!(s.flattened().get(0, 0), [100, 50, 25]);
    }

    #[test]
    fn mask_hides_part_of_a_layer() {
        let mut s = Stack::new(solid([0, 0, 0]));
        s.new_layer();
        set_pixels(&mut s, solid([255, 255, 255]), 255);
        let mut m = Mask::empty(4, 4);
        m.data[0] = 255;
        s.layers[1].mask = Some(m);
        let f = s.flattened();
        assert_eq!((f.get(0, 0), f.get(1, 0)), ([255, 255, 255], [0, 0, 0]));
    }

    /// #633: Harden edge steepens a soft mask edge, and, like every
    /// operation, works only inside the selection when there is one.
    #[test]
    fn harden_edge_works_inside_the_selection() {
        let mut s = Stack::new(solid([0, 0, 0]));
        s.new_layer();
        set_pixels(&mut s, solid([255, 255, 255]), 255);
        // A soft edge along every row: 0, 100, 160, 255.
        let mut m = Mask::empty(4, 4);
        for y in 0..4 {
            for (x, v) in [0u8, 100, 160, 255].into_iter().enumerate() {
                m.data[y * 4 + x] = v;
            }
        }
        s.layers[1].mask = Some(m.clone());
        // A selection of the left half only.
        let mut sel = Mask::empty(4, 4);
        for y in 0..4 {
            for x in 0..2 {
                sel.data[y * 4 + x] = 255;
            }
        }
        assert!(s.apply_cmd(&LayerCmd::HardenMask, Some(&sel)).unwrap());
        let got = s.layers[1].mask.clone().unwrap();
        // Left: 100 (below the middle) falls to 16; the right half is
        // untouched.
        assert_eq!(&got.data[0..4], &[0, 16, 160, 255]);
        // With no selection the whole edge is steeper: 160 goes to shown.
        s.layers[1].mask = Some(m);
        assert!(s.apply_cmd(&LayerCmd::HardenMask, None).unwrap());
        assert_eq!(
            &s.layers[1].mask.as_ref().unwrap().data[0..4],
            &[0, 16, 255, 255]
        );
        // No mask: said, in words.
        s.layers[1].mask = None;
        let e = s.apply_cmd(&LayerCmd::HardenMask, None).unwrap_err();
        assert!(e.contains("no mask"), "{e}");
    }

    /// #633: Refine edge only changes the mask inside the selection.
    #[test]
    fn refine_edge_works_inside_the_selection() {
        let mut s = Stack::new(solid([0, 0, 0]));
        s.new_layer();
        set_pixels(&mut s, solid([255, 255, 255]), 255);
        let mut m = Mask::empty(4, 4);
        for y in 0..4 {
            for x in 0..4 {
                m.data[y * 4 + x] = if x < 2 { 0 } else { 255 };
            }
        }
        s.layers[1].mask = Some(m.clone());
        // A selection that covers nothing: nothing can change.
        let none = Mask::empty(4, 4);
        assert!(!s.apply_cmd(&LayerCmd::RefineMask(2), Some(&none)).unwrap());
        assert_eq!(s.layers[1].mask.as_ref().unwrap().data, m.data);
    }

    #[test]
    fn blend_modes_against_the_layer_below() {
        let mut s = Stack::new(solid([100, 100, 100]));
        s.new_layer();
        set_pixels(&mut s, solid([200, 50, 100]), 255);
        let at = |s: &mut Stack, m| {
            s.layers[1].blend = m;
            s.flattened().get(0, 0)
        };
        assert_eq!(at(&mut s, BlendMode::Darken), [100, 50, 100]);
        assert_eq!(at(&mut s, BlendMode::Lighten), [200, 100, 100]);
        assert_eq!(at(&mut s, BlendMode::Multiply), [78, 20, 39]);
        assert_eq!(at(&mut s, BlendMode::Add), [255, 150, 200]);
    }

    #[test]
    fn hidden_layers_do_not_show() {
        let mut s = Stack::new(solid([0, 0, 0]));
        s.new_layer();
        set_pixels(&mut s, solid([255, 0, 0]), 255);
        s.toggle(1);
        assert_eq!(s.flattened().get(0, 0), [0, 0, 0]);
    }

    #[test]
    fn adjustment_layer_changes_what_is_below_only_where_shown() {
        let mut s = Stack::new(solid([100, 100, 100]));
        let mut p = Map::new();
        p.insert("color".into(), Value::String("#ff0000".into()));
        s.new_adjustment("fill", "Red", p);
        assert_eq!(s.flattened().get(0, 0), [255, 0, 0]);
        let mut m = Mask::empty(4, 4);
        m.data[5] = 255;
        s.layers[1].mask = Some(m);
        let f = s.flattened();
        assert_eq!((f.get(1, 1), f.get(0, 0)), ([255, 0, 0], [100, 100, 100]));
    }

    #[test]
    fn a_new_adjustment_layer_takes_the_selection_as_its_mask() {
        let mut s = Stack::new(solid([100, 100, 100]));
        let mut sel = Mask::empty(4, 4);
        sel.data[0] = 255;
        let mut p = Map::new();
        p.insert("color".into(), Value::String("#ff0000".into()));
        s.apply_cmd(
            &LayerCmd::AddAdjustment {
                op: "fill",
                params: p.clone(),
            },
            Some(&sel),
        )
        .unwrap();
        let f = s.flattened();
        assert_eq!((f.get(0, 0), f.get(1, 0)), ([255, 0, 0], [100, 100, 100]));
        s.apply_cmd(
            &LayerCmd::AddAdjustment {
                op: "fill",
                params: p,
            },
            None,
        )
        .unwrap();
        assert!(s.active_layer().mask.is_none(), "no selection, no mask");
    }

    #[test]
    fn a_live_filter_layer_blurs_what_is_below_and_can_change() {
        let mut img = Image::new(20, 10, [0, 0, 0]);
        for x in 10..20 {
            for y in 0..10 {
                img.set(x, y, [255, 255, 255]);
            }
        }
        let mut s = Stack::new(img.clone());
        let blur = catalog::find("blur").unwrap();
        let mut p = Map::new();
        p.insert("method".into(), Value::from("box"));
        p.insert("size".into(), Value::from(5));
        s.apply_cmd(
            &LayerCmd::AddAdjustment {
                op: blur.name,
                params: p.clone(),
            },
            None,
        )
        .unwrap();
        let soft = s.flattened();
        assert!(
            soft.get(10, 5)[0] > 0 && soft.get(10, 5)[0] < 255,
            "the edge is softened"
        );
        assert_eq!(s.flattened(), soft, "the same again (from the cache)");
        s.toggle(1);
        assert_eq!(s.flattened(), img, "hidden: the picture as it was");
    }

    #[test]
    fn a_pasted_layer_takes_on_the_scenes_color() {
        use crate::ops::develop::matching::stats;
        // A warm scene, and a bluish element in the middle of a new layer.
        let mut s = Stack::new(Image::new(60, 40, [200, 150, 100]));
        s.new_layer();
        if let Content::Pixels { img, alpha } = &mut s.layers[1].content {
            for y in 15..25 {
                for x in 20..40 {
                    img.set(x, y, [80, 110, 190]);
                    alpha.data[y * 60 + x] = 255;
                }
            }
        }
        let mut m = Mask::empty(60, 40);
        let blue_before = match &s.layers[1].content {
            Content::Pixels { img, alpha } => stats(img, Some(alpha)).unwrap(),
            _ => unreachable!(),
        };
        assert!(s.apply_cmd(&LayerCmd::MatchBelow(100), None).unwrap());
        let after = match &s.layers[1].content {
            Content::Pixels { img, alpha } => stats(img, Some(alpha)).unwrap(),
            _ => unreachable!(),
        };
        let scene = stats(&Image::new(60, 40, [200, 150, 100]), None).unwrap();
        assert!(
            (after.mean[2] - scene.mean[2]).abs()
                < (blue_before.mean[2] - scene.mean[2]).abs() / 4.0,
            "b moved to the scene's"
        );
        m.data[0] = 0;
        s.select(0);
        assert!(
            s.apply_cmd(&LayerCmd::MatchBelow(100), None).is_err(),
            "the bottom layer has nothing below"
        );
    }

    #[test]
    fn merge_down_keeps_the_lower_identity_and_the_look() {
        let mut s = Stack::new(solid([0, 0, 0]));
        s.new_layer();
        set_pixels(&mut s, solid([200, 100, 50]), 255);
        s.layers[1].opacity = 50;
        let look = s.flattened();
        assert!(s.merge_down());
        assert_eq!((s.layers.len(), s.active, s.layers[0].id), (1, 0, 0));
        assert_eq!(s.flattened(), look);
    }

    #[test]
    fn flatten_keeps_the_look() {
        let mut s = Stack::new(solid([30, 60, 90]));
        s.new_layer();
        set_pixels(&mut s, solid([255, 255, 255]), 128);
        let look = s.flattened();
        assert!(s.flatten());
        assert_eq!(s.layers.len(), 1);
        assert_eq!(s.flattened(), look);
        assert!(!s.flatten(), "one layer: nothing to flatten");
    }

    #[test]
    fn a_region_composites_like_the_whole() {
        let mut s = Stack::new(Image::new(37, 23, [10, 200, 90]));
        s.new_layer();
        if let Content::Pixels { img, alpha } = &mut s.layers[1].content {
            for (i, (p, a)) in img.px.iter_mut().zip(alpha.data.iter_mut()).enumerate() {
                *p = [(i * 7) as u8, (i * 3) as u8, (i * 11) as u8];
                *a = (i * 5) as u8;
            }
        }
        s.layers[1].blend = BlendMode::Screen;
        s.layers[1].opacity = 80;
        let mut p = Map::new();
        p.insert("saturation".into(), Value::from(-200));
        s.new_adjustment("hue_saturation", "H/S", p);
        let whole = s.display(None);
        let r = Rect {
            x: 5,
            y: 3,
            w: 17,
            h: 11,
        };
        assert_eq!(s.display_region(None, r), whole.crop(r));
    }

    #[test]
    fn display_shows_a_checkerboard_where_transparent() {
        let mut s = Stack::new(Image::new(16, 16, [0, 0, 0]));
        s.new_layer();
        s.toggle(0);
        let d = s.display(None);
        assert_ne!(d.get(0, 0), d.get(8, 0));
    }

    /// UX-122: Clear is transparent above the bottom layer, white on
    /// it, soft where the selection is soft; adjustment layers refuse; text
    /// becomes pixels.
    #[test]
    fn clear_makes_transparent_above_and_white_on_the_bottom() {
        let mut w = Mask::empty(4, 4);
        w.data[0] = 255;
        w.data[1] = 128;
        let mut s = Stack::new(solid([10, 20, 30]));
        assert!(s.clear_active(Some(&w)).unwrap());
        let bg = s.active_pixels().unwrap();
        assert_eq!(bg.get(0, 0), [255, 255, 255]);
        assert_eq!(bg.get(2, 0), [10, 20, 30], "outside is untouched");
        assert!(
            bg.get(1, 0)[0] > 100 && bg.get(1, 0)[0] < 160,
            "half: {:?}",
            bg.get(1, 0)
        );
        assert!(
            !s.clear_active(Some(&Mask::empty(4, 4))).unwrap(),
            "an empty selection changes nothing"
        );
        s.new_layer();
        set_pixels(&mut s, solid([200, 100, 50]), 255);
        assert!(s.clear_active(Some(&w)).unwrap());
        let Content::Pixels { alpha, .. } = &s.layers[1].content else {
            panic!("pixels")
        };
        assert_eq!((alpha.data[0], alpha.data[2]), (0, 255));
        assert!((120..136).contains(&alpha.data[1]), "{}", alpha.data[1]);
        // An adjustment layer is not a pixel layer.
        s.apply_cmd(
            &LayerCmd::AddAdjustment {
                op: "invert",
                params: serde_json::Map::new(),
            },
            None,
        )
        .unwrap();
        assert!(s.clear_active(Some(&w)).is_err());
    }

    #[test]
    fn painting_on_a_transparent_layer_lays_down_color_and_coverage() {
        let mut s = Stack::new(solid([0, 0, 0]));
        s.new_layer();
        let before = s.active_pixels().unwrap().clone(); // white, transparent
        // A red fill at half strength on pixel 0, full on pixel 1.
        let mut after = before.clone();
        after.px[0] = [255, 127, 127];
        after.px[1] = [255, 0, 0];
        let mut w = Mask::empty(4, 4);
        w.data[0] = 128;
        w.data[1] = 255;
        s.set_active_pixels(after.clone()).unwrap();
        s.paint_alpha(&before, &after, &w, (0, 0));
        match &s.layers[1].content {
            Content::Pixels { img, alpha } => {
                assert_eq!((alpha.data[0], alpha.data[1], alpha.data[2]), (128, 255, 0));
                assert_eq!(
                    img.px[0],
                    [255, 0, 0],
                    "the color laid down, not mixed with white"
                );
            }
            _ => unreachable!(),
        }
        // Over black: half-strength red shows as dark red.
        assert_eq!(s.flattened().get(0, 0), [128, 0, 0]);
    }

    #[test]
    fn text_layers_stay_editable_until_painted_on() {
        use crate::text::TextSpec;
        let mut s = Stack::new(Image::new(200, 100, [255, 255, 255]));
        let spec = TextSpec {
            text: "Sale".into(),
            size: 40.0,
            color: [200, 0, 0],
            x: 10,
            y: 10,
            ..TextSpec::default()
        };
        assert!(s.apply_cmd(&LayerCmd::NewText(spec.clone()), None).unwrap());
        assert_eq!((s.layers.len(), s.active), (2, 1));
        assert_eq!(s.layers[1].name, "Sale");
        let red = s
            .flattened()
            .px
            .iter()
            .filter(|p| p[0] > 150 && p[1] < 80)
            .count();
        assert!(red > 100, "the text shows: {red}");
        // Edit: the pixels and the name follow.
        let bigger = TextSpec {
            text: "Big sale".into(),
            size: 60.0,
            ..spec.clone()
        };
        assert!(
            s.apply_cmd(&LayerCmd::SetText(bigger.clone()), None)
                .unwrap()
        );
        assert_eq!(s.layers[1].name, "Big sale");
        assert!(
            !s.apply_cmd(&LayerCmd::SetText(bigger.clone()), None)
                .unwrap()
        );
        let more = s
            .flattened()
            .px
            .iter()
            .filter(|p| p[0] > 150 && p[1] < 80)
            .count();
        assert!(more > red);
        // Saved and opened again, it is still text.
        let back = crate::formats::ora::decode(&crate::formats::ora::encode(&s).unwrap()).unwrap();
        assert_eq!(back.layers[1].text.as_ref(), Some(&bigger));
        // Painting on it makes it pixels.
        let mut img = s.active_pixels().unwrap().clone();
        img.set(0, 0, [1, 2, 3]);
        s.set_active_pixels(img).unwrap();
        assert!(s.layers[1].text.is_none());
        assert!(s.apply_cmd(&LayerCmd::SetText(spec), None).is_err());
    }

    /// L-90 (docs/requirements/assistant.md, AS-30): a generated picture
    /// is a masked pixel layer above the active one, and outside the
    /// selection nothing shows.
    #[test]
    fn a_generated_picture_is_a_masked_layer_above_the_active_one() {
        let mut s = Stack::new(Image::new(10, 6, [0, 0, 0]));
        let mut sel = Mask::empty(10, 6);
        for y in 1..4 {
            for x in 2..6 {
                sel.set(x, y, 255);
            }
        }
        let cmd = LayerCmd::Place {
            img: Image::new(6, 4, [255, 0, 0]),
            alpha: Mask::full(6, 4),
            at: (1, 1),
            prompt: "  a red   boat on the lake, small, wooden, with a white sail ".into(),
        };
        assert!(s.apply_cmd(&cmd, Some(&sel)).unwrap());
        assert_eq!((s.layers.len(), s.active), (2, 1));
        let l = &s.layers[1];
        assert_eq!(l.name, "Generated: a red boat on the lake, small, wooden,…");
        assert_eq!(
            cmd.label(),
            "Generate: a red boat on the lake, small, wooden,…"
        );
        assert_eq!(l.mask, Some(sel), "masked by the selection");
        let shown = s.flattened();
        assert_eq!(
            shown.get(3, 2),
            [255, 0, 0],
            "inside the selection: the picture"
        );
        assert_eq!(
            shown.get(1, 1),
            [0, 0, 0],
            "outside: unchanged, though the picture covers it"
        );
        assert_eq!(shown.get(8, 5), [0, 0, 0]);
        // Without a selection the mask shows all; a bad placement is refused.
        let mut t = Stack::new(Image::new(10, 6, [0, 0, 0]));
        assert!(t.apply_cmd(&cmd, None).unwrap());
        assert_eq!(t.layers[1].mask, Some(Mask::full(10, 6)));
        assert_eq!(t.flattened().get(1, 1), [255, 0, 0]);
        let off = LayerCmd::Place {
            img: Image::new(2, 2, [0; 3]),
            alpha: Mask::full(2, 2),
            at: (10, 0),
            prompt: "x".into(),
        };
        assert!(t.apply_cmd(&off, None).is_err());
    }

    #[test]
    fn moving_layers_moves_pixels_masks_and_text() {
        let mut s = Stack::new(Image::new(10, 6, [0, 0, 0]));
        s.new_layer();
        if let Content::Pixels { img, alpha } = &mut s.layers[1].content {
            img.set(2, 2, [255, 0, 0]);
            alpha.set(2, 2, 255);
        }
        s.layers[1].mask = Some(Mask::full(10, 6));
        assert!(s.apply_cmd(&LayerCmd::Offset(3, -1), None).unwrap());
        let Content::Pixels { img, alpha } = &s.layers[1].content else {
            panic!()
        };
        assert_eq!(
            (img.get(5, 1), alpha.get(5, 1), alpha.get(2, 2)),
            ([255, 0, 0], 255, 0)
        );
        assert_eq!(s.flattened().get(5, 1), [255, 0, 0]);
        assert!(!s.apply_cmd(&LayerCmd::Offset(0, 0), None).unwrap());
        // A text layer moves as text.
        let spec = crate::text::TextSpec {
            text: "A".into(),
            size: 20.0,
            ..Default::default()
        };
        s.apply_cmd(&LayerCmd::NewText(spec), None).unwrap();
        s.apply_cmd(&LayerCmd::Offset(4, 2), None).unwrap();
        let t = s.active_layer().text.as_ref().unwrap();
        assert_eq!((t.x, t.y), (4, 2));
    }

    /// A stack with a transparent layer above the background holding one
    /// opaque `w` × `h` red block at (x, y).
    fn block(x: usize, y: usize, w: usize, h: usize) -> Stack {
        let mut s = Stack::new(Image::new(40, 30, [0, 0, 0]));
        s.new_layer();
        if let Content::Pixels { img, alpha } = &mut s.layers[1].content {
            for yy in y..y + h {
                for xx in x..x + w {
                    img.set(xx, yy, [255, 0, 0]);
                    alpha.set(xx, yy, 255);
                }
            }
        }
        s
    }

    /// The box of the pixels at least half covered.
    fn half_box(alpha: &Mask) -> Rect {
        let mut m = alpha.clone();
        for v in &mut m.data {
            *v = if *v >= 128 { 255 } else { 0 };
        }
        m.bounds()
    }

    fn tf(sx: f64, sy: f64, degrees: f64, dx: f64, dy: f64) -> LayerCmd {
        LayerCmd::Transform(Affine {
            sx,
            sy,
            degrees,
            dx,
            dy,
        })
    }

    /// L-61: the identity changes nothing and is no step.
    #[test]
    fn transform_identity_is_a_no_op() {
        let mut s = block(10, 10, 8, 4);
        let before = s.clone();
        assert!(!s.apply_cmd(&tf(1.0, 1.0, 0.0, 0.0, 0.0), None).unwrap());
        assert!(!s.apply_cmd(&tf(1.0, 1.0, 360.0, 0.0, 0.0), None).unwrap());
        assert_eq!(s, before);
        assert_eq!(tf(1.0, 1.0, 0.0, 3.0, 0.0).label(), "Move layer");
        assert_eq!(tf(2.0, 2.0, 0.0, 0.0, 0.0).label(), "Transform layer");
    }

    /// M-8, M-14: a 2× scale doubles the opaque box about its center; a
    /// whole-pixel move is the exact move.
    #[test]
    fn transform_scales_about_the_center_and_moves_exactly() {
        let mut s = block(10, 10, 8, 4);
        assert!(s.apply_cmd(&tf(2.0, 2.0, 0.0, 0.0, 0.0), None).unwrap());
        let Content::Pixels { img, alpha } = &s.layers[1].content else {
            panic!()
        };
        // Bilinear edges are soft by half a pixel: the box at half coverage.
        let b = half_box(alpha);
        assert_eq!((b.x, b.y, b.w, b.h), (6, 8, 16, 8), "{b:?}");
        assert_eq!((img.get(13, 11), alpha.get(13, 11)), ([255, 0, 0], 255));
        assert_eq!(alpha.get(4, 11), 0, "nothing far outside");
        let mut m = block(10, 10, 8, 4);
        assert!(m.apply_cmd(&tf(1.0, 1.0, 0.0, 3.0, -2.0), None).unwrap());
        let b = m.content_bounds(1).unwrap();
        assert_eq!((b.x, b.y, b.w, b.h), (13, 8, 8, 4));
        assert_eq!(m.content_bounds(1), {
            let mut o = block(10, 10, 8, 4);
            o.apply_cmd(&LayerCmd::Offset(3, -2), None).unwrap();
            o.content_bounds(1)
        });
    }

    /// A reduced copy averages blocks and keeps the layers' places.
    #[test]
    fn a_reduced_stack_averages_blocks() {
        let mut s = block(10, 8, 8, 4);
        let r = s.reduced(4);
        assert_eq!((r.w, r.h), (10, 8));
        let Content::Pixels { img, alpha } = &r.layers[1].content else {
            panic!()
        };
        assert_eq!((alpha.get(3, 2), img.get(3, 2)), (255, [255, 0, 0]));
        assert_eq!(alpha.get(2, 2), 127, "half of the block is covered");
        assert_eq!(alpha.get(0, 0), 0);
        assert_eq!(r.active, s.active);
        s.layers[1].mask = Some(Mask::full(40, 30));
        assert_eq!(s.reduced(3).layers[1].mask.as_ref().unwrap().w, 14);
    }

    /// M-12 (#448): an adjustment layer's mask under a transform hides
    /// what it uncovers: only what the mask showed is moved.
    #[test]
    fn transform_of_an_adjustment_mask_hides_what_it_uncovers() {
        let mut s = Stack::new(Image::new(40, 30, [0, 0, 0]));
        s.new_adjustment("invert", "Invert", Map::new());
        let mut m = Mask::empty(40, 30);
        for y in 10..20 {
            for x in 10..30 {
                m.set(x, y, 255);
            }
        }
        s.layers[1].mask = Some(m);
        assert!(s.apply_cmd(&tf(0.5, 0.5, 0.0, 0.0, 0.0), None).unwrap());
        let m = s.layers[1].mask.as_ref().unwrap();
        assert_eq!(m.get(0, 0), 0, "the corner stays hidden");
        assert_eq!(m.get(39, 29), 0);
        assert_eq!(m.get(20, 15), 255, "the middle still shows");
        assert_eq!(m.get(12, 11), 0, "the edge of the old area is hidden now");
        let mut t = s.clone();
        assert!(t.apply_cmd(&tf(1.0, 1.0, 40.0, 0.0, 0.0), None).unwrap());
        let m = t.layers[1].mask.as_ref().unwrap();
        assert_eq!((m.get(0, 0), m.get(39, 0)), (0, 0), "a turn too");
        assert!(t.apply_cmd(&tf(1.0, 1.0, 0.0, 5.0, 0.0), None).unwrap());
        let m = t.layers[1].mask.as_ref().unwrap();
        assert_eq!((m.get(0, 0), m.get(2, 15)), (0, 0), "a move too");
    }

    /// A quarter turn of a wide block stands it up (counter-clockwise, as
    /// Rotate), about the same center.
    #[test]
    fn transform_turns_counter_clockwise() {
        let mut s = block(10, 10, 8, 4);
        assert!(s.apply_cmd(&tf(1.0, 1.0, 90.0, 0.0, 0.0), None).unwrap());
        let b = s.content_bounds(1).unwrap();
        assert_eq!((b.x, b.y, b.w, b.h), (12, 8, 4, 8), "{b:?}");
        let Content::Pixels { alpha, .. } = &s.layers[1].content else {
            panic!()
        };
        assert_eq!(alpha.get(13, 9), 255, "a quarter turn is exact");
        // A block missing its bottom-right pixel: that corner goes to the
        // top right, (17.5, 13.5) about (14, 12) → (15.5, 8.5).
        let mut l = block(10, 10, 8, 4);
        if let Content::Pixels { alpha, .. } = &mut l.layers[1].content {
            alpha.set(17, 13, 0);
        }
        assert!(l.apply_cmd(&tf(1.0, 1.0, 90.0, 0.0, 0.0), None).unwrap());
        let Content::Pixels { alpha, .. } = &l.layers[1].content else {
            panic!()
        };
        assert_eq!(alpha.get(15, 8), 0);
        assert_eq!((alpha.get(12, 8), alpha.get(15, 15)), (255, 255));
    }

    /// M-10: text stays text under a proportional scale (its size and
    /// place follow) and becomes pixels under a turn or a free scale.
    #[test]
    fn transform_keeps_text_when_proportional() {
        let mut s = Stack::new(Image::new(200, 100, [0, 0, 0]));
        let spec = crate::text::TextSpec {
            text: "Hi".into(),
            size: 20.0,
            x: 10,
            y: 10,
            ..Default::default()
        };
        s.apply_cmd(&LayerCmd::NewText(spec), None).unwrap();
        let c = crate::ops::transform::center_of(s.content_bounds(1).unwrap());
        assert!(s.apply_cmd(&tf(2.0, 2.0, 0.0, 5.0, 0.0), None).unwrap());
        let t = s.active_layer().text.clone().expect("still text");
        assert_eq!(t.size, 40.0);
        // Its corner moves as every point does, about the content's center.
        let (x, y) = (
            (c.0 + 2.0 * (10.0 - c.0) + 5.0).round() as i32,
            (c.1 + 2.0 * (10.0 - c.1)).round() as i32,
        );
        assert_eq!((t.x, t.y), (x, y), "{t:?}");
        assert!(s.apply_cmd(&tf(1.0, 1.0, 10.0, 0.0, 0.0), None).unwrap());
        assert!(s.active_layer().text.is_none(), "a turn rasterizes");
        let mut f = Stack::new(Image::new(200, 100, [0, 0, 0]));
        f.apply_cmd(
            &LayerCmd::NewText(crate::text::TextSpec {
                text: "Hi".into(),
                size: 20.0,
                ..Default::default()
            }),
            None,
        )
        .unwrap();
        assert!(f.apply_cmd(&tf(2.0, 1.0, 0.0, 0.0, 0.0), None).unwrap());
        assert!(f.active_layer().text.is_none(), "a free scale rasterizes");
    }

    /// M-13, L-18: the position lock refuses every transform; the
    /// image-pixels lock allows a move alone.
    #[test]
    /// L-18 (the owner, 2026-10-24): Lock all protects the whole layer:
    /// it is not deleted or merged down; it can still be grouped and
    /// clipped, and the image flattened.
    fn lock_all_protects_the_whole_layer() {
        let mut s = block(10, 10, 8, 4);
        s.apply_cmd(&LayerCmd::Lock(LockKind::All), None).unwrap();
        let before = s.layers.len();
        assert_eq!(s.apply_cmd(&LayerCmd::Delete, None), Err(ALL_LOCKED.into()));
        assert_eq!(
            s.apply_cmd(&LayerCmd::MergeDown, None),
            Err(ALL_LOCKED.into())
        );
        assert_eq!(s.layers.len(), before);
        assert!(s.refused(&LayerCmd::Group).is_none());
        assert!(s.refused(&LayerCmd::Clip).is_none());
        assert!(s.refused(&LayerCmd::Flatten).is_none());
        // Another lock alone does not keep it from being deleted.
        s.apply_cmd(&LayerCmd::Lock(LockKind::All), None).unwrap();
        s.apply_cmd(&LayerCmd::Lock(LockKind::Position), None)
            .unwrap();
        assert!(s.apply_cmd(&LayerCmd::Delete, None).unwrap());
    }

    #[test]
    fn transform_locks() {
        let mut s = block(10, 10, 8, 4);
        s.apply_cmd(&LayerCmd::Lock(LockKind::Position), None)
            .unwrap();
        assert_eq!(
            s.apply_cmd(&tf(1.0, 1.0, 0.0, 1.0, 0.0), None),
            Err(POSITION_LOCKED.into())
        );
        s.apply_cmd(&LayerCmd::Lock(LockKind::Position), None)
            .unwrap();
        s.apply_cmd(&LayerCmd::Lock(LockKind::Image), None).unwrap();
        assert_eq!(
            s.apply_cmd(&tf(2.0, 2.0, 0.0, 0.0, 0.0), None),
            Err(PIXELS_LOCKED_TRANSFORM.into())
        );
        assert_eq!(
            s.apply_cmd(&tf(1.0, 1.0, 45.0, 0.0, 0.0), None),
            Err(PIXELS_LOCKED_TRANSFORM.into())
        );
        assert!(s.apply_cmd(&tf(1.0, 1.0, 0.0, 2.0, 0.0), None).unwrap());
        assert_eq!(s.content_bounds(1).unwrap().x, 12);
        // An adjustment layer without a mask has nothing to transform.
        let mut a = Stack::new(Image::new(10, 6, [0, 0, 0]));
        a.apply_cmd(
            &LayerCmd::AddAdjustment {
                op: "invert",
                params: Map::new(),
            },
            None,
        )
        .unwrap();
        assert!(!a.apply_cmd(&tf(2.0, 2.0, 0.0, 0.0, 0.0), None).unwrap());
    }

    /// M-11: with a selection the selected pixels are lifted (the hole is
    /// transparent, white on the bottom layer), placed transformed, and
    /// the selection follows them.
    #[test]
    fn transform_with_a_selection_lifts_the_selected_pixels() {
        let mut s = block(10, 10, 8, 4);
        let mut sel = Mask::empty(40, 30);
        for y in 10..14 {
            for x in 10..14 {
                sel.set(x, y, 255);
            }
        }
        let (changed, moved) = s
            .transform_active(&Affine::moved(10.0, 0.0), Some(&sel))
            .unwrap();
        assert!(changed);
        let Content::Pixels { alpha, img } = &s.layers[1].content else {
            panic!()
        };
        assert_eq!(alpha.get(11, 11), 0, "the hole is transparent");
        assert_eq!(alpha.get(15, 11), 255, "the rest stays");
        assert_eq!((alpha.get(21, 11), img.get(21, 11)), (255, [255, 0, 0]));
        let moved = moved.expect("the selection follows");
        let b = moved.bounds();
        assert_eq!((b.x, b.y, b.w, b.h), (20, 10, 4, 4));
        // On the bottom layer the hole is white (L-72).
        let mut bottom = Stack::new(Image::new(40, 30, [0, 0, 255]));
        bottom
            .transform_active(&Affine::moved(10.0, 0.0), Some(&sel))
            .unwrap();
        let Content::Pixels { alpha, img } = &bottom.layers[0].content else {
            panic!()
        };
        assert_eq!((img.get(11, 11), alpha.get(11, 11)), ([255, 255, 255], 255));
        assert_eq!(img.get(21, 11), [0, 0, 255]);
    }

    #[test]
    fn all_255_reads_every_byte() {
        for n in [0, 1, 7, 8, 9, 23, 64] {
            assert!(super::all_255(&vec![255; n]));
            for k in 0..n {
                let mut v = vec![255; n];
                v[k] = 254;
                assert!(!super::all_255(&v), "length {n}, byte {k}");
            }
        }
    }

    #[test]
    fn with_active_pixels_is_set_active_pixels_on_a_copy() {
        let mut s = Stack::new(Image::new(4, 3, [10, 20, 30]));
        s.new_layer();
        for new in [Image::new(4, 3, [1, 2, 3]), Image::new(4, 3, [0; 3])] {
            let mut want = s.clone();
            want.set_active_pixels(new.clone()).unwrap();
            assert_eq!(s.with_active_pixels(new), want);
        }
    }

    /// L-19: a clipped layer shows only where its base does, the group
    /// takes the base's opacity, and a clipped adjustment changes only the
    /// group.
    #[test]
    fn a_clipping_group_shows_where_its_base_does() {
        let (w, h) = (4, 1);
        let mut st = Stack::new(Image::new(w, h, [255, 255, 255]));
        // The base: red on the left half only.
        st.new_layer();
        if let Content::Pixels { img, alpha } = &mut st.layers[1].content {
            for x in 0..2 {
                img.px[x] = [255, 0, 0];
                alpha.data[x] = 255;
            }
        }
        // Blue everywhere, clipped to it.
        st.new_layer();
        if let Content::Pixels { img, alpha } = &mut st.layers[2].content {
            img.px.fill([0, 0, 255]);
            alpha.data.fill(255);
        }
        assert!(st.toggle_clip());
        let out = st.flattened();
        assert_eq!(
            out.px,
            vec![[0, 0, 255], [0, 0, 255], [255, 255, 255], [255, 255, 255]]
        );
        // The group takes the base's opacity.
        st.layers[1].opacity = 0;
        assert_eq!(st.flattened().px, vec![[255, 255, 255]; 4]);
        st.layers[1].opacity = 100;
        // Unclipped, blue covers everything.
        st.toggle_clip();
        assert_eq!(st.flattened().px, vec![[0, 0, 255]; 4]);
        // A clipped invert changes the base's red and nothing else.
        st.delete();
        st.select(1);
        st.new_adjustment("invert", "Invert", Map::new());
        assert!(st.layers[2].clipped || st.toggle_clip());
        assert_eq!(
            st.flattened().px,
            vec![
                [0, 255, 255],
                [0, 255, 255],
                [255, 255, 255],
                [255, 255, 255]
            ]
        );
    }

    /// L-19 (the owner, 2026-10-19): a new layer inside a group joins it;
    /// deleting the base releases its group; the bottom is never clipped.
    #[test]
    fn clipping_groups_hold_together() {
        let mut st = Stack::new(Image::new(2, 2, [9, 9, 9]));
        assert!(!st.toggle_clip(), "the bottom layer has no base");
        st.new_layer();
        st.toggle_clip();
        st.new_layer();
        assert!(st.layers[2].clipped, "joined the group");
        st.select(0);
        st.delete();
        assert!(
            st.layers.iter().all(|l| !l.clipped),
            "{:?}",
            st.layers.iter().map(|l| l.clipped).collect::<Vec<_>>()
        );
    }

    /// L-100: a Pass Through group's adjustment reaches what is below the
    /// group; in a Normal group it changes only the group; the group's
    /// opacity fades its contents; a hidden group hides them.
    #[test]
    fn groups_draw_as_photoshop_does() {
        // White below; inside the group a red square on the left half and
        // an invert adjustment above it.
        let mut st = Stack::new(Image::new(4, 1, [255, 255, 255]));
        st.new_layer();
        if let Content::Pixels { img, alpha } = &mut st.layers[1].content {
            for x in 0..2 {
                img.px[x] = [255, 0, 0];
                alpha.data[x] = 255;
            }
        }
        st.new_adjustment("invert", "Invert", Map::new());
        // Group the red layer, then put the invert into the group too.
        st.select(1);
        assert!(st.group("G".into()));
        st.select(3);
        assert!(st.move_down(), "into the open group");
        assert_eq!(
            st.layers.iter().map(|l| l.depth).collect::<Vec<_>>(),
            vec![0, 1, 1, 0]
        );
        // Pass Through: the invert reaches the white below too.
        assert_eq!(
            st.flattened().px,
            vec![[0, 255, 255], [0, 255, 255], [0, 0, 0], [0, 0, 0]]
        );
        // Normal: the group is drawn on its own; the invert changes only it.
        st.layers[3].blend = BlendMode::Normal;
        assert_eq!(
            st.flattened().px,
            vec![
                [0, 255, 255],
                [0, 255, 255],
                [255, 255, 255],
                [255, 255, 255]
            ]
        );
        // Half the group's opacity: halfway between white and cyan.
        st.layers[3].opacity = 50;
        let p = st.flattened().px[0];
        assert!(
            p[0] > 120 && p[0] < 135 && p[1] == 255 && p[2] == 255,
            "{p:?}"
        );
        // Hidden: only white.
        st.layers[3].opacity = 100;
        st.layers[3].visible = false;
        assert_eq!(st.flattened().px, vec![[255, 255, 255]; 4]);
    }

    /// L-100: Merge group makes the group one layer that looks the same.
    #[test]
    fn merging_a_group_keeps_its_look() {
        let mut st = Stack::new(Image::new(3, 1, [10, 200, 30]));
        st.new_layer();
        if let Content::Pixels { img, alpha } = &mut st.layers[1].content {
            img.px[0] = [250, 0, 0];
            alpha.data[0] = 255;
        }
        st.group("G".into());
        st.layers[2].opacity = 60;
        let before = st.flattened();
        assert!(st.merge_down());
        assert_eq!(st.layers.len(), 2);
        assert!(st.layers[1].is_pixels() && st.layers[1].depth == 0);
        let after = st.flattened();
        for (a, b) in before.px.iter().zip(&after.px) {
            assert!(
                (0..3).all(|c| (a[c] as i32 - b[c] as i32).abs() <= 1),
                "{a:?} {b:?}"
            );
        }
    }
}

#[cfg(test)]
mod frequency_separation_tests {
    use super::*;
    use crate::core::Image;
    use serde_json::json;

    /// A smooth gradient with a fine texture: what a photo of skin is.
    fn textured(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let base = 60.0 + 120.0 * x as f32 / w as f32;
                let tex = if (x * 7 + y * 13) % 5 < 2 { 9.0 } else { -9.0 };
                let v = (base + tex).clamp(0.0, 255.0) as u8;
                img.set(x, y, [v, (v as f32 * 0.8) as u8, (v as f32 * 0.7) as u8]);
            }
        }
        img
    }

    fn params(radius: i64) -> Map<String, Value> {
        json!({"radius": radius}).as_object().unwrap().clone()
    }

    fn split(radius: i64) -> (Stack, Image) {
        let img = textured(64, 40);
        let mut st = Stack::new(img.clone());
        let op = catalog::find("frequency_separation").unwrap();
        st.transform(op, &params(radius), None).unwrap();
        (st, img)
    }

    /// The layer becomes two: its blur and, above it, the detail in Linear
    /// light; together they look as the picture did, to a level.
    #[test]
    fn the_two_layers_give_the_picture_back() {
        let (st, img) = split(5);
        assert_eq!(st.layers.len(), 2);
        assert_eq!(st.layers[1].blend, BlendMode::LinearLight);
        assert_eq!(st.active, 1, "the detail layer is active");
        assert!(
            st.layers[0].name.ends_with("low frequency"),
            "{}",
            st.layers[0].name
        );
        assert!(
            st.layers[1].name.ends_with("high frequency"),
            "{}",
            st.layers[1].name
        );
        let back = st.flattened();
        let worst = img
            .px
            .iter()
            .zip(&back.px)
            .flat_map(|(a, b)| (0..3).map(move |c| (a[c] as i32 - b[c] as i32).abs()))
            .max()
            .unwrap();
        assert!(worst <= 2, "off by {worst}");
        // The low layer is smoother than the picture; the high holds the texture.
        let Content::Pixels { img: low, .. } = &st.layers[0].content else {
            panic!()
        };
        let Content::Pixels { img: high, .. } = &st.layers[1].content else {
            panic!()
        };
        let roughness = |i: &Image| {
            (1..i.w)
                .map(|x| (i.get(x, 20)[0] as i32 - i.get(x - 1, 20)[0] as i32).abs())
                .sum::<i32>()
        };
        assert!(
            roughness(low) < roughness(&img) / 2,
            "{} {}",
            roughness(low),
            roughness(&img)
        );
        assert!(
            (high.get(30, 20)[0] as i32 - 128).abs() < 30,
            "the detail is about middle gray"
        );
    }

    /// Retouching the low layer changes the colors and leaves the texture:
    /// a flat fill there gives a flat color with the texture on it.
    #[test]
    fn the_low_layer_can_be_retouched_without_the_texture() {
        let (mut st, img) = split(5);
        if let Content::Pixels { img: low, .. } = &mut st.layers[0].content {
            for p in &mut low.px {
                *p = [100, 100, 100];
            }
        }
        let out = st.flattened();
        // The color is the fill's; the texture's steps are the picture's own.
        let step = |i: &Image, x: usize| i.get(x + 1, 20)[0] as i32 - i.get(x, 20)[0] as i32;
        let (mut agree, mut n) = (0, 0);
        for x in 10..50 {
            let o = img.get(x + 1, 20)[0] as i32 - img.get(x, 20)[0] as i32;
            if o.abs() > 8 {
                n += 1;
                agree += (step(&out, x) * o > 0) as i32;
            }
        }
        assert!(n > 8 && agree * 10 >= n * 8, "{agree}/{n}");
        assert!((out.get(30, 20)[0] as i32 - 100).abs() < 25);
    }

    /// Other layers than a pixel layer, a locked one and a 16-bit one are
    /// refused in words, and nothing changes.
    #[test]
    fn refusals_change_nothing() {
        let op = catalog::find("frequency_separation").unwrap();
        // An adjustment layer.
        let mut st = Stack::new(textured(32, 20));
        st.new_adjustment("invert", "Invert", Map::new());
        let before = st.layers.len();
        let e = st.transform(op, &params(4), None).unwrap_err();
        assert!(e.contains("pixel layer"), "{e}");
        assert_eq!(st.layers.len(), before);
        // A locked layer.
        let mut st = Stack::new(textured(32, 20));
        st.active_layer_mut().lock.image = true;
        assert!(st.transform(op, &params(4), None).is_err());
        assert_eq!(st.layers.len(), 1);
        // A 16-bit layer.
        let mut st = Stack::new(textured(32, 20));
        st.set_bits(crate::depth::Bits::B16);
        let e = st.transform(op, &params(4), None).unwrap_err();
        assert!(e.contains("8-bit"), "{e}");
        assert_eq!(st.layers.len(), 1);
    }

    /// Through a document: one History step, and Undo gives one layer back.
    #[test]
    fn it_is_one_history_step_through_a_document() {
        use crate::engine::Document;
        let img = textured(48, 30);
        let mut doc = Document::new(img.clone(), None);
        doc.apply(
            "frequency_separation",
            &params(4),
            &catalog::Images::new(),
            Default::default(),
        )
        .unwrap();
        assert_eq!(doc.stack.layers.len(), 2);
        assert_eq!(doc.history.len(), 1);
        doc.undo();
        assert_eq!(doc.stack.layers.len(), 1);
        assert_eq!(doc.stack.flattened(), img);
    }
}
