//! The generative commands (docs/requirements/assistant.md, AS-88 to
//! AS-91): Generative fill, Generative expand and New from a description
//! send their material straight to the picture model, with no chat model,
//! through the editor's own `generate_material` and `generate_place`.
//! Pure: what is asked and where; the window and the waiting are the UI's.

use serde_json::{Value, json};

use super::{Material, Mcp, ModelSettings, material, outcome, picture, place_args, rpc};
use crate::core::{Image, Mask, Rect};

/// Which command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fill,
    Expand,
    Text,
}

impl Kind {
    /// The command's name, as in its menu.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Fill => crate::i18n::n_("Generative fill"),
            Kind::Expand => crate::i18n::n_("Generative expand"),
            Kind::Text => crate::i18n::n_("New from a description"),
        }
    }

    /// [`Self::title`] in the interface's language.
    pub fn ui_title(self) -> &'static str {
        crate::i18n::tr(self.title())
    }
}

/// AS-89: what empty words ask for.
pub const FILL_NATURALLY: &str =
    "fill this area in naturally, matching and continuing its surroundings, adding nothing new";
/// AS-90: what a new border is asked to become.
/// RE-3: the longest side, in pixels, the picture model works at. An area
/// longer than this is scaled down for the model and its answer scaled back
/// up, so the result is softer than the photo around it.
pub const MODEL_SIDE: usize = 1024;

/// RE-3: the area as the photo, with the model's `generated` picture in the
/// hole and the fine texture of the photo around the hole added to it, so
/// a large area made at the model's size is not softer than its surroundings.
/// `k` is the model's size over the area's (below 1: scaled down).
pub fn match_grain(
    orig: &crate::core::Image,
    generated: &crate::core::Image,
    hole: &crate::core::Mask,
    k: f32,
) -> crate::core::Image {
    let mut filled = orig.clone();
    for (i, &m) in hole.data.iter().enumerate() {
        if m > 0 {
            filled.px[i] = generated.px[i];
        }
    }
    crate::ops::develop::detail::add_detail(orig, &filled, hole, (0.5 / k).max(1.0), 1)
}

/// Whether the model's result for this area is placed at less than the
/// photo's own resolution (RE-3).
pub fn is_softer(area: &crate::core::Rect) -> bool {
    area.w.max(area.h) > MODEL_SIDE
}

/// RE-3: whether matching the photo's grain does anything for this area: the
/// model saw it scaled down to less than 0.75 of its size.
pub fn grain_applies(area: &crate::core::Rect) -> bool {
    area.w.max(area.h) as f64 > MODEL_SIDE as f64 / 0.75
}

/// RE-3: whether the result of a fill is softer than the photo and the
/// person should be told: the area was scaled down, and the grain pass (if
/// asked for) did not run.
pub fn says_softer(area: &crate::core::Rect, grain: bool) -> bool {
    is_softer(area) && !(grain && grain_applies(area))
}

pub const CONTINUE: &str = "Zoom out the camera to show the wider scene around this photo: replace the plain gray border with the scene that continues beyond each edge, at the same scale, with the same light, colors and perspective, as one seamless photograph with no frame, border or seam. Keep the photo in the middle unchanged";
/// AS-91: a picture from words alone, over the whole (blank) frame.
pub const NEW_PICTURE: &str = "replace the whole blank picture with a new picture of";

/// AS-89: said when Generative fill is chosen with nothing selected.
pub const SELECT_FIRST: &str = crate::i18n::n_(
    "Select the area to fill first (a rectangle, the lasso, Select subject…), then choose Generative fill.",
);

/// What the picture model is asked, from the person's words.
pub fn model_prompt(kind: Kind, words: &str) -> String {
    let w = words.trim();
    match kind {
        Kind::Fill if w.is_empty() => FILL_NATURALLY.into(),
        Kind::Fill => w.into(),
        Kind::Expand if w.is_empty() => CONTINUE.into(),
        Kind::Expand => format!("{CONTINUE}; the new area shows {w}"),
        Kind::Text => format!("{NEW_PICTURE} {w}"),
    }
}

/// The layer's and the History step's name: the words, or what was done.
pub fn layer_name(kind: Kind, words: &str) -> String {
    match words.trim() {
        "" => match kind {
            Kind::Fill => "fill",
            Kind::Expand => "expand",
            Kind::Text => "picture",
        }
        .into(),
        w => w.into(),
    }
}

/// A command ready to run: what it is and the person's words.
#[derive(Clone, Debug)]
pub struct Job {
    pub kind: Kind,
    pub words: String,
    /// RE-3: give a large area the photo's own grain (Fill only).
    pub grain: bool,
}

impl Job {
    /// The material from the editor (AS-30): the area and the mask of the
    /// active image's selection; the whole picture for a border or a new
    /// picture (AS-90, AS-91).
    pub fn material(&self, mcp: &mut Mcp) -> Result<Material, String> {
        if self.kind == Kind::Text && self.words.trim().is_empty() {
            return Err(crate::i18n::en_args("Describe the picture first.", &[]));
        }
        let args = json!({
            "prompt": model_prompt(self.kind, &self.words),
            "whole": self.kind != Kind::Fill,
        });
        let r = rpc(
            mcp,
            1,
            "tools/call",
            json!({"name": "generate_material", "arguments": args}),
        )?;
        material(&outcome(&r))
    }

    /// The model's picture placed as the masked layer (AS-30), named by
    /// the words; the editor's account of it.
    pub fn place(&self, mcp: &mut Mcp, m: &Material, png: &[u8]) -> Result<String, String> {
        let mut args = place_args(m, png, None);
        args["prompt"] = json!(layer_name(self.kind, &self.words));
        if self.grain && self.kind == Kind::Fill {
            args["match_grain"] = json!(true);
        }
        let r = rpc(
            mcp,
            2,
            "tools/call",
            json!({"name": "generate_place", "arguments": args}),
        )?;
        let o = outcome(&r);
        if o.error { Err(o.text) } else { Ok(o.text) }
    }
}

/// The picture model's name, for "Generating with …".
pub fn model_name(s: &ModelSettings) -> String {
    let name = picture::PROVIDERS
        .iter()
        .find(|(id, _)| *id == s.picture_provider)
        .map_or("the picture model", |(_, n)| n);
    if s.picture_provider == "local" {
        name.to_lowercase()
    } else {
        name.to_string()
    }
}

/// AS-90: which sides a border goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

impl Sides {
    pub const ALL: Sides = Sides {
        left: true,
        top: true,
        right: true,
        bottom: true,
    };

    pub fn any(self) -> bool {
        self.left || self.top || self.right || self.bottom
    }
}

/// AS-90: the amount offered first: a quarter of the shorter side.
pub fn default_amount(w: usize, h: usize) -> usize {
    (w.min(h) / 4).clamp(1, MAX_AMOUNT)
}

pub const MAX_AMOUNT: usize = 5000;

/// AS-90: Canvas size's parameters for `amount` pixels on `sides` of a
/// `w` x `h` picture (relative, anchored opposite the sides, the new area
/// white below and transparent above), and where the picture lands in
/// the grown canvas. None when no side is chosen or nothing is added.
pub fn expand_canvas(w: usize, h: usize, amount: usize, sides: Sides) -> Option<(Value, Rect)> {
    if !sides.any() || amount == 0 {
        return None;
    }
    // The anchor's column and row: the picture stays where nothing is
    // added (both sides: the middle).
    let place = |before: bool, after: bool| match (before, after) {
        (true, true) | (false, false) => 1,
        (true, false) => 2,
        (false, true) => 0,
    };
    let anchor = [
        ["top_left", "top", "top_right"],
        ["left", "center", "right"],
        ["bottom_left", "bottom", "bottom_right"],
    ][place(sides.top, sides.bottom)][place(sides.left, sides.right)];
    let n = |a: bool, b: bool| amount * (a as usize + b as usize);
    let params = json!({
        "width": n(sides.left, sides.right),
        "height": n(sides.top, sides.bottom),
        "relative": true,
        "anchor": anchor,
        "background": "#ffffff",
    });
    let at = Rect {
        x: if sides.left { amount } else { 0 },
        y: if sides.top { amount } else { 0 },
        w,
        h,
    };
    Some((params, at))
}

/// AS-90: grows the active image's canvas for the border, as Canvas size
/// (one History step); where the picture now is in it.
pub fn grow(
    mcp: &mut Mcp,
    (w, h): (usize, usize),
    amount: usize,
    sides: Sides,
) -> Result<Rect, String> {
    let (params, at) = expand_canvas(w, h, amount, sides)
        .ok_or_else(|| crate::i18n::en_args("Choose at least one side.", &[]))?;
    let r = rpc(
        mcp,
        3,
        "tools/call",
        json!({"name": "apply", "arguments": {"operation": "canvas_size", "parameters": params}}),
    )?;
    let o = outcome(&r);
    if o.error { Err(o.text) } else { Ok(at) }
}

/// AS-90: how far the new area's soft edge reaches into the picture.
pub const RAMP: usize = 8;

/// AS-90: the selection of the new area of a `w` x `h` canvas holding the
/// picture at `at`: all of the new area, fading out over `RAMP` pixels
/// inside the picture along the sides that grew (less for a small
/// picture), so the generated border blends in; the rest of the picture
/// is not selected.
pub fn border_mask(w: usize, h: usize, at: Rect, sides: Sides) -> Mask {
    // At least RAMP, and a tenth of the picture's short side: the
    // model's colors differ a little from the picture's, and a wider fade
    // hides the join (an 8-pixel one showed as a frame).
    let ramp = RAMP.max(at.w.min(at.h) / 10).min(at.w / 4).min(at.h / 4);
    let mut m = Mask {
        w,
        h,
        data: vec![255; w * h],
    };
    for y in at.y..(at.y + at.h).min(h) {
        for x in at.x..(at.x + at.w).min(w) {
            let (dx, dy) = (x - at.x, y - at.y);
            let d = [
                (sides.left, dx),
                (sides.right, at.w - 1 - dx),
                (sides.top, dy),
                (sides.bottom, at.h - 1 - dy),
            ]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, d)| *d)
            .min()
            .unwrap_or(usize::MAX);
            m.data[y * w + x] = if d < ramp {
                (255 * (ramp - d) / (ramp + 1)) as u8
            } else {
                0
            };
        }
    }
    m
}

/// AS-90: what the picture model is shown for a new border: plain middle
/// gray, which the instruction (CONTINUE) names. Editing models keep much
/// of what they are shown, so a white border came back as a pale haze;
/// tried on a local FLUX.2 klein, a gray border with an explicit
/// outpainting instruction came back as sky, street and houses. Only the
/// copy sent to the model changes. `mask` is white where the border is; a
/// picture with no unmasked part (a new picture from words) is returned
/// unchanged.
pub fn prefill_border(area: &Image, mask: &Image) -> Image {
    if !mask.px.iter().any(|p| p[0] == 0) {
        return area.clone();
    }
    const GRAY: u32 = 128;
    let mut out = area.clone();
    // Gray only where the mask is full: the fade into the picture (the
    // ramp) is still picture, shown whole so the model continues it.
    for (o, m) in out.px.iter_mut().zip(&mask.px) {
        if m[0] == 255 {
            *o = [GRAY as u8; 3];
        }
    }
    out
}

/// AS-91: the sizes offered, the first the default.
pub const SIZES: [(&str, usize, usize); 4] = [
    (crate::i18n::n_("Square"), 1024, 1024),
    (crate::i18n::n_("Landscape"), 1536, 1024),
    (crate::i18n::n_("Portrait"), 1024, 1536),
    (crate::i18n::n_("Wide"), 1920, 1080),
];

/// AS-91: the largest side of a new picture.
pub const MAX_SIDE: usize = 8192;

/// AS-91: whether a new picture of `w` x `h` can be made.
pub fn valid_size(w: usize, h: usize) -> bool {
    (1..=MAX_SIDE).contains(&w) && (1..=MAX_SIDE).contains(&h)
}

#[cfg(test)]
mod tests {
    /// RE-3: only an area longer than the model's size is softer.
    #[test]
    fn a_large_area_is_softer_than_the_photo() {
        let r = |w, h| crate::core::Rect { x: 0, y: 0, w, h };
        assert!(!is_softer(&r(1024, 700)));
        assert!(is_softer(&r(1025, 10)));
        assert!(is_softer(&r(300, 3000)));
        // The grain pass starts above about 1365 pixels; it removes the note
        // only where it ran.
        assert!(!grain_applies(&r(1365, 900)) && grain_applies(&r(1366, 900)));
        assert!(says_softer(&r(1200, 800), true), "grain asked, but not run");
        assert!(!says_softer(&r(1500, 1000), true), "grain ran");
        assert!(says_softer(&r(1500, 1000), false));
        assert!(!says_softer(&r(1000, 800), false));
    }

    use super::*;

    /// AS-90: the new border is shown to the model as plain gray, which the
    /// instruction names, not white; the picture itself is unchanged.
    #[test]
    fn a_new_border_is_shown_as_gray() {
        let (w, h) = (60, 40);
        let mut area = Image::new(w, h, [255, 255, 255]);
        let mut mask = Image::new(w, h, [255, 255, 255]);
        for y in 10..30 {
            for x in 15..45 {
                area.set(x, y, [200, 40, 40]);
                mask.set(x, y, [0, 0, 0]);
            }
        }
        let out = prefill_border(&area, &mask);
        assert_eq!(
            out.get(20, 20),
            area.get(20, 20),
            "the picture is unchanged"
        );
        assert_eq!(out.get(2, 2), [128, 128, 128], "the border is plain gray");
        assert_eq!(out.get(57, 20), [128, 128, 128]);
        // A new picture from words: nothing to carry out.
        let blank = Image::new(8, 8, [255, 255, 255]);
        assert_eq!(prefill_border(&blank, &blank).px, blank.px);
    }
    use crate::assistant::picture::Generator;
    use crate::core::Image;
    use crate::engine::{Document, Session};

    /// A picture model that paints the area it is sent green and checks
    /// what it was asked.
    struct Green(String);

    impl Generator for Green {
        fn generate(&self, prompt: &str, area: &str, mask: &str) -> Result<Vec<u8>, String> {
            assert_eq!(prompt, self.0);
            let a =
                crate::formats::load_bytes(&picture::decode_base64(area).unwrap(), None).unwrap();
            let m =
                crate::formats::load_bytes(&picture::decode_base64(mask).unwrap(), None).unwrap();
            assert_eq!((a.w, a.h), (m.w, m.h));
            crate::formats::encode(
                &Image::new(a.w, a.h, [0, 200, 0]),
                crate::formats::Format::Png,
            )
            .map_err(|e| e.to_string())
        }
        fn describe(&self) -> String {
            "green".into()
        }
    }

    fn session(w: usize, h: usize) -> Session {
        let mut s = Session::default();
        s.add(Document::new(Image::new(w, h, [10, 20, 30]), None));
        s
    }

    fn call(s: &mut Session, name: &str, args: Value) -> Value {
        let body = json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
                          "params": {"name": name, "arguments": args}})
        .to_string();
        serde_json::from_str(&crate::mcp::handle(s, &body).unwrap()).unwrap()
    }

    /// AS-89: empty words fill in naturally, named "fill"; words are sent
    /// as they are. AS-90, AS-91 ask to continue the picture and to make
    /// one.
    #[test]
    fn the_words_sent_and_the_names() {
        assert_eq!(model_prompt(Kind::Fill, "  "), FILL_NATURALLY);
        assert_eq!(model_prompt(Kind::Fill, " a boat "), "a boat");
        assert_eq!(layer_name(Kind::Fill, ""), "fill");
        assert_eq!(layer_name(Kind::Fill, "a boat"), "a boat");
        assert_eq!(model_prompt(Kind::Expand, ""), CONTINUE);
        // AS-90: asked to zoom out at the same scale (asked only to
        // continue the scene, the model drew a separate picture around it).
        assert!(CONTINUE.starts_with("Zoom out") && CONTINUE.contains("same scale"));
        assert!(CONTINUE.contains("gray border") && CONTINUE.contains("no frame"));
        assert!(model_prompt(Kind::Expand, "a beach").ends_with("the new area shows a beach"));
        assert_eq!(layer_name(Kind::Expand, ""), "expand");
        assert_eq!(
            model_prompt(Kind::Text, "a red fox"),
            format!("{NEW_PICTURE} a red fox")
        );
        assert_eq!(Kind::Text.title(), "New from a description");
    }

    /// AS-88: the direct path: the material from the editor, the picture
    /// model, the result placed as one step, with no chat model.
    #[test]
    fn generative_fill_places_the_models_picture_in_one_step() {
        let mut s = session(200, 100);
        let job = Job {
            kind: Kind::Fill,
            words: String::new(),
            grain: false,
        };
        let mut mcp = |body: &str| crate::mcp::handle(&mut s, body);
        let e = job.material(&mut mcp).unwrap_err();
        assert!(e.contains("select where"), "{e}");
        call(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 80, "y": 40, "width": 40, "height": 20}),
        );
        let mut mcp = |body: &str| crate::mcp::handle(&mut s, body);
        let m = job.material(&mut mcp).unwrap();
        assert_eq!(m.prompt, FILL_NATURALLY);
        // Around the selection, not the whole picture.
        assert_eq!((m.rect.x, m.rect.y, m.rect.w, m.rect.h), (60, 24, 80, 52));
        let png = Green(FILL_NATURALLY.into())
            .generate(&m.prompt, &m.area, &m.mask)
            .unwrap();
        let said = job.place(&mut mcp, &m, &png).unwrap();
        assert!(said.starts_with("Generate: fill"), "{said}");
        let img = s.image(&s.list()[0].0).unwrap();
        assert_eq!(img.get(100, 50), [0, 200, 0], "inside the selection");
        assert_eq!(img.get(65, 30), [10, 20, 30], "outside it");
    }

    /// AS-91: a description is needed before anything is sent.
    #[test]
    fn a_new_picture_needs_words() {
        let mut s = session(64, 64);
        let mut mcp = |body: &str| crate::mcp::handle(&mut s, body);
        let job = Job {
            kind: Kind::Text,
            words: " ".into(),
            grain: false,
        };
        assert_eq!(
            job.material(&mut mcp).unwrap_err(),
            "Describe the picture first."
        );
    }

    /// AS-90: the sides as Canvas size: anchored opposite them, the
    /// picture where it lands, and the grown canvas sent whole.
    #[test]
    fn sides_become_a_canvas_size() {
        assert!(expand_canvas(10, 10, 5, Sides::ALL.with(false, false, false, false)).is_none());
        assert!(expand_canvas(10, 10, 0, Sides::ALL).is_none());
        let (p, at) = expand_canvas(100, 50, 20, Sides::ALL).unwrap();
        assert_eq!(
            (p["width"].clone(), p["height"].clone(), p["anchor"].clone()),
            (json!(40), json!(40), json!("center"))
        );
        assert_eq!((at.x, at.y, at.w, at.h), (20, 20, 100, 50));
        let right = Sides::ALL.with(false, false, true, false);
        let (p, at) = expand_canvas(100, 50, 30, right).unwrap();
        assert_eq!(
            (p["width"].clone(), p["height"].clone(), p["anchor"].clone()),
            (json!(30), json!(0), json!("left"))
        );
        assert_eq!((at.x, at.y), (0, 0));
        let (p, at) = expand_canvas(100, 50, 7, Sides::ALL.with(true, true, false, false)).unwrap();
        assert_eq!(p["anchor"], "bottom_right");
        assert_eq!((at.x, at.y), (7, 7));
        // Applied through the editor: the picture lands at `at`.
        for sides in [right, Sides::ALL, Sides::ALL.with(true, false, false, true)] {
            let mut s = session(100, 50);
            let mut mcp = |body: &str| crate::mcp::handle(&mut s, body);
            let at = grow(&mut mcp, (100, 50), 30, sides).unwrap();
            let img = s.image(&s.list()[0].0).unwrap();
            assert_eq!(img.get(at.x, at.y), [10, 20, 30], "{sides:?}");
            assert_eq!(
                (img.w, img.h),
                (
                    100 + 30 * (sides.left as usize + sides.right as usize),
                    50 + 30 * (sides.top as usize + sides.bottom as usize)
                )
            );
            // The new area is white on the bottom layer.
            let corner = if sides.left {
                (0, at.y)
            } else {
                (img.w - 1, at.y)
            };
            assert_eq!(img.get(corner.0, corner.1), [255, 255, 255], "{sides:?}");
        }
    }

    impl Sides {
        fn with(self, left: bool, top: bool, right: bool, bottom: bool) -> Sides {
            Sides {
                left,
                top,
                right,
                bottom,
            }
        }
    }

    /// AS-90: the new area is selected, fading out over 8 pixels into
    /// the picture on the sides that grew; the rest is not selected.
    #[test]
    fn the_new_area_is_selected_with_a_soft_join() {
        let at = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 60,
        };
        let right = Sides {
            left: false,
            top: false,
            right: true,
            bottom: false,
        };
        let m = border_mask(130, 60, at, right);
        assert_eq!(m.data[10 * 130 + 120], 255, "the new area");
        assert_eq!(m.data[10 * 130 + 100], 255, "its first column");
        let edge = m.data[10 * 130 + 99];
        assert!(edge > 200 && edge < 255, "{edge}");
        assert!(m.data[10 * 130 + 95] < edge);
        assert!(m.data[10 * 130 + 92] > 0);
        assert_eq!(m.data[10 * 130 + 91], 0, "past the 8 pixels");
        assert_eq!(m.data[10 * 130], 0, "the left edge did not grow");
        assert_eq!(m.data[30 * 130 + 50], 0, "the middle");
        // All sides: the generate area is then the whole canvas.
        let at = Rect {
            x: 20,
            y: 20,
            w: 100,
            h: 60,
        };
        let m = border_mask(140, 100, at, Sides::ALL);
        assert_eq!(m.data[0], 255);
        assert_eq!(m.data[50 * 140 + 70], 0);
        let b = crate::engine::catalog::mask_bounds(&m).unwrap();
        assert_eq!((b.x, b.y, b.w, b.h), (0, 0, 140, 100));
        // A tiny picture keeps most of itself.
        let tiny = Rect {
            x: 2,
            y: 2,
            w: 8,
            h: 8,
        };
        let m = border_mask(12, 12, tiny, Sides::ALL);
        assert_eq!(m.data[6 * 12 + 6], 0);
    }

    /// AS-90: Generative expand on the whole picture: a border on the
    /// right sends the whole grown canvas, not a strip around the border.
    #[test]
    fn an_expand_sends_the_whole_picture() {
        let mut s = session(300, 100);
        let right = Sides {
            left: false,
            top: false,
            right: true,
            bottom: false,
        };
        let mut mcp = |body: &str| crate::mcp::handle(&mut s, body);
        let at = grow(&mut mcp, (300, 100), 100, right).unwrap();
        assert_eq!(
            grow(
                &mut mcp,
                (400, 100),
                10,
                right.with(false, false, false, false)
            )
            .unwrap_err(),
            "Choose at least one side."
        );
        // The border selected as a rectangle (the UI sets the soft mask).
        call(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 300, "y": 0, "width": 100, "height": 100}),
        );
        let job = Job {
            kind: Kind::Expand,
            words: "the sea".into(),
            grain: false,
        };
        let mut mcp = |body: &str| crate::mcp::handle(&mut s, body);
        let m = job.material(&mut mcp).unwrap();
        assert_eq!((m.rect.x, m.rect.y, m.rect.w, m.rect.h), (0, 0, 400, 100));
        let png = Green(model_prompt(Kind::Expand, "the sea"))
            .generate(&m.prompt, &m.area, &m.mask)
            .unwrap();
        job.place(&mut mcp, &m, &png).unwrap();
        let img = s.image(&s.list()[0].0).unwrap();
        assert_eq!(img.get(350, 50), [0, 200, 0], "the border");
        assert_eq!(img.get(at.x + 10, 50), [10, 20, 30], "the picture");
    }

    #[test]
    fn sizes_and_amounts() {
        assert_eq!((SIZES[0].1, SIZES[0].2), (1024, 1024));
        assert!(valid_size(1, 1) && valid_size(MAX_SIDE, MAX_SIDE));
        assert!(!valid_size(0, 10) && !valid_size(10, MAX_SIDE + 1));
        assert_eq!(default_amount(800, 600), 150);
        assert_eq!(default_amount(2, 2), 1);
        assert_eq!(default_amount(100_000, 90_000), MAX_AMOUNT);
    }

    #[test]
    fn the_models_name() {
        let mut s = ModelSettings::default();
        assert_eq!(model_name(&s), "Google Gemini");
        s.picture_provider = "local".into();
        assert_eq!(model_name(&s), "a server on this computer");
    }

    /// AS-90 by hand, against a picture server on this computer:
    /// `PIXTORIUM_EXPAND_OUT=dir cargo test --lib expand_live -- --ignored`
    /// expands the sample photo and writes what the model returned and
    /// the result there.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore]
    fn expand_live() {
        use crate::assistant::picture::{Generator, MaskStyle};
        let out = std::path::PathBuf::from(std::env::var("PIXTORIUM_EXPAND_OUT").unwrap());
        let sample = crate::engine::lessons::sample();
        let (w, h) = (sample.w, sample.h);
        let mut s = Session::default();
        s.add(Document::new(sample, None));
        let amount = default_amount(w, h);
        let mut mcp = |body: &str| crate::mcp::handle(&mut s, body);
        let at = grow(&mut mcp, (w, h), amount, Sides::ALL).unwrap();
        let (gw, gh) = (w + 2 * amount, h + 2 * amount);
        let m = border_mask(gw, gh, at, Sides::ALL);
        s.get(None)
            .unwrap()
            .1
            .set_selection("Select the new area", Some(m));
        let job = Job {
            kind: Kind::Expand,
            words: String::new(),
            grain: false,
        };
        let mut mcp = |body: &str| crate::mcp::handle(&mut s, body);
        let mat = job.material(&mut mcp).unwrap();
        let g = crate::assistant::provider::EditsPictures {
            root: crate::assistant::presets::api_root(crate::assistant::picture::LOCAL_URL),
            key: None,
            model: String::new(),
            style: MaskStyle::White,
            label: "local".into(),
        };
        // PIXTORIUM_EXPAND_PROMPT tries other words.
        let prompt = std::env::var("PIXTORIUM_EXPAND_PROMPT").unwrap_or(mat.prompt.clone());
        let sent = crate::assistant::picture::decode_base64(&mat.area).unwrap();
        std::fs::write(out.join("sent.png"), &sent).unwrap();
        let png = g.generate(&prompt, &mat.area, &mat.mask).unwrap();
        std::fs::write(out.join("raw.png"), &png).unwrap();
        job.place(&mut mcp, &mat, &png).unwrap();
        let img = s.image(&s.list()[0].0).unwrap();
        std::fs::write(
            out.join("result.png"),
            crate::formats::encode(&img, crate::formats::Format::Png).unwrap(),
        )
        .unwrap();
    }
}
