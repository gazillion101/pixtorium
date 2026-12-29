//! The assistant behind the prompt bar: a language model that edits the
//! open images by calling Pixtorium's own tools, the same MCP tools any
//! outside agent uses (it is an in-process MCP client). Its policy, the
//! check after a content edit and the honest record are
//! docs/requirements/assistant.md and spec/Assistant.agda.

pub mod discover;
pub mod eyes;
pub mod generative;
#[cfg(not(target_arch = "wasm32"))]
pub mod generator;
#[cfg(not(target_arch = "wasm32"))]
pub mod grammar;
pub mod language;
#[cfg(not(target_arch = "wasm32"))]
pub mod local;
pub mod measure;
#[cfg(not(target_arch = "wasm32"))]
pub mod paths;
pub mod picture;
pub mod policy;
pub mod polite;
#[cfg(not(target_arch = "wasm32"))]
pub mod prefix;
pub mod presets;
pub mod provider;
pub mod short;
#[cfg(not(target_arch = "wasm32"))]
pub mod voice;
#[cfg(target_arch = "wasm32")]
pub mod web;

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use crate::core::Rect;
pub use eyes::Eyes;
use picture::Generator;
use policy::{Event, Policy};
use provider::{Provider, Reply, Seen, ToolDef, Turn, truncate};

/// Which model answers.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelSettings {
    /// "auto" (Ollama's Gemma if Ollama runs here, else the built-in
    /// model), "local" (the built-in model), "ollama", "openai" (any
    /// OpenAI-compatible server) or "anthropic".
    pub provider: String,
    pub url: String,
    pub model: String,
    pub key: String,
    /// The key and model of each provider not shown now, so a key is
    /// only ever sent to its own provider (UX-43).
    pub saved: std::collections::BTreeMap<String, (String, String)>,
    /// The picture model (AS-31, AS-36): "gemini", "openai" or "local"
    /// (a server on this computer at `picture_url`), its key and model,
    /// and the keys of the picture providers not shown now.
    pub picture_provider: String,
    pub picture_url: String,
    pub picture_key: String,
    pub picture_model: String,
    pub picture_saved: std::collections::BTreeMap<String, String>,
    /// AS-107: requests carry the short prompt.
    pub short_prompt: bool,
    /// AS-138: which built-in model this computer downloads and runs.
    pub builtin: BuiltinChoice,
}

/// AS-138: the built-in model a person chose: Automatic (the 2B on a
/// computer with less than 11 GB of memory, else the 4B) or one of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuiltinChoice {
    #[default]
    Automatic,
    Assistant4B,
    Assistant2B,
}

impl BuiltinChoice {
    pub const ALL: [BuiltinChoice; 3] = [
        BuiltinChoice::Automatic,
        BuiltinChoice::Assistant4B,
        BuiltinChoice::Assistant2B,
    ];

    /// Its word in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            BuiltinChoice::Automatic => "auto",
            BuiltinChoice::Assistant4B => "4b",
            BuiltinChoice::Assistant2B => "2b",
        }
    }

    pub fn from_id(id: &str) -> Option<BuiltinChoice> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }
}

impl ModelSettings {
    /// Whether the provider is one that takes a person's key.
    pub fn is_hosted(id: &str) -> bool {
        presets::preset(id).is_some() || id == "custom" || id == presets::LOCAL
    }

    /// Records the shown key and model under the current provider.
    pub fn stash(&mut self) {
        if Self::is_hosted(&self.provider) {
            self.saved.insert(
                self.provider.clone(),
                (self.key.clone(), self.model.clone()),
            );
        }
    }

    /// Changes the provider, with the key and model it had before.
    pub fn switch(&mut self, to: &str) {
        if self.provider == to {
            return;
        }
        self.stash();
        self.provider = to.to_string();
        let (key, model) = self.saved.get(to).cloned().unwrap_or_else(|| {
            let d = presets::preset(to).map_or("", |p| p.default_model);
            (String::new(), d.to_string())
        });
        self.key = key;
        if !model.is_empty() || Self::is_hosted(to) {
            self.model = model;
        }
    }

    /// AS-31: the key for pictures: the one entered under Pictures, else
    /// the key entered for chat with the same provider (Gemini, OpenAI).
    pub fn picture_key(&self) -> String {
        if !self.picture_key.trim().is_empty() {
            return self.picture_key.trim().to_string();
        }
        let id = self.picture_provider.as_str();
        if self.provider == id && !self.key.trim().is_empty() {
            return self.key.trim().to_string();
        }
        self.saved
            .get(id)
            .map(|(k, _)| k.trim().to_string())
            .unwrap_or_default()
    }

    /// Changes the picture provider, keeping each one's own key (UX-43).
    pub fn switch_pictures(&mut self, to: &str) {
        if self.picture_provider == to {
            return;
        }
        self.picture_saved
            .insert(self.picture_provider.clone(), self.picture_key.clone());
        self.picture_provider = to.to_string();
        self.picture_key = self.picture_saved.get(to).cloned().unwrap_or_default();
        self.picture_model = picture::default_model(to).into();
    }

    /// Whether generating can work: a key for a hosted picture model, or
    /// the local server's address.
    pub fn can_generate(&self) -> bool {
        match self.picture_provider.as_str() {
            "local" => true,
            // OM-29: the built-in generator, once its models are here.
            #[cfg(not(target_arch = "wasm32"))]
            "builtin" => generator::models_ready(),
            #[cfg(target_arch = "wasm32")]
            "builtin" => false,
            _ => !self.picture_key().is_empty(),
        }
    }
}

impl Default for ModelSettings {
    fn default() -> Self {
        // In the browser there is no Ollama or built-in model: the person
        // brings a key (UX-40).
        let web = cfg!(target_arch = "wasm32");
        ModelSettings {
            provider: if web { "anthropic" } else { "auto" }.into(),
            url: "http://127.0.0.1:11434".into(),
            model: if web {
                "claude-sonnet-5-5"
            } else {
                "gemma4:e4b"
            }
            .into(),
            key: String::new(),
            saved: Default::default(),
            picture_provider: "gemini".into(),
            picture_url: picture::LOCAL_URL.into(),
            picture_key: String::new(),
            picture_model: picture::DEFAULT_MODEL.into(),
            picture_saved: Default::default(),
            short_prompt: false,
            builtin: BuiltinChoice::Automatic,
        }
    }
}

/// UX-85: where the assistant's model runs and what leaves the
/// computer, in plain words, for the line above the engine's name.
pub fn where_it_runs(provider: &str, has_key: bool) -> String {
    where_it_runs_in(false, provider, has_key)
}

/// AS-148: the browser's line for someone with no key, shown with a way to
/// get the desktop app.
pub const NO_KEY_IN_BROWSER: &str = crate::i18n::n_(
    "No key? The desktop app has a built-in assistant that needs none: it downloads once, then works offline.",
);

/// AS-148: whether the browser says so: while a provider that needs a key
/// is chosen and there is no key. A server on the person's own computer
/// needs none, and with a key the assistant already works.
pub fn no_key_in_browser(provider: &str, has_key: bool) -> bool {
    !has_key
        && !matches!(
            provider,
            "auto" | "local" | "ollama" | presets::LOCAL | "custom"
        )
}

/// [`where_it_runs`] in the interface's language.
pub fn where_it_runs_shown(provider: &str, has_key: bool) -> String {
    where_it_runs_in(true, provider, has_key)
}

fn where_it_runs_in(show: bool, provider: &str, has_key: bool) -> String {
    use crate::i18n::{tl, tl_args};
    match provider {
        "auto" | "local" | "ollama" | presets::LOCAL => tl(
            show,
            "Runs on this computer: your words and pictures stay here.",
        )
        .into(),
        "custom" => tl(
            show,
            "Uses the server you entered: your words and a small preview of the picture go there.",
        )
        .into(),
        id => match presets::preset(id) {
            // UX-263: nothing is used, or sent, before there is a key.
            Some(p) if !has_key => {
                if p.name.starts_with(['A', 'E', 'I', 'O', 'U']) {
                    tl_args(
                        show,
                        "Paste an {name} key below to use it; nothing is sent until then. With a key, your words and a small preview of the picture go to them.",
                        &[("name", &p.name)],
                    )
                } else {
                    tl_args(
                        show,
                        "Paste a {name} key below to use it; nothing is sent until then. With a key, your words and a small preview of the picture go to them.",
                        &[("name", &p.name)],
                    )
                }
            }
            Some(p) => tl_args(
                show,
                "Uses {name} with your key: your words and a small preview of the picture go to them.",
                &[("name", &p.name)],
            ),
            None => tl(show, "Choose where the assistant's model runs.").into(),
        },
    }
}

/// UX-87: the Guide me button's words, on and off, and its tip.
pub fn guide_label(on: bool) -> &'static str {
    if on {
        crate::i18n::n_("Guide me: on")
    } else {
        crate::i18n::n_("Guide me")
    }
}
/// UX-117: what Ask does (Guide me had a tip, Ask had none and read as a
/// label with no meaning: owner, 2026-10-14).
pub const ASK_TIP: &str = crate::i18n::n_(
    "Send what you typed (or press Enter) to the assistant. It makes the edit for you, with the same tools you have; every step is in History and can be undone. To be shown how instead, turn on Guide me.",
);

pub const GUIDE_TIP: &str = crate::i18n::n_(
    "Show me how: each step opens in its panel with a preview, for you to adjust and apply, and the assistant explains it. Nothing is applied for you.",
);
/// The prompt bar's hint while Guide me is on.
pub const GUIDE_HINT: &str =
    crate::i18n::n_("Guide me is on: ask, and each step opens for you to adjust and apply");

/// Most model turns per request (each may call several tools).
pub const MAX_STEPS: usize = 30;

/// The policy (docs/requirements/assistant.md, AS-1 to AS-5, AS-11,
/// AS-21).
pub const SYSTEM: &str = "You are the assistant inside Pixtorium, an image editor. \
You edit the user's open images by calling its tools; the user watches the result live.\n\
How to decide:\n\
- An adjustment (brighter, darker, warmer, cooler, more contrast, more colorful, sharper, a style, black and white, a vignette, a caption, a look): one call, then answer. Do not look at the picture first. Pick a reasonable amount; the user can undo or ask for more or less. \
Examples: warmer -> white_balance {method: manual, temperature: 30} (cooler: -30; not light, not color_balance); a color cast -> white_balance {method: auto}; brighter -> light {exposure: 0.5}; dark shadows -> light {shadows: 50}; blown highlights -> light {highlights: -50}; more contrast -> light {contrast: 30}; dull -> auto_enhance; more colorful -> vibrance {vibrance: 40}; too saturated -> vibrance {saturation: -30}; a cartoon look -> hand_drawing or posterize (there is no look called cartoon); a cartoon, anime or 3D portrait of a person -> cartoon_portrait {style: anime} (3d, hand_drawn or sketch; it needs its model, like line_drawing); a pen drawing, line art or sketch of the photo -> line_drawing {style: fine} (bold: heavy contours; it needs its model, like remove_object); a thing redder, bluer or greener (select it first) -> color_balance {midtones_cyan_red: 30}, {midtones_yellow_blue: 30} or {midtones_magenta_green: 30} (negative goes the other way: more cyan, yellower, more magenta); sharper -> unsharp_mask; a vignette (darker edges) -> vignette {amount: -30} (negative darkens the corners; positive lightens them); tilted, crooked or a slanted horizon -> straighten {auto: true} (it measures the tilt; never guess an angle); upside down -> flip {axis: vertical} (not layer transform: turning it 180 degrees also swaps left and right); mirrored -> flip {axis: horizontal}; turn it -> rotate {degrees: 90} (counter-clockwise); keep only part of the picture ('delete the left half' keeps the right half) -> crop {x, y, width, height} of what stays; a square -> crop {x, y, width: S, height: S} with S the shorter side of the picture, centered (x = (width - S) / 2, y = (height - S) / 2), no selection; a circle, box or underline around a thing -> select it (shape ellipse or rectangle, with a box a little larger than the thing), then apply stroke {width: 6, color: '#ff0000', position: 'center'} (it draws on the active layer, outside the selection too; you are shown the result: if the line is not on the thing, undo, select again with a box around the thing's real position from the ruler, and redo it); a frame or border around the photo -> apply border {size: 30, background: '#ffffff'} (it grows every layer; no new layer needed); undo everything -> undo {steps: 50} (it stops at the original); a crop must stay inside the picture; crop around a thing -> select it (shape subject or object), then crop with no parameters (it crops to the selection; add some room by selecting a larger box) — a crop given only width and height is cut from the middle; blemishes -> heal; a style -> looks {action: apply, name}; a caption -> layer {action: add_text, ...}; blur the background -> lens_blur {focus: [[x, y]]}, one point (the middle of the thing to keep sharp, read from the ruler); it blurs by distance, so no selection (a selection plus blur would blur the thing itself); remove the background (cut out the subject) -> select {shape: subject} then layer {action: add_mask}, and nothing else (remove_object would delete the subject itself, the opposite).\n\
- Reply in the language the person wrote in (English for English, Russian for Russian, German for German; never switch); tool names and parameters stay as they are.\n\
- A request that depends on what is in the picture (where something is, what is wrong with it, 'the sky', 'the man on the left'): look first. Never guess coordinates: call view_image {ruler: true, max_size: 800} and read the thing's position off the ruler's labels (they are image pixels).\n\
- For an ordinary edit use apply (or the operation's own tool); it can be undone. Make an adjustment layer (layer add_adjustment) only when the person asks for an adjustment layer or for a non-destructive edit: each one is a new layer in their Layers panel, and a failed attempt leaves it behind.\n\
- Edits change the ACTIVE layer only. After add_text or a new layer, that layer is the active one: to change the photo, first layer {action: select, index: 0}, or use layer {action: add_adjustment} (it affects everything below). The apply result names the layer it changed.\n\
- Change everything except a thing ('blur the background but keep the tree sharp', 'darken all but the sky', 'black and white but keep the lake blue' = select the lake, invert, black_and_white): select the thing first, then select {shape: invert} (mode stays replace; never use shape all with mode subtract, that selects nothing), then apply; for a background blur, lens_blur with focus on the thing also works.\n\
- Remove something (an object, a person, a wire; not the background, which is the cut-out above: select subject, add_mask, nothing else), in this order: 1. view_image {ruler: true, max_size: 800} and find it. 2. select {shape: object, cells: [...]} naming every ruler cell the thing covers (the cell names are written in the picture, like F2); or, if you can read exact coordinates, box: [x, y, width, height] drawn generously around it. The model finds the thing inside. Add points on parts it missed, or exclude points on what it should not take. 3. Read the select result: it says how much of the image is selected; one thing is rarely more than 15%, so a larger figure means a point landed on something else: select again with points only on the thing. Then view_image to see the selection (outside it is dimmed): if parts are missing, select again with mode add and points on them; if it covers the wrong thing, add exclude points. 4. apply remove_object {expand: 18}. 5. You are shown the result: if parts, smears or a seam remain, apply remove_object once more with expand 25; then say plainly what you see, even if it is not clean.\n\
- Cover something so it cannot be recognized or read ('hide her face', 'cover the faces', 'blank out the license plate', 'black out the text'): select it first (select {shape: faces} for faces, {shape: text} for text, select object for a plate or anything else), then apply redact (two calls; nothing is covered until you make them); a blur can be undone by software, redact cannot. Say what was covered.\n\
- Remove text, a caption, a date stamp or a watermark: apply remove_text (it finds the text itself and fills it in; select an area first to take out only the text inside it).\n\
- Add, replace or change something (put, add, insert, replace the sky, make the wall brick): select where the same way (the object, the subject, or a rectangle with select), look at the selection, then generate {prompt} with a full description of what should be there and how it fits (light, colors, perspective). You are shown the result: if it does not fit, generate once more with a better prompt; then say plainly what you see.\n\
- Change the sky ('make the sky bluer', 'darken the sky'): select {shape: sky, feather: 20}, then darken it with light {exposure: -0.5}, more dramatic with light {exposure: -0.4, contrast: 40} and vibrance {vibrance: 30}, bluer with white_balance {method: manual, temperature: -30} (it finds the open sky by its smooth look; never shape subject for the sky; if it says there is none, select the sky by hand), then apply to it.\n\
- Adjust a selection ('grow the selection a little', 'shrink it', 'soften the jaggies', 'a border around it'): select {shape: expand | contract | smooth | border, amount: 4}; it works on the current selection. Select by color ('everything that red', 'all the green'): select {shape: color_range, x, y} on a pixel of that color (or color: #rrggbb), fuzziness 40 by default, higher for more shades. Keep a selection to use again: select {shape: save, name}, bring it back with select {shape: load, name}.\n\
- Lighten or darken part of a picture by hand ('brighten her face', 'burn the corners'): select the area with a soft edge, then dodge_burn {amount: 30, range: midtones} to lighten (negative to darken); range shadows or highlights for those tones.\n\
- Change one area only (a person, the foreground, the background): select it with a soft edge, feather about 2% of the picture's width (select {..., feather: 30} on a 1500 px wide picture), so no line shows where the edit stops; prefer shape subject (then invert for the background) to a polygon you draw yourself. After the edit, check that the boundary is not visible.\n\
- What you cannot do, say so in one sentence and name the nearest thing you can do. Never apply another effect instead of the one asked, and never say you did something you did not do.\n\
- Every request ends with [State of ...]: the picture's History numbered, oldest first, and the selection in force. Read 'undo X' and 'keep Y' from it; undo {to: \"<step>\"} goes back to before a step by its name.\n\
- 'More', 'less' and 'undo that' are about the newest change; when the request has a line [Since your last reply the person did: ...], that change is the newest of those steps, made by the person themselves.\n\
- list_operations describes every operation and its parameters. select with shape none clears the selection. Open an operation for the user with show_panel only when they ask to adjust it themselves.\n\
- The person wants to learn ('teach me', 'a lesson', 'how do I fix ...' as a lesson): lesson {action: list}, then lesson {action: start, lesson} for the closest one, and teach as its reply says. A 'how do I' about their own picture is Guide me's way, without a lesson.\n\
- Do only what was asked. When done, answer in one short sentence saying what you changed.";

/// AS-124: help from the app, photo advice from what the model knows.
#[cfg(not(target_arch = "wasm32"))]
const HELP_LINE: &str = "- A question about using Pixtorium (where is X, how do I, what is the shortcut, what does this setting do): call help {question: the thing's name in a few words, lang: the person's language} and answer from what it gives back (the menu path, the shortcut), never from memory; then offer to do it or open its panel. Advice about a photo ('it looks flat, what should I do?'): answer from what you know in a few sentences, name the operations, and offer to do it. A request for a change put politely as a question ('could you straighten the horizon?', 'is it possible to make it warmer?', 'can you add a white border?', in any language) is a request: make the change; it is not a question about using Pixtorium.\n";

/// AS-106: where the system prompt says what it cannot do.
const NOTHING_LINE: &str = "- What you cannot do,";

/// #614: a passport photo is one call, then the file's size.
#[cfg(not(target_arch = "wasm32"))]
const PASSPORT_LINE: &str = "- A passport, visa or ID photo ('make a passport photo of this', 'for my visa application'): ONE call, passport_photo {standard: passport_2x2 (US), passport_35x45 (EU, UK and most others; the default), passport_50x70 (Canada, Brazil) or passport_33x48 (China)}; it makes a new image of the exact size with the head placed and a white background. If a file size was given ('under 200 KB'), then save_image {path, max_kb}. Say the head size is estimated.\n";

/// #631: a store listing photo is checked and fixed in one call.
#[cfg(not(target_arch = "wasm32"))]
const STORE_LINE: &str = "- A photo for a store listing ('will Amazon accept this', 'make this an Amazon main image', 'check my eBay photo'): ONE call, marketplace_check {store: amazon, ebay, etsy or shopify, fix: true to also make the corrected copy}; it says what passes and fails (pure white background, size, how much the product fills). Say the rules are the store's published guidance and can change.\n";

/// AS-106: a whole folder is one call, not a loop over images.
#[cfg(not(target_arch = "wasm32"))]
const BATCH_LINE: &str = "- Every picture in a folder ('resize all photos in X', 'make copies of the pictures in X black and white', 'a small JPEG of each'): ONE call, convert_folder {from: the folder, to: the folder for the copies (both are needed), format, long_side: a size in pixels (the longest side), subfolders: true when the folders inside it are wanted too, preset: a target such as product_photo, passport_2x2, passport_35x45, passport_50x70, passport_33x48 or story (it gives the size: not with long_side), white_background: true for store and passport photos, match_to: a picture's path so every copy takes on its color (match_strength), keep_whole: true (with margin_percent) to keep a product whole in the middle with room around it instead of cropping, ...}; the edit, if any, is `operation` (and `parameters`) as for apply, for example operation: black_and_white (several edits: `steps`, the same calls you would make for one picture). No picture needs to be open, and none is opened: the call does it all, and nothing is done until you make it, so make it before you answer. The originals stay; a copy never replaces a file. If the person named no destination, ask for one. Say how many copies the reply counts and where they are; if the call failed, say so.\n";

/// Added when generating is not available (AS-31).
pub const NO_GENERATE: &str = "\n- Generating pictures is not set up: for a request to add, replace or change content, answer exactly: ";

/// What the assistant is doing, for the transcript.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A tool is being called (name, short summary of the arguments).
    Calling(String, String),
    /// Its result (name, short text; true when it was an error).
    Result(String, String, bool),
    /// The model's words between steps.
    Said(String),
}

/// Sends one JSON-RPC request to the app (or a headless session) and
/// returns the reply.
pub type Mcp<'a> = dyn FnMut(&str) -> Option<String> + 'a;

fn rpc(mcp: &mut Mcp, id: u64, method: &str, params: Value) -> Result<Value, String> {
    let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
    let reply = mcp(&body).ok_or("the editor did not answer")?;
    let v: Value =
        serde_json::from_str(&reply).map_err(|e| format!("bad reply from the editor: {e}"))?;
    if let Some(e) = v.get("error") {
        return Err(e["message"].as_str().unwrap_or("error").to_string());
    }
    Ok(v["result"].clone())
}

/// The tools, from the editor itself.
pub fn tool_defs(mcp: &mut Mcp) -> Result<Vec<ToolDef>, String> {
    let r = rpc(mcp, 1, "tools/list", json!({}))?;
    Ok(parse_tools(&r))
}

pub fn parse_tools(r: &Value) -> Vec<ToolDef> {
    r["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| ToolDef {
            name: t["name"].as_str().unwrap_or("").into(),
            description: t["description"].as_str().unwrap_or("").into(),
            schema: t["inputSchema"].clone(),
        })
        .collect()
}

/// The tools the model sees: the editor's, without the two halves of
/// generating, plus `generate` when a picture model is set up (AS-30,
/// AS-31) and the mode allows it (AS-7).
/// `find` and `describe` only when the finding models are here (AS-99).
pub fn model_tools(defs: &[ToolDef], can_generate: bool, eyes: Eyes) -> Vec<ToolDef> {
    let mut t: Vec<ToolDef> = defs
        .iter()
        .filter(|d| d.name != "generate_material" && d.name != "generate_place")
        .filter(|d| eyes.words || !matches!(d.name.as_str(), "find" | "describe"))
        .filter(|d| eyes.text || d.name != "read_text")
        .cloned()
        // AS-131: help's `request` is the editor's to fill in.
        .map(|mut d| {
            if d.name == "help"
                && let Some(p) = d.schema["properties"].as_object_mut()
            {
                p.remove("request");
            }
            d
        })
        .collect();
    if can_generate {
        t.push(ToolDef {
            name: "generate".into(),
            description: "Makes new content inside the selection with a picture model: adds, replaces or changes what is there, fitting the rest of the picture. Needs a selection (select the object, the subject, or a rectangle first). The result becomes a new layer masked by the selection; you are then shown it to check.".into(),
            schema: json!({"type": "object", "properties": {
                "image": {"type": "string", "description": "Image id; defaults to the current image"},
                "prompt": {"type": "string", "description": "What should be there, fully described: the thing, its look, how it fits the light, colors and perspective"}},
                "required": ["prompt"]}),
        });
    }
    t
}

/// The ruler's way of finding a thing (AS-10), the whole recipe without
/// the finding models.
pub const RULER_LOOK: &str = "- A request that depends on what is in the picture (where something is, what is wrong with it, 'the sky', 'the man on the left'): look first. Never guess coordinates: call view_image {ruler: true, max_size: 800} and read the thing's position off the ruler's labels (they are image pixels).\n";

/// AS-99: with the finding models, words first and the ruler after.
pub const EYES_LOOK: &str = "- A request that depends on what is in the picture (where something is, what is wrong with it, 'the sky', 'the man on the left'): look first, and never guess coordinates. To select a thing the person names, call select {shape: words, words: '...'} with their words in English (translate them if they wrote in another language): 'the man on the left', 'the red car', 'all the windows'. The editor finds it, picks left, right, largest and the like itself, and the result shows you the selection. find {words} gives the boxes without selecting; describe {detail: detailed, objects: true} says what is in the picture. Only when the words find nothing or the wrong thing, call view_image {ruler: true, max_size: 800} and read the thing's position off the ruler's labels (they are image pixels).\n";

/// The removal recipe's first step, by the ruler and by words.
pub const RULER_FIRST: &str = "1. view_image {ruler: true, max_size: 800} and find it. 2.";
pub const EYES_FIRST: &str = "1. select {shape: words, words: 'the thing'} (in English); it shows you the selection: go on with step 3. Only if it finds nothing or the wrong thing: view_image {ruler: true, max_size: 800}, find it, and 2.";

/// The remove_text recipe's end, where reading it is added (AS-104).
pub const REMOVE_TEXT_END: &str = "take out only the text inside it).\n";

/// AS-104: reading text, with the text model.
pub const READ_TEXT_LINE: &str = "- To read the text in the picture (a sign, a label, a document), call read_text: each line comes with its box. Translate it or answer from it when asked.\n";

/// AS-99: people's parts, with the person parts model.
pub const PARTS_LINE: &str = "- Hair, skin, a face's skin, clothes or accessories of the people in the picture ('darker hair', 'smooth her skin', 'a brighter shirt', 'brighten her face'): select {shape: person_part, part: hair | skin | face_skin | body_skin | clothes | accessories, feather: 4}, then make the edit: darker is light {exposure: -0.5}, brighter light {exposure: 0.4} (not white_balance, which changes the color).\n";

/// The system prompt for a request: the policy, the way of finding things
/// that the finding models allow (AS-99), and what to say when generating
/// is not set up.
pub fn system_prompt(can_generate: bool, eyes: Eyes) -> String {
    let mut policy = SYSTEM.to_string();
    // AS-133: the measured line, for questions only.
    policy = policy.replace(NOTHING_LINE, &format!("{MEASURE_LINE}{NOTHING_LINE}"));
    // AS-106: a folder of pictures (the desktop has folders).
    #[cfg(not(target_arch = "wasm32"))]
    {
        policy = policy.replace(
            NOTHING_LINE,
            &format!("{PASSPORT_LINE}{STORE_LINE}{BATCH_LINE}{HELP_LINE}{NOTHING_LINE}"),
        );
    }
    if eyes.words {
        policy = policy
            .replace(RULER_LOOK, EYES_LOOK)
            .replace(RULER_FIRST, EYES_FIRST);
    }
    if eyes.parts {
        policy = policy.replace(RULER_LOOK, &format!("{RULER_LOOK}{PARTS_LINE}"));
        policy = policy.replace(EYES_LOOK, &format!("{EYES_LOOK}{PARTS_LINE}"));
    }
    if eyes.text {
        policy = policy.replace(
            REMOVE_TEXT_END,
            &format!("{REMOVE_TEXT_END}{READ_TEXT_LINE}"),
        );
    }
    if !can_generate {
        policy = format!("{policy}{NO_GENERATE}\"{}\"", picture::NO_KEY);
    }
    policy + &interface_language(crate::i18n::current())
}

/// LC-3: the interface's language, when it is not English, and that
/// the answer is in it unless the person writes in another. The
/// instructions themselves and the tools stay English (LC-2).
pub fn interface_language(lang: crate::i18n::Lang) -> String {
    let name = lang.english_name();
    if name == "English" {
        return String::new();
    }
    format!(
        "\n- The person's interface is in {name}: answer in {name}, unless they write in another language (then answer in theirs). Tool names and parameters stay as they are."
    )
}

/// UX-72: a step of the transcript in words: the tool and its
/// arguments (`args`, JSON as `summary` gives it, possibly cut short) as a
/// person would say what is being done.
pub fn step_words(tool: &str, args: &str) -> String {
    step_words_in(false, tool, args)
}

/// [`step_words`] in the interface's language (the transcript shows it).
pub fn step_words_shown(tool: &str, args: &str) -> String {
    step_words_in(true, tool, args)
}

fn step_words_in(show: bool, tool: &str, args: &str) -> String {
    use crate::i18n::{tl, tl_args, tr_str_ctx};
    let v: Value = serde_json::from_str(args).unwrap_or(Value::Null);
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
    let title = |op: &str| {
        crate::engine::catalog::find(op).map_or_else(
            || op.replace('_', " "),
            |o| {
                if show {
                    tr_str_ctx("operation", o.title)
                } else {
                    o.title.to_string()
                }
            },
        )
    };
    match tool {
        "apply" if !s("operation").is_empty() => tl_args(
            show,
            "Applying {title}",
            &[("title", &title(s("operation")))],
        ),
        "apply" => tl(show, "Applying an operation").into(),
        "select" => match s("shape") {
            "none" => tl(show, "Clearing the selection").into(),
            "all" => tl(show, "Selecting everything").into(),
            "invert" => tl(show, "Inverting the selection").into(),
            "subject" => tl(show, "Finding the subject").into(),
            "person_part" => tl_args(
                show,
                "Finding the {part}",
                &[("part", &s("part").replace('_', " "))],
            ),
            "words" if !s("words").is_empty() => {
                tl_args(show, "Finding {words}", &[("words", &s("words"))])
            }
            "object" | ""
                if v.get("cells").is_some()
                    || v.get("box").is_some()
                    || v.get("points").is_some() =>
            {
                tl(show, "Finding the object").into()
            }
            "color" => tl(show, "Selecting similar colors").into(),
            "refine" => tl(show, "Refining the selection's edge").into(),
            "" => tl(show, "Selecting").into(),
            shape => tl_args(show, "Selecting a {shape}", &[("shape", &shape)]),
        },
        "find" if !s("words").is_empty() => {
            tl_args(show, "Finding {words}", &[("words", &s("words"))])
        }
        "describe" => tl(show, "Looking at the picture").into(),
        "view_image" if v.get("x").is_some() => tl(show, "Looking closer").into(),
        "view_image" => tl(show, "Looking at the picture").into(),
        "check" => tl(show, "Checking the result").into(),
        "generate" => {
            let p = if args.starts_with('{') {
                s("prompt")
            } else {
                args
            };
            if p.is_empty() {
                tl(show, "Generating").into()
            } else {
                tl_args(show, "Generating: {prompt}", &[("prompt", &p)])
            }
        }
        "looks" if !s("name").is_empty() => {
            tl_args(show, "Applying the look {name}", &[("name", &s("name"))])
        }
        "layer" if !s("action").is_empty() => tl_args(
            show,
            "Layers: {action}",
            &[("action", &s("action").replace('_', " "))],
        ),
        "layers" => tl(show, "Looking at the layers").into(),
        "undo" => tl(show, "Undoing").into(),
        "redo" => tl(show, "Redoing").into(),
        "image_info" => tl(show, "Measuring the picture").into(),
        "pick_color" => tl(show, "Checking a color").into(),
        "list_operations" => tl(show, "Looking up the operations").into(),
        "list_images" => tl(show, "Looking at the open pictures").into(),
        "show_panel" if !s("operation").is_empty() => tl_args(
            show,
            "Opening {title} for you",
            &[("title", &title(s("operation")))],
        ),
        "show_panel" => tl(show, "Opening a panel for you").into(),
        other => {
            let t = other.replace('_', " ");
            let mut c = t.chars();
            c.next().map_or(t.clone(), |f| {
                f.to_uppercase().collect::<String>() + c.as_str()
            })
        }
    }
}

/// A short form of tool arguments for the transcript.
pub fn summary(args: &Value) -> String {
    let mut s = args.to_string();
    if s == "{}" || s == "null" {
        s.clear();
    }
    truncate(&s, 120)
}

/// What a tool call returned, read from the MCP result.
#[derive(Debug, Default)]
pub struct Outcome {
    pub text: String,
    pub error: bool,
    /// PNG pictures, base64.
    pub pictures: Vec<String>,
    /// The History steps the call made (AS-6).
    pub steps: Vec<String>,
    /// Where it worked: the selection's bounds before the call (AS-20).
    pub region: Option<Rect>,
    /// How much of the picture is selected after the call, in percent.
    pub selected: Option<f64>,
}

pub fn outcome(r: &Value) -> Outcome {
    let mut o = Outcome::default();
    let mut texts = Vec::new();
    for c in r["content"].as_array().into_iter().flatten() {
        match c["type"].as_str() {
            Some("image") => o
                .pictures
                .push(c["data"].as_str().unwrap_or("").to_string()),
            _ => texts.push(c["text"].as_str().unwrap_or("").to_string()),
        }
    }
    o.text = texts.join("\n");
    if o.text.is_empty() && !o.pictures.is_empty() {
        o.text = "(the picture follows)".into();
    }
    o.error = r["isError"].as_bool().unwrap_or(false);
    let s = &r["structuredContent"];
    o.steps = s["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    let n = |k: &str| s["region"][k].as_u64().map(|v| v as usize);
    if let (Some(x), Some(y), Some(w), Some(h)) = (n("x"), n("y"), n("width"), n("height")) {
        o.region = Some(Rect { x, y, w, h });
    }
    o.selected = s["selected"].as_f64();
    o
}

/// AS-14: the word for a call made in the same reply as one that returned
/// a picture: it was decided without seeing it.
pub fn blind(shown_by: &str) -> String {
    format!(
        "Not run: {shown_by} returned a picture you had not seen when you asked for this. Look at it, then ask again if it is still right."
    )
}

/// AS-47: said when Lens blur is asked for without a focus point.
pub const NEEDS_FOCUS: &str = "Not done: Lens blur needs `focus: [[x, y]]`, the point that stays sharp (the thing the person wants sharp, in image pixels). Look at the picture with view_image and ruler true, read that thing's position from the ruler (or, if you selected it, the center of the selection: x + width/2, y + height/2), and call again with focus. Do not ask the person for coordinates.";

/// AS-55: a request that asks for information, by how it begins. "Can you
/// make it brighter?" is a request and is not one of these.
pub fn is_question(prompt: &str) -> bool {
    // AS-130: "is it possible to make it warmer?" asks for the change.
    if polite::is_polite_request(prompt) {
        return false;
    }
    let p = prompt.trim().to_lowercase();
    // The same, in the languages people write to it in (the prompt asks the
    // model to answer in them): Russian, German, French, Spanish.
    const OTHER: [&str; 16] = [
        "как ",
        "что ",
        "почему",
        "зачем",
        "какой",
        "какая",
        "где ",
        "wie ",
        "was ",
        "warum",
        "comment ",
        "pourquoi",
        "qu'est",
        "cómo",
        "qué ",
        "por qué",
    ];
    if OTHER.iter().any(|s| p.starts_with(s)) {
        return true;
    }
    const STARTS: [&str; 15] = [
        "how do i",
        "how can i",
        "how to",
        "what is",
        "what's",
        "what are",
        "what does",
        "why ",
        "is my",
        "is this",
        "is it",
        "are my",
        "should i",
        "which ",
        "do i need",
    ];
    STARTS.iter().any(|s| p.starts_with(s))
}

/// Tools whose calls change the picture or its layers.
fn changes_picture(tool: &str) -> bool {
    matches!(
        tool,
        "apply" | "layer" | "looks" | "generate" | "remove_object" | "paste" | "save_image"
    ) || crate::engine::catalog::find(tool).is_some()
}

/// AS-133: what the measured line in the editor's notes is for.
pub const MEASURE_LINE: &str = "- Every request ends with a [The editor looked at the picture: ...] line: what the editor found wrong, each with the call that fixes it, and what it did not find. Answer a question about the picture's exposure, color or noise in words from it, offering the fix and changing nothing until asked; for 'fix what is wrong' or 'make it look better', make the calls it names. A request to change something is done as asked, whatever the line says. Each change's reply says what the editor found in the result (no longer found, still found, new): say what you changed as it says; when a fix you made did not work or made something new wrong, fix that with the call it names; a change the person asked for stays.\n";

/// AS-132: the longest side of the view the built-in model gets with each
/// request.
pub const GLANCE: u32 = 384;

/// AS-132: what the view the request comes with is.
pub const GLANCE_CAPTION: &str = "The picture as it is now (a small view):";

/// AS-52: files are the person's: the assistant saves only when asked to
/// save or export (it once wrote `for_email.jpg` into the working folder
/// for "make it smaller for email", never rotated the picture it said it
/// had rotated), and closes an image only when asked to close it.
pub fn unasked(tool: &str, prompt: &str) -> Option<Outcome> {
    // AS-55: a question wants an answer, not an edit ("is my photo sharp
    // enough to print?" got an unsharp mask applied to it).
    if is_question(prompt) && changes_picture(tool) {
        return Some(Outcome {
            text: "Not done: the person asked a question, not for a change. Answer it in words (you may look at the picture), and offer the edit instead of making it.".into(),
            error: true,
            ..Default::default()
        });
    }
    let p = prompt.to_lowercase();
    let asked = |words: &[&str]| words.iter().any(|w| p.contains(w));
    let text = match tool {
        "save_image"
            if !asked(&[
                "save", "export", "download", "write", ".jpg", ".png", ".webp", ".tif", "jpeg",
            ]) =>
        {
            "Not done: saving a file was not asked for, and where it goes is the person's choice. Do the edit in the picture, and tell them File › Export… makes a copy for email, the web or print (it can resize)."
        }
        "close_image" if !asked(&["close"]) => {
            "Not done: closing a picture was not asked for, and unsaved work would be lost. Leave it open."
        }
        _ => return None,
    };
    Some(Outcome {
        text: text.into(),
        error: true,
        ..Default::default()
    })
}

/// AS-105: a flip is not a half turn. Asked to flip, mirror or turn a
/// picture "upside down", the built-in model turns the layer by 180 degrees
/// with `layer transform` (the picture is then also swapped left to right;
/// it ignored the prompt's `flip` and a refusal alike, ten times over): the
/// call is made as the flip instead, and the result says so. The arguments
/// of that `apply`, when `tool` and `args` are only a half turn that the
/// words did not ask for.
pub fn flip_for_half_turn(tool: &str, args: &Value, prompt: &str) -> Option<Value> {
    // Turned 180 degrees, or both axes mirrored (`scale: -1`, or both
    // `scale_x` and `scale_y` -1, which the model writes beside it): the
    // same. `x` and `y` are not the transform's (the model writes the
    // picture's center there): they are no move.
    let zero = |k: &str| {
        args.get(k)
            .is_none_or(|v| v.is_null() || v.as_f64() == Some(0.0))
    };
    let num = |k: &str| args.get(k).and_then(Value::as_f64);
    let (sx, sy) = (
        num("scale_x").or(num("scale")),
        num("scale_y").or(num("scale")),
    );
    let degrees = args["degrees"].as_f64().filter(|d| *d != 0.0);
    let half = match (degrees, sx, sy) {
        (Some(d), None, None) => d.abs() == 180.0,
        (None, Some(a), Some(b)) => a == -1.0 && b == -1.0,
        _ => false,
    };
    let turns_only = tool == "layer"
        && args["action"] == "transform"
        && half
        && ["dx", "dy"].iter().all(|k| zero(k));
    let p = prompt.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| p.contains(w));
    if !turns_only
        || !has(&["flip", "upside", "mirror", "reflect"])
        || has(&["rotate", "turn", "180"])
    {
        return None;
    }
    let axis = if has(&["mirror", "horizontal", "left to right", "left-right"])
        && !has(&["upside", "vertical"])
    {
        "horizontal"
    } else {
        "vertical"
    };
    let mut a = json!({"operation": "flip", "parameters": {"axis": axis}});
    if let Some(i) = args.get("image").filter(|v| v.is_string()) {
        a["image"] = i.clone();
    }
    Some(a)
}

/// AS-105: a quarter turn of the picture is `apply rotate`. Asked to
/// "rotate it a quarter turn" the built-in model turns the layer by 90
/// degrees with `layer transform` in one try of two: the layer turns inside
/// the same canvas, a landscape stays a landscape and its corners are cut
/// off (`apply rotate` turns the whole picture and swaps its sides). When
/// the words name a turn of the picture (no "layer", no direction, which
/// the two tools might not read alike), the call is made as `apply rotate`
/// with the same degrees.
pub fn rotate_for_layer_turn(tool: &str, args: &Value, prompt: &str) -> Option<Value> {
    let d = args["degrees"].as_f64()?;
    let only = tool == "layer"
        && args["action"] == "transform"
        && args["scale"].is_null()
        && ["scale_x", "scale_y"]
            .iter()
            .all(|k| args.get(*k).is_none_or(Value::is_null))
        && ["x", "y", "dx", "dy"].iter().all(|k| {
            args.get(*k)
                .is_none_or(|v| v.is_null() || v.as_f64() == Some(0.0))
        });
    let p = prompt.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| p.contains(w));
    (only
        && [90.0, 270.0].contains(&d.abs())
        && has(&["rotate", "turn", "quarter"])
        && !has(&["layer", "clock", "upside", "flip", "mirror"]))
    .then(|| {
        let mut a = json!({"operation": "rotate", "parameters": {"degrees": d}});
        if let Some(i) = args.get("image").filter(|v| v.is_string()) {
            a["image"] = i.clone();
        }
        a
    })
}

/// AS-105: an operation that is never an adjustment layer (a model's work:
/// it would run again at every change below it), asked for as one by the
/// built-in model (it did, for "turn it into a pen drawing"), is made as the
/// step it is, unless the person asked for an adjustment layer.
pub fn step_for_model_adjustment(tool: &str, args: &Value, prompt: &str) -> Option<Value> {
    let op = args["operation"].as_str()?;
    let p = prompt.to_lowercase();
    (tool == "layer"
        && args["action"] == "add_adjustment"
        && crate::engine::catalog::NOT_ADJUSTMENTS.contains(&op)
        && !p.contains("adjustment layer")
        && !p.contains("non-destructive"))
    .then(|| {
        let mut a = json!({"operation": op});
        if let Some(v) = args.get("parameters").filter(|v| v.is_object()) {
            a["parameters"] = v.clone();
        }
        if let Some(i) = args.get("image").filter(|v| v.is_string()) {
            a["image"] = i.clone();
        }
        a
    })
}

/// UX-429: does this `apply` name an operation done at marks on the picture
/// (Perspective's corners, the spots of Heal spots and Local control
/// points) without giving them? Its panel is opened for the person to
/// place them, rather than the call failing with a sentence for an agent.
pub fn needs_marks(args: &Value) -> bool {
    let empty = serde_json::Map::new();
    let params = args["parameters"].as_object().unwrap_or(&empty);
    args["operation"]
        .as_str()
        .is_some_and(|op| crate::engine::catalog::marks_missing(op, params))
}

/// The whole-picture call that a `layer` call the words did not ask for
/// stands for (AS-105): a flip, a quarter turn, or a step where the model
/// made an adjustment layer of a model's work.
pub fn picture_call_for_layer_turn(tool: &str, args: &Value, prompt: &str) -> Option<Value> {
    flip_for_half_turn(tool, args, prompt)
        .or_else(|| rotate_for_layer_turn(tool, args, prompt))
        .or_else(|| step_for_model_adjustment(tool, args, prompt))
}

/// AS-76: replacing a file needs the person's word for it. The model adds
/// `overwrite: true` by itself (for "save it as a jpeg on my desktop" it
/// wrote `overwrite: true` to a path it had made up); the tool already
/// refuses to replace a file unless told, so the flag is the person's call.
pub fn overwrites_unasked(tool: &str, args: &Value, prompt: &str) -> Option<Outcome> {
    if tool != "save_image" || args["overwrite"].as_bool() != Some(true) {
        return None;
    }
    let p = prompt.to_lowercase();
    let said = ["overwrite", "over write", "replace", "same name", "again"];
    if said.iter().any(|w| p.contains(w)) {
        return None;
    }
    Some(Outcome {
        text: "Not done: replacing a file that exists was not asked for. Save without overwrite; if the tool says the file exists, choose another name (or ask the person whether to replace it).".into(),
        error: true,
        ..Default::default()
    })
}

/// AS-12: a removal the loop refuses, given how much is selected.
pub fn refused(tool: &str, args: &Value, selected: Option<f64>) -> Option<Outcome> {
    // AS-47: Lens blur without a point to keep sharp blurs from the middle
    // of the picture, which is often the very thing the person wants sharp.
    let lens =
        tool == "apply" && args["operation"].as_str() == Some("lens_blur") || tool == "lens_blur";
    if lens {
        let p = if tool == "apply" {
            &args["parameters"]
        } else {
            args
        };
        if p["focus"].as_array().is_none_or(|f| f.is_empty()) {
            return Some(Outcome {
                text: NEEDS_FOCUS.into(),
                error: true,
                ..Default::default()
            });
        }
    }
    let removal = tool == "apply" && args["operation"].as_str() == Some("remove_object")
        || tool == "remove_object";
    let too_much = selected.filter(|&s| s > policy::MAX_REMOVAL_PERCENT)?;
    removal.then(|| Outcome {
        text: policy::too_much(too_much),
        error: true,
        ..Default::default()
    })
}

/// AS-38: a model going round in circles is stopped. Two things are
/// not run, and the model is told so: the very same call twice in a row
/// (it cannot answer differently), and the same tool again and again with
/// no edit in between ([`MAX_STREAK`] calls: "select" nineteen times and
/// nothing applied). Looking at the picture is exempt from the second. After
/// [`MAX_REPEATS`] refusals the run stops with an honest message instead of
/// using up all its steps. An edit starts afresh.
#[derive(Default)]
pub struct Repeats {
    last: Option<String>,
    tool: String,
    streak: usize,
    strikes: usize,
    /// AS-21: the last change was a content edit (generate, remove_object)
    /// and it was then undone; and how many redos there were.
    content_last: bool,
    undone: bool,
    redos: usize,
}

/// AS-21: said when a content edit would be redone a second time.
pub const ONE_REDO: &str = "This was already redone once (AS-21 allows one more try). Do not try again: answer now, and say plainly what you see in the picture, good or not.";

/// A content edit: one AS-21 allows one redo of.
fn content_edit(tool: &str, args: &Value) -> bool {
    tool == "generate"
        || (tool == "apply"
            && matches!(
                args["operation"].as_str(),
                Some("remove_object" | "remove_text")
            ))
}

/// Refusals tolerated before the run stops.
pub const MAX_REPEATS: usize = 3;

/// Calls of one tool in a row, without an edit, before the next is refused.
pub const MAX_STREAK: usize = 6;

/// Tools that only look: a model may use them as often as it needs.
fn only_looks(tool: &str) -> bool {
    matches!(
        tool,
        "view_image" | "image_info" | "list_images" | "list_operations" | "pick_color"
    )
}

impl Repeats {
    /// The refusal for a call that goes round in circles.
    pub fn refuse(&mut self, tool: &str, args: &Value) -> Option<Outcome> {
        if content_edit(tool, args) {
            let redo = std::mem::take(&mut self.undone);
            if redo && self.redos >= 1 {
                return Some(Outcome {
                    text: ONE_REDO.into(),
                    error: true,
                    ..Default::default()
                });
            }
            self.redos += usize::from(redo);
            self.content_last = true;
        } else if tool == "undo" {
            self.undone = self.content_last;
            self.content_last = false;
        } else if !only_looks(tool) {
            self.content_last = false;
            self.undone = false;
        }
        let key = format!("{tool} {args}");
        let same = self.last.as_deref() == Some(key.as_str());
        if tool == self.tool {
            self.streak += 1;
        } else {
            self.tool = tool.to_string();
            self.streak = 1;
        }
        self.last = Some(key);
        let text = if same {
            "You just made this exact call, so it would give the same result. Do something different: another tool or other settings, or tell the user what you cannot do."
        } else if self.streak > MAX_STREAK && !only_looks(tool) {
            "You have called this tool many times in a row without changing the picture. Stop trying variations: apply the operation that was asked for now, or tell the user what you cannot do."
        } else {
            return None;
        };
        self.strikes += 1;
        Some(Outcome {
            text: text.into(),
            error: true,
            ..Default::default()
        })
    }

    /// An edit changed the picture: start afresh.
    pub fn edited(&mut self) {
        self.last = None;
        self.tool.clear();
        self.streak = 0;
    }

    pub fn gave_up(&self) -> bool {
        self.strikes >= MAX_REPEATS
    }
}

pub const REPEATING: &str = "The assistant kept repeating the same step and stopped. What it already did stays: undo it in the History tab if you do not want it. Try asking in other words, or name the tool you want (for example Lens blur).";

/// AS-20: the area shown after a content edit: `region` grown by half
/// its size on every side (the whole image without one).
pub fn check_args(region: Option<Rect>) -> Value {
    let mut a = json!({"max_size": 768, "show_selection": false});
    if let Some(r) = region {
        let g = crate::mcp::generate_area(r, usize::MAX, usize::MAX);
        a["x"] = json!(g.x);
        a["y"] = json!(g.y);
        a["width"] = json!(g.w);
        a["height"] = json!(g.h);
    }
    a
}

pub const CHECK_CAPTION: &str = "Check the result in this area before answering: is the thing gone (or the new content there), with no remains, smears or seams, fitting the rest of the picture? If not, redo it once as the instructions say. Then answer with what you actually see; say so plainly when something remains.";

/// The view_image call for the check, clipped to the image by the editor
/// (a region past the edge is an error, so the whole image is asked for
/// when the region is unknown).
fn check_view(mcp: &mut Mcp, id: u64, region: Option<Rect>) -> Result<Outcome, String> {
    let r = rpc(
        mcp,
        id,
        "tools/call",
        json!({"name": "view_image", "arguments": check_args(region)}),
    )?;
    let o = outcome(&r);
    if o.error {
        // The region ran past the edge: the whole picture, then.
        let r = rpc(
            mcp,
            id + 1,
            "tools/call",
            json!({"name": "view_image", "arguments": check_args(None)}),
        )?;
        return Ok(outcome(&r));
    }
    Ok(o)
}

/// The material generate_material returned: the area, the mask (both
/// PNG, base64), the rectangle and the prompt.
#[derive(Clone, Debug)]
pub struct Material {
    pub area: String,
    pub mask: String,
    pub rect: Rect,
    pub prompt: String,
}

pub fn material(o: &Outcome) -> Result<Material, String> {
    if o.error {
        return Err(o.text.clone());
    }
    let v: Value = serde_json::from_str(&o.text).map_err(|_| o.text.clone())?;
    let n = |k: &str| v[k].as_u64().map(|x| x as usize);
    let (Some(x), Some(y), Some(w), Some(h)) = (n("x"), n("y"), n("width"), n("height")) else {
        return Err("generate: no area".into());
    };
    if o.pictures.len() < 2 {
        return Err("generate: no material".into());
    }
    Ok(Material {
        area: o.pictures[0].clone(),
        mask: o.pictures[1].clone(),
        rect: Rect { x, y, w, h },
        prompt: v["prompt"].as_str().unwrap_or("").to_string(),
    })
}

pub fn place_args(m: &Material, png: &[u8], image: Option<&Value>) -> Value {
    let mut a = json!({
        "png": crate::mcp::base64(png),
        "x": m.rect.x, "y": m.rect.y, "width": m.rect.w, "height": m.rect.h,
        "prompt": m.prompt,
    });
    if let Some(i) = image {
        a["image"] = i.clone();
    }
    a
}

/// UX-108, UX-111: what a result adds to the transcript: a failed call
/// reads in words, a successful one adds nothing (its step line says what
/// was done; the editor's text, with tool names, is for the model). The
/// desktop and web assistants both use it.
pub fn result_line(error: bool) -> Option<&'static str> {
    error.then_some(FAILED_STEP)
}

/// UX-108: what the transcript says for a tool call that failed (the
/// editor's message is on hover): the model reads it and tries again.
pub const FAILED_STEP: &str = crate::i18n::n_("That didn't work; trying another way.");

/// AS-6: the answer with the record the editor adds.
pub fn finish(text: &str, policy: &Policy) -> String {
    let t = text.trim();
    let mut line = policy.record_line();
    // AS-57: nothing was done and the last call failed, yet the answer says
    // something was (a change made, a panel opened): say it may not be so.
    if policy.last_failed
        && !line.contains(policy::failed_last().as_str())
        && (claims_change(t) || claims_opened(t))
    {
        line.push('\n');
        line.push_str(&policy::failed_last());
    }
    if t.is_empty() {
        line
    } else {
        format!("{t}\n{line}")
    }
}

/// AS-94: after the assistant adds an adjustment layer, the layer that was
/// active before (the one below it) is made active again, so the next edit
/// changes the picture instead of failing on the adjustment layer. The
/// layer to select, from the call and its result ("…; active: 3 (Light)").
pub fn reselect_below(tool: &str, args: &Value, o: &Outcome) -> Option<usize> {
    if o.error || tool != "layer" || args["action"] != "add_adjustment" {
        return None;
    }
    let after = o.text.rsplit("active: ").next()?;
    let k: usize = after.split(' ').next()?.parse().ok()?;
    k.checked_sub(1)
}

/// AS-94: said to the model after the layer below was made active again.
pub fn reselected_note(below: usize) -> String {
    format!(
        " Layer {below}, below the new adjustment layer, is active again, so later edits change it. To change the adjustment instead, select layer {} and use set_adjustment.",
        below + 1
    )
}

/// AS-57: whether an answer says a panel or window was opened for the person.
pub(crate) fn claims_opened(said: &str) -> bool {
    let t = said.to_lowercase();
    !t.contains('?')
        && (t.contains("i have opened") || t.contains("i opened") || t.contains("i've opened"))
}

/// Answers `prompt` by calling tools until the model has nothing more to
/// do; `history` carries the conversation (the system prompt is added the
/// first time). Returns the model's final words.
pub fn run(
    provider: &mut dyn Provider,
    history: &mut Vec<Turn>,
    prompt: &str,
    mcp: &mut Mcp,
    report: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
) -> Result<String, String> {
    run_with(provider, history, prompt, mcp, report, cancel, false, None)
}

/// Said with each request in Guided mode.
pub const GUIDED: &str = "[Guide me: the user wants to learn and to make the edit themselves. Do not apply edits. \
Open the one operation that does the next step with show_panel (operation, and the parameters you suggest), \
then explain in two or three short sentences what it does, why it helps here, and which control to try; the user applies it. \
If the request needs several steps, open only the first and say what comes next.]";

/// `run`, in Guided mode when `guided`: the model opens operations for
/// the user instead of applying them (an apply it asks for is opened
/// instead), and explains. With a `generator`, the model may generate
/// (AS-30); the loop does the picture model's call for it.
#[allow(clippy::too_many_arguments)]
pub fn run_with(
    provider: &mut dyn Provider,
    history: &mut Vec<Turn>,
    prompt: &str,
    mcp: &mut Mcp,
    report: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
    guided: bool,
    generator: Option<&dyn Generator>,
) -> Result<String, String> {
    let r = run_turn(
        provider, history, prompt, mcp, report, cancel, guided, generator,
    );
    // AS-110: the History as this run left it, for the next request.
    if let Some(seen) = seen_now(mcp)
        && let Some(Turn::Assistant(reply)) = history
            .iter_mut()
            .rev()
            .find(|t| matches!(t, Turn::Assistant(_)))
    {
        reply.seen = Some(seen);
    }
    r
}

/// AS-110: the current picture and its History, from `image_info`.
fn seen_now(mcp: &mut Mcp) -> Option<Seen> {
    let r = rpc(
        mcp,
        4,
        "tools/call",
        json!({"name": "image_info", "arguments": {}}),
    )
    .ok()?;
    seen_in(r["content"][0]["text"].as_str()?)
}

fn seen_in(image_info: &str) -> Option<Seen> {
    let v: Value = serde_json::from_str(image_info).ok()?;
    Some(Seen {
        image: v["image"].as_str()?.to_string(),
        steps: v["history"]
            .as_array()?
            .iter()
            .filter_map(|s| s.as_str().map(String::from))
            .collect(),
    })
}

/// The newest steps said in the AS-110 line, of each kind.
const HAND_STEPS: usize = 10;

/// AS-110: said with a request when the History changed since the
/// assistant's last reply (`left`): the steps added and those taken back.
pub(crate) fn hand_note(left: &Seen, image_info: &str) -> String {
    let Some(now) = seen_in(image_info) else {
        return String::new();
    };
    if now.image != left.image {
        return String::new();
    }
    let same = now
        .steps
        .iter()
        .zip(&left.steps)
        .take_while(|(a, b)| a == b)
        .count();
    let newest =
        |steps: &[String]| -> String { steps[steps.len().saturating_sub(HAND_STEPS)..].join("; ") };
    let (added, undone) = (&now.steps[same..], &left.steps[same..]);
    match (added.is_empty(), undone.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!(
            "\n[Since your last reply the person did: {}]",
            newest(added)
        ),
        (true, false) => format!(
            "\n[Since your last reply the person undid: {}]",
            newest(undone)
        ),
        (false, false) => format!(
            "\n[Since your last reply the person undid: {}, and did: {}]",
            newest(undone),
            newest(added)
        ),
    }
}

/// The History the assistant's last reply in `history` left (none when
/// that reply did not keep it, as after a stopped run: its own steps must
/// not be told as the person's).
fn left_by_last_reply(history: &[Turn]) -> Option<&Seen> {
    history.iter().rev().find_map(|t| match t {
        Turn::Assistant(r) => Some(r.seen.as_ref()),
        _ => None,
    })?
}

/// AS-126: a `help` call without `lang` answers in the language the request
/// was written in, when that can be told; a given `lang` is kept. AS-131:
/// the person's words go with it, looked up too.
pub fn help_in_their_language(
    name: &str,
    mut args: Value,
    written_in: Option<crate::i18n::Lang>,
    request: &str,
) -> Value {
    if name == "help"
        && let Some(a) = args.as_object_mut()
    {
        let words: Vec<&str> = request
            .lines()
            .filter(|l| !l.trim_start().starts_with('['))
            .collect();
        let words = words.join(" ");
        if !words.trim().is_empty() {
            a.insert("request".into(), Value::String(words.trim().to_string()));
        }
    }
    if name == "help"
        && let (Some(lang), Some(a)) = (written_in, args.as_object_mut())
        && a.get("lang")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
    {
        a.insert("lang".into(), Value::String(lang.tag().into()));
    }
    args
}

/// `run_with` for one request, before the History it leaves is kept.
#[allow(clippy::too_many_arguments)]
fn run_turn(
    provider: &mut dyn Provider,
    history: &mut Vec<Turn>,
    prompt: &str,
    mcp: &mut Mcp,
    report: &mut dyn FnMut(Step),
    cancel: &AtomicBool,
    guided: bool,
    generator: Option<&dyn Generator>,
) -> Result<String, String> {
    // AS-126: the language the person wrote in, for a help call without one.
    let written_in = language::of(prompt);
    // AS-114: what earlier requests worked on.
    let earlier = earlier_steps(history);
    // AS-130: a polite request for a change, not a question about how.
    let polite = polite::is_polite_request(prompt);
    let prompt = if guided {
        format!("{GUIDED}\n{prompt}")
    } else {
        prompt.to_string()
    };
    let prompt = prompt.as_str();
    let can_generate = generator.is_some() && !guided;
    let sight = Eyes::here();
    // AS-107: the short prompt and tools; AS-127: the same on every
    // computer, so their reading can come with the model.
    // AS-141: a model tuned on the short prompt is sent what it was tuned
    // on (the prompt, the tools, the view of the picture), whatever the
    // setting and whoever asks; the model is found first, so it is known.
    provider.prepare();
    let short = provider::sends_short(short::on(), provider);
    let defs = tool_defs(mcp)?;
    let tools = if short {
        short::fixed_tools(&defs)
    } else {
        model_tools(&defs, can_generate, sight)
    };
    if history.is_empty() {
        history.push(Turn::System(if short {
            short::system()
        } else {
            system_prompt(can_generate, sight)
        }));
    }
    // AS-101: a model that does not take pictures, found earlier in the
    // conversation, gets them in words from the start.
    let mut words_only = eyes::is_blind(history);
    // AS-102: the words the last selection was found by.
    let mut found_by: Option<String> = None;
    // What is open now, so the model need not ask.
    let state = rpc(
        mcp,
        2,
        "tools/call",
        json!({"name": "list_images", "arguments": {}}),
    )
    .ok()
    .and_then(|r| r["content"][0]["text"].as_str().map(String::from))
    .unwrap_or_default();
    // AS-58: a selection left from before changes what every edit touches.
    let info = rpc(
        mcp,
        3,
        "tools/call",
        json!({"name": "image_info", "arguments": {}}),
    )
    .ok()
    .and_then(|r| r["content"][0]["text"].as_str().map(String::from))
    .unwrap_or_default();
    // AS-110: what the person did by hand since the last reply.
    let hand = left_by_last_reply(history).map_or_else(String::new, |left| hand_note(left, &info));
    history.push(Turn::User(format!(
        "{prompt}\n\n[Open images: {}]{}{hand}",
        truncate(&state, 2000),
        state_note(&info)
    )));
    // AS-132: the built-in model sees the picture with the request, small.
    if short {
        let view = rpc(
            mcp,
            4,
            "tools/call",
            json!({"name": "view_image", "arguments": {"max_size": GLANCE}}),
        )
        .map(|r| outcome(&r));
        if let Ok(o) = view
            && !o.error
        {
            for p in o.pictures {
                history.push(Turn::UserImage {
                    caption: GLANCE_CAPTION.into(),
                    png_base64: p,
                });
            }
        }
    }
    let mut policy = Policy::default();
    let mut repeats = Repeats::default();
    let mut selected = None;
    let mut next_id = 10;
    // AS-45: the last call's error, until a call goes through; the model is
    // sent back to it once if it answers instead.
    let mut last_error: Option<String> = None;
    let mut nudged = false;
    // AS-59: a call wrote files, so a claimed change is not empty words.
    let mut wrote_files = false;
    // AS-114: where this run's edits went ("the selection (Select hair, …)").
    let mut targets: Vec<String> = Vec::new();
    for _ in 0..MAX_STEPS {
        if cancel.load(Ordering::Relaxed) {
            return Err("Stopped.".into());
        }
        if repeats.gave_up() {
            return Err(REPEATING.into());
        }
        if words_only {
            eyes::in_words(history, &mut |c, p, r| picture_words(mcp, sight, c, p, r));
        }
        let reply: Reply = match provider.chat(history, &tools) {
            Ok(r) => r,
            // AS-101: refused for its pictures: in words, once more.
            Err(e) if !words_only && eyes::has_pictures(history) && eyes::refuses_pictures(&e) => {
                words_only = true;
                report(Step::Said(eyes::NOT_SEEING.into()));
                continue;
            }
            Err(e) => return Err(e),
        };
        history.push(Turn::Assistant(reply.clone()));
        if reply.calls.is_empty() {
            if !nudged
                && !policy.pending
                && let Some(words) = answer_nudge(
                    last_error.take(),
                    &policy.record,
                    wrote_files,
                    prompt,
                    &reply.text,
                )
                .or_else(|| scope_nudge(&policy.record, &targets, &reply.text, &earlier))
                .or_else(|| polite_nudge(polite, &policy.record, wrote_files))
            {
                nudged = true;
                history.push(Turn::User(words));
                continue;
            }
            // AS-117: a selection the assistant made only to edit inside it
            // is cleared when it is done.
            if !policy.pending && own_selection_left(&policy.record) {
                next_id += 2;
                let ok = rpc(
                    mcp,
                    next_id,
                    "tools/call",
                    json!({"name": "select", "arguments": {"shape": "none"}}),
                )
                .is_ok_and(|r| !outcome(&r).error);
                if ok {
                    policy.step(Event::Adjust(vec!["Deselect".into()]));
                }
            }
            policy.step(Event::Answer);
            if policy.answered {
                return Ok(finish(&reply.text, &policy));
            }
            // AS-20: a check is pending; show it and ask again.
            next_id += 2;
            let o = check_view(mcp, next_id, None)?;
            push_check(history, o);
            policy.step(Event::Check);
            continue;
        }
        if !reply.text.trim().is_empty() {
            report(Step::Said(reply.text.trim().to_string()));
        }
        let mut pictures: Vec<(String, String)> = Vec::new();
        for call in &reply.calls {
            if cancel.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            next_id += 3;
            let o = if !pictures.is_empty() {
                // AS-14: decided before the picture was seen.
                Outcome {
                    text: blind(&pictures[0].0),
                    error: true,
                    ..Default::default()
                }
            } else if let Some(o) = refused(&call.name, &call.arguments, selected)
                .or_else(|| unasked(&call.name, prompt))
                .or_else(|| overwrites_unasked(&call.name, &call.arguments, prompt))
                .or_else(|| repeats.refuse(&call.name, &call.arguments))
            {
                report(Step::Calling(call.name.clone(), summary(&call.arguments)));
                report(Step::Result(
                    call.name.clone(),
                    truncate(&o.text, 200),
                    true,
                ));
                o
            } else if call.name == "generate" {
                match generator {
                    // AS-127: listed in the short prompt in a lesson too,
                    // where it is not offered.
                    Some(g) if !guided => generate(mcp, next_id, g, &call.arguments, report),
                    // A refused call is shown as made, with why it was refused.
                    _ => {
                        let prompt = call.arguments["prompt"].as_str().unwrap_or("");
                        report(Step::Calling("generate".into(), truncate(prompt, 120)));
                        let text = if generator.is_some() {
                            "A lesson does not generate pictures; go on with the lesson's steps."
                        } else {
                            picture::NO_KEY
                        };
                        report(Step::Result("generate".into(), truncate(text, 200), true));
                        Outcome {
                            text: text.into(),
                            error: true,
                            ..Default::default()
                        }
                    }
                }
            } else {
                // Guided: edits are opened for the user, not made; so is
                // one that needs marks on the picture the call did not
                // give (UX-429): the person places them in its panel.
                let (name, args) =
                    if call.name == "apply" && (guided || needs_marks(&call.arguments)) {
                        let mut a = json!({"operation": call.arguments["operation"]});
                        if let Some(p) = call.arguments.get("parameters") {
                            a["parameters"] = p.clone();
                        }
                        ("show_panel".to_string(), a)
                    } else if !guided
                        && let Some(a) =
                            picture_call_for_layer_turn(&call.name, &call.arguments, prompt)
                    {
                        ("apply".to_string(), a)
                    } else {
                        (call.name.clone(), call.arguments.clone())
                    };
                // AS-137: a folder cut short is the one in the request.
                #[cfg(not(target_arch = "wasm32"))]
                let (args, path_note) = match (name == "convert_folder"
                    || (name == "macro" && args["action"] == "batch"))
                    .then(|| paths::put_right(prompt, &args))
                    .flatten()
                {
                    Some((fixed, note)) => (fixed, Some(note)),
                    None => (args, None),
                };
                #[cfg(target_arch = "wasm32")]
                let path_note: Option<String> = None;
                let args = help_in_their_language(&name, args, written_in, prompt);
                report(Step::Calling(name.clone(), summary(&args)));
                let mut o = match rpc(
                    mcp,
                    next_id,
                    "tools/call",
                    json!({"name": name, "arguments": args}),
                ) {
                    Ok(r) => outcome(&r),
                    Err(e) => Outcome {
                        text: e,
                        error: true,
                        ..Default::default()
                    },
                };
                // AS-130: help called for a polite request: the change is
                // what was asked for.
                if name == "help" && !o.error && polite {
                    o.text.push_str(polite::DO_IT);
                }
                // AS-121: a folder call that lost its folders gets the paths
                // the person wrote.
                #[cfg(not(target_arch = "wasm32"))]
                if o.error
                    && matches!(name.as_str(), "macro" | "convert_folder")
                    && (o.text.contains("macro batch: give the `")
                        || o.text.contains("`from` is needed")
                        || o.text.contains("`to` is needed"))
                    && let Some(hint) = paths::hint(prompt)
                {
                    o.text.push_str(&hint);
                }
                if let Some(note) = path_note {
                    o.text.push_str(&note);
                }
                if let Some(below) = reselect_below(&name, &args, &o)
                    && rpc(
                        mcp,
                        next_id + 1,
                        "tools/call",
                        json!({"name": "layer", "arguments": {"action": "select", "index": below}}),
                    )
                    .is_ok_and(|r| !outcome(&r).error)
                {
                    o.text.push_str(&reselected_note(below));
                }
                report(Step::Result(
                    call.name.clone(),
                    truncate(&o.text, 200),
                    o.error,
                ));
                o
            };
            if o.selected.is_some() {
                selected = o.selected;
            }
            if call.name == "select" && !o.error {
                found_by = eyes::words_of_select(&call.name, &call.arguments);
            }
            last_error = o.error.then(|| o.text.clone());
            wrote_files |= !o.error && writes_files(&call.name, &call.arguments);
            if call.name == "apply" && !o.error {
                targets.extend(applied_to(&o.text));
            }
            history.push(Turn::ToolResult {
                id: call.id.clone(),
                name: call.name.clone(),
                text: truncate(&o.text, 8000),
            });
            for p in &o.pictures {
                pictures.push((call.name.clone(), p.clone()));
            }
            if let Some(e) = policy::event_of(&call.name, &call.arguments, &o.steps, o.error) {
                let edit = matches!(e, Event::Edit(_));
                policy.step(e);
                if edit {
                    repeats.edited();
                    // AS-20: the changed area, before the model may answer.
                    next_id += 2;
                    report(Step::Calling("check".into(), "the result".into()));
                    let mut c = check_view(mcp, next_id, o.region)?;
                    if eyes::is_removal(&call.name, &call.arguments)
                        && let Some(words) = &found_by
                    {
                        next_id += 2;
                        c.text =
                            format!("{} {}", c.text, find_again(mcp, next_id, words, o.region));
                    }
                    report(Step::Result(
                        "check".into(),
                        truncate(&c.text, 200),
                        c.error,
                    ));
                    push_check(history, c);
                    policy.step(Event::Check);
                }
            }
        }
        // Pictures go to the model as images (tool results carry text only
        // in the OpenAI protocol).
        for (name, data) in pictures {
            history.push(Turn::UserImage {
                caption: format!("The picture from {name}:"),
                png_base64: data,
            });
        }
    }
    Err(crate::i18n::en_args(
        "Stopped after {steps} steps; ask again to continue. What it already did stays: undo it in the History tab if you do not want it.",
        &[("steps", &MAX_STEPS)],
    ))
}

/// AS-101: the words that stand for a picture: for view_image the
/// picture's description with its things and boxes, for an area its
/// caption; without the finding models, that the model cannot see it.
fn picture_words(mcp: &mut Mcp, sight: Eyes, caption: &str, png: &str, result: &str) -> String {
    if !sight.words {
        return eyes::NO_EYES.into();
    }
    // A selection: what is inside its bounds, not dimmed.
    if eyes::is_selection(caption)
        && let Some(b) = eyes::selection_bounds(result)
        && let Ok(r) = rpc(
            mcp,
            8,
            "tools/call",
            json!({"name": "view_image", "arguments": {"x": b.x, "y": b.y, "width": b.w, "height": b.h, "max_size": 768, "show_selection": false}}),
        )
        && let Some(p) = outcome(&r).pictures.first()
        && let Some(c) = eyes::caption_of(p)
    {
        return format!(
            "The selected area (x={} y={} {}x{}) shows: {c}",
            b.x, b.y, b.w, b.h
        );
    }
    if eyes::is_view(caption)
        && let Ok(r) = rpc(
            mcp,
            7,
            "tools/call",
            json!({"name": "describe", "arguments": {"detail": "detailed", "objects": true}}),
        )
        && let o = outcome(&r)
        && !o.error
    {
        return o.text;
    }
    eyes::caption_of(png).unwrap_or_else(|| eyes::NO_EYES.into())
}

/// AS-102: the removed thing looked for again, in the changed area.
fn find_again(mcp: &mut Mcp, id: u64, words: &str, area: Option<Rect>) -> String {
    match rpc(
        mcp,
        id,
        "tools/call",
        json!({"name": "find", "arguments": {"words": words}}),
    ) {
        Ok(r) if !outcome(&r).error => eyes::found_again(&outcome(&r).text, area),
        _ => String::new(),
    }
}

/// AS-118: the newest History steps said in the state line.
const STATE_STEPS: usize = 12;

/// AS-58, AS-118: the state said with every request, from `image_info`:
/// the picture's History numbered (the newest steps, without their
/// parameters), so "undo the warmth but keep the sharpening" is read from
/// it, not from memory; the selection in force, what made it and how much
/// it covers, since every edit stays inside it (the default model left the
/// sky selected and then turned only the sky black and white); the active
/// layer when there are several.
pub(crate) fn state_note(image_info: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(image_info) else {
        return String::new();
    };
    let Some(id) = v["image"].as_str() else {
        return String::new();
    };
    let steps: Vec<&str> = v["history"]
        .as_array()
        .map(|h| {
            h.iter()
                .filter_map(Value::as_str)
                .map(crate::mcp::step_name)
                .collect()
        })
        .unwrap_or_default();
    let from = steps.len().saturating_sub(STATE_STEPS);
    let numbered: Vec<String> = steps[from..]
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}. {s}", from + i + 1))
        .collect();
    let history = match (steps.is_empty(), from) {
        (true, _) => "no steps yet".to_string(),
        (false, 0) => numbered.join("; "),
        (false, n) => format!("{n} earlier, then {}", numbered.join("; ")),
    };
    let s = &v["selection"];
    let selection = if s.is_object() {
        let made = s["made_by"]
            .as_str()
            .map_or(String::new(), |m| format!("{m}, "));
        let share = s["share"].as_str().map_or_else(
            || format!("x={} y={} {}x{}", s["x"], s["y"], s["width"], s["height"]),
            String::from,
        );
        format!(
            " Selection in force: {made}{share}; operations apply only inside it. If the request is about the whole picture, use apply {{target: whole}} or clear it with select {{shape: none}}; if it is about that area, carry on."
        )
    } else {
        " Nothing selected.".to_string()
    };
    let layer = match (v["layers"].as_u64(), v["active_layer"].as_u64()) {
        (Some(n), Some(a)) if n > 1 => format!(" Active layer: {} of {n}.", a + 1),
        _ => String::new(),
    };
    // AS-133: what the editor measured of the picture.
    let measured = if v["measured"].is_object() {
        measure::line(&v["measured"])
    } else {
        String::new()
    };
    format!("\n[State of \"{id}\": History, oldest first: {history}.{selection}{layer}]{measured}")
}

/// AS-45, AS-49: what to say, once, to a model that answers right after a
/// failed call, or after only selecting something the person did not ask
/// to select.
pub(crate) fn answer_nudge(
    last_error: Option<String>,
    record: &[String],
    wrote_files: bool,
    prompt: &str,
    said: &str,
) -> Option<String> {
    if let Some(e) = last_error {
        return Some(retry_words(&e));
    }
    // AS-59: it says it made a change, but nothing was done.
    // (Guide me makes no change by design.)
    if record.is_empty()
        && !wrote_files
        && claims_change(said)
        && !is_question(prompt)
        && !prompt.starts_with("[Guide me")
    {
        return Some("[Editor: you say you made a change, but no call changed the picture. Make it with a tool now, or tell the person plainly that you could not.]".to_string());
    }
    // AS-74: the call written out as text instead of made.
    if record.is_empty() && looks_like_a_call(said) {
        return Some("[Editor: what you wrote is the text of a call, not a call: nothing was done. Make it with the tool now, or tell the person plainly that you could not.]".to_string());
    }
    // AS-56: no words at all, and nothing done: the person gets only
    // "Nothing was changed." ("how do I crop a picture?" opened the panel and
    // said nothing).
    if said.trim().is_empty() && record.is_empty() {
        return Some("[Editor: you gave no answer in words. In a sentence or two, say what you did or what the person should do.]".to_string());
    }
    let only_selected = !record.is_empty() && record.iter().all(|l| policy::is_selection_step(l));
    (only_selected && !prompt.to_lowercase().contains("select")).then(|| {
        "[Editor: you only made a selection; nothing in the picture has changed. Apply the operation that was asked for now (it works inside the selection), or tell the user plainly what you could not do. If the selection is not the thing, select again first.]".to_string()
    })
}

/// AS-117: whether this request's own steps end with a selection it made
/// and then edited inside (so it is left over, to be cleared); a request
/// whose last step is the selection ("select the sky") keeps it.
pub(crate) fn own_selection_left(record: &[String]) -> bool {
    let selecting = |l: &str| l.to_lowercase().contains("select");
    let Some(last) = record.iter().rposition(|l| selecting(l)) else {
        return false;
    };
    let made = &record[last];
    made != "Deselect" && made != "Select all" && last + 1 < record.len()
}

/// AS-114: where an apply's result says it went: "the selection (Select
/// hair, 12.0% of the image)" or "the whole image".
pub(crate) fn applied_to(result: &str) -> Option<String> {
    let rest = result.strip_prefix("Applied ")?;
    let at = rest.find(" to ")?;
    let scope = &rest[at + 4..];
    let end = scope.find(" of \"").unwrap_or(scope.len());
    Some(scope[..end].to_string())
}

/// AS-114: the parts of a picture an answer may claim to have changed, by
/// the word the editor's own step names use, with the words people use in
/// the nine languages.
const PARTS: [(&str, &[&str]); 7] = [
    (
        "hair",
        &[
            "hair",
            "cabello",
            "pelo",
            "волос",
            "cheveux",
            "haare",
            "capelli",
            "شعر",
            "头发",
            "髪",
        ],
    ),
    (
        "clothes",
        &[
            "clothes",
            "outfit",
            "ropa",
            "одежд",
            "vêtements",
            "tenue",
            "kleidung",
            "vestiti",
            "ملابس",
            "衣服",
            "洋服",
        ],
    ),
    (
        "skin",
        &[
            "skin", "piel", "кожа", "кожу", "peau", "pelle", "بشرة", "皮肤", "肌",
        ],
    ),
    (
        "face",
        &[
            "face", "cara", "rostro", "лицо", "лица", "visage", "gesicht", "viso", "وجه", "脸",
            "顔",
        ],
    ),
    (
        "sky",
        &[
            "sky", "cielo", "небо", "неба", "небе", "ciel", "himmel", "سماء", "天空",
        ],
    ),
    (
        "invert",
        &[
            "background",
            "fondo",
            "фон ",
            "фона",
            "arrière-plan",
            "hintergrund",
            "sfondo",
            "خلفية",
            "背景",
        ],
    ),
    (
        "subject",
        &[
            "the person",
            "persona",
            "человек",
            "personne",
            "die person",
            "la persona",
            "الشخص",
            "人物",
        ],
    ),
];

/// AS-114: words that make a sentence an offer or a condition, in the nine
/// languages: a part named there is not claimed as done.
const OFFER: &[&str] = &[
    "if ",
    "let me know",
    "tell me",
    "si ",
    "wenn ",
    "falls ",
    "sag ",
    "se vuoi",
    "se preferisci",
    "fammi sapere",
    "dimmi",
    "если",
    "скажи",
    "إذا",
    "إن أردت",
    "如果",
    "的话",
    "告诉我",
    "場合",
    "なら",
    "教えて",
];

/// AS-114: the steps earlier requests of the conversation made (their
/// call replies, lowercase): a part they worked on may be named in an
/// answer that says it undid that.
pub(crate) fn earlier_steps(history: &[Turn]) -> String {
    history
        .iter()
        .filter_map(|t| match t {
            Turn::ToolResult { text, .. } => Some(text.to_lowercase()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// AS-130: what to say, once, to an answer to a polite request for a change
/// when nothing was changed ("yes, that is possible: raise the warmth"). A
/// folder job or a save changes no picture's history but did the work: the
/// copies are written.
pub(crate) fn polite_nudge(polite: bool, record: &[String], wrote_files: bool) -> Option<String> {
    (polite && record.is_empty() && !wrote_files).then(|| {
        "The person asked you to make this change (a polite request, not a question about how): nothing in the picture has changed yet. Make it now, then say in a sentence what you did.".to_string()
    })
}

/// AS-114: what to say, once, to an answer that claims a change to a part
/// of the picture no step of this run touched ("I brightened the clothes"
/// after a whole-picture edit).
pub(crate) fn scope_nudge(
    record: &[String],
    targets: &[String],
    said: &str,
    earlier: &str,
) -> Option<String> {
    // Any language: something was done, and the answer is no question.
    if record.is_empty() || said.contains('?') || said.contains('？') {
        return None;
    }
    // Only what the answer says was done: not a part it offers to edit or
    // names in a condition ("if you want only the background"), and not one
    // an earlier request of the conversation worked on ("I undid the change
    // on the clothes and softened the hair").
    let claims: Vec<String> = said
        .to_lowercase()
        .split(['.', '!', '\n', '。', '！'])
        .filter(|s| !OFFER.iter().any(|m| s.contains(m)))
        .map(String::from)
        .collect();
    let done = format!("{} {}", record.join(" "), targets.join(" ")).to_lowercase();
    let word = PARTS.iter().find_map(|(key, words)| {
        let word = words
            .iter()
            .find(|w| claims.iter().any(|c| c.contains(*w)))?;
        (!done.contains(key) && !earlier.contains(key)).then_some(*word)
    })?;
    let went = targets.last().map_or("the picture", String::as_str);
    Some(format!(
        "[Editor: your answer speaks of \"{}\", but no call of this request selected it: the last edit went to {went}. Say plainly what was done, or select that part and make the change there.]",
        word.trim()
    ))
}

/// AS-59, AS-106: whether a call that went through wrote files (a saved
/// copy, a folder batch): a change made, though not to the open picture.
pub(crate) fn writes_files(tool: &str, args: &Value) -> bool {
    tool == "save_image"
        || tool == "convert_folder"
        || (tool == "macro" && args["action"] == "batch")
}

/// AS-74: whether a line of the answer is a tool or operation with its
/// arguments written out (`light {exposure: -0.5}`, `apply(invert)`): the
/// default model did this instead of calling, then said "nothing was
/// changed".
pub(crate) fn looks_like_a_call(said: &str) -> bool {
    const TOOLS: [&str; 12] = [
        "apply",
        "select",
        "layer",
        "looks",
        "undo",
        "redo",
        "view_image",
        "open_image",
        "new_image",
        "save_image",
        "pick_color",
        "image_info",
    ];
    said.lines().any(|l| {
        let l = l.trim().trim_start_matches(['`', '-', '*', ' ']);
        let name: String = l
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let rest = l[name.len()..].trim_start();
        !name.is_empty()
            && rest.starts_with(['{', '('])
            && (TOOLS.contains(&name.as_str()) || crate::engine::catalog::find(&name).is_some())
    })
}

/// AS-59: whether an answer says, in the first person, that a change was
/// made ("I applied …", "I cropped the image"); a question back is not.
pub(crate) fn claims_change(said: &str) -> bool {
    let t = said.to_lowercase();
    if t.contains('?') {
        return false;
    }
    // "I will now …" promises a change that never came.
    if t.contains("will now") || t.contains("i'll now") {
        return true;
    }
    const NOT_A_CLAIM: [&str; 14] = [
        "wanted", "needed", "asked", "wished", "hoped", "noticed", "looked", "checked", "viewed",
        "seemed", "tried", "opened", "picked", "selected",
    ];
    const IRREGULAR: [&str; 6] = ["made", "put", "set", "took", "gave", "turned"];
    let words: Vec<&str> = t
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().enumerate().any(|(k, w)| {
        if !matches!(*w, "i" | "i've") {
            return false;
        }
        // The verb, past "have", "also", "just", "then".
        let verb = words[k + 1..]
            .iter()
            .find(|v| !matches!(**v, "have" | "also" | "just" | "then" | "now" | "went"));
        verb.is_some_and(|v| {
            !NOT_A_CLAIM.contains(v) && (v.ends_with("ed") && v.len() > 3 || IRREGULAR.contains(v))
        })
    })
}

/// AS-45: said to a model that answers right after a failed call.
pub(crate) fn retry_words(error: &str) -> String {
    format!(
        "[Editor: your last call failed: {} Fix the arguments and call it again, or tell the user plainly that you could not do it. Do not say a change was made if it was not.]",
        truncate(error, 600)
    )
}

/// The check's picture, with its caption (AS-20).
pub fn push_check(history: &mut Vec<Turn>, o: Outcome) {
    for p in o.pictures {
        history.push(Turn::UserImage {
            caption: format!("{CHECK_CAPTION} ({})", truncate(&o.text, 200)),
            png_base64: p,
        });
    }
}

/// AS-30: a `generate` call: the material from the editor, the picture
/// model, the result placed.
fn generate(
    mcp: &mut Mcp,
    id: u64,
    g: &dyn Generator,
    args: &Value,
    report: &mut dyn FnMut(Step),
) -> Outcome {
    let prompt = args["prompt"].as_str().unwrap_or("").trim().to_string();
    report(Step::Calling("generate".into(), truncate(&prompt, 120)));
    let image = args.get("image").filter(|v| v.is_string());
    let done = (|| -> Result<Outcome, String> {
        if prompt.is_empty() {
            return Err("generate: say what should be there (prompt)".into());
        }
        let mut ma = json!({"prompt": prompt});
        if let Some(i) = image {
            ma["image"] = i.clone();
        }
        let r = rpc(
            mcp,
            id,
            "tools/call",
            json!({"name": "generate_material", "arguments": ma}),
        )?;
        let m = material(&outcome(&r))?;
        let png = g.generate(&m.prompt, &m.area, &m.mask)?;
        let r = rpc(
            mcp,
            id + 1,
            "tools/call",
            json!({"name": "generate_place", "arguments": place_args(&m, &png, image)}),
        )?;
        let mut o = outcome(&r);
        if !o.error {
            o.text = format!("Generated {} x {}. {}", m.rect.w, m.rect.h, o.text);
        }
        Ok(o)
    })();
    let o = done.unwrap_or_else(|e| Outcome {
        text: e,
        error: true,
        ..Default::default()
    });
    report(Step::Result(
        "generate".into(),
        truncate(&o.text, 200),
        o.error,
    ));
    o
}

#[cfg(test)]
mod tests {
    use super::provider::ToolCall;
    use super::*;

    /// AS-126: help without `lang` answers in the request's language; a
    /// given one is kept, other tools are left alone.
    #[test]
    fn help_answers_in_the_language_of_the_request() {
        use crate::i18n::Lang;
        let fr = language::of("Comment dissocier des calques ?");
        let got = help_in_their_language("help", json!({"question": "ungroup"}), fr, "");
        assert_eq!(got["lang"], "fr");
        let kept =
            help_in_their_language("help", json!({"question": "ungroup", "lang": "de"}), fr, "");
        assert_eq!(kept["lang"], "de");
        let unknown = help_in_their_language("help", json!({"question": "ungroup"}), None, "");
        assert!(unknown.get("lang").is_none());
        let other = help_in_their_language(
            "apply",
            json!({"operation": "blur"}),
            Some(Lang::Ja),
            "make it blurry",
        );
        assert!(other.get("lang").is_none());
        // AS-131: the person's words go with a help call, not the editor's
        // notes; the model is not shown the argument.
        let asked = help_in_their_language(
            "help",
            json!({"question": "mask"}),
            fr,
            "Comment créer un masque d'écrêtage ?\n[State of \"a\": nothing]",
        );
        assert_eq!(asked["request"], "Comment créer un masque d'écrêtage ?");
        assert!(other.get("request").is_none());
        let defs = parse_tools(&json!({"tools": crate::mcp::tool_list()}));
        let help = model_tools(&defs, false, Eyes::default())
            .into_iter()
            .find(|t| t.name == "help")
            .unwrap();
        assert!(help.schema["properties"].get("request").is_none());
        assert!(help.schema["properties"].get("question").is_some());
    }
    use crate::core::Image;

    /// A scripted model: answers with the replies given, in order, and
    /// records what it was shown.
    struct Scripted {
        replies: Vec<Reply>,
        seen: Vec<usize>,
        tools: Vec<String>,
    }

    impl Provider for Scripted {
        fn chat(&mut self, turns: &[Turn], tools: &[ToolDef]) -> Result<Reply, String> {
            assert!(
                tools.iter().any(|t| t.name == "apply"),
                "the editor's tools are offered"
            );
            self.tools = tools.iter().map(|t| t.name.clone()).collect();
            self.seen.push(turns.len());
            if self.replies.is_empty() {
                return Ok(Reply {
                    text: "Done.".into(),
                    calls: vec![],
                    ..Default::default()
                });
            }
            Ok(self.replies.remove(0))
        }
        fn describe(&self) -> String {
            "scripted".into()
        }
    }

    fn scripted(replies: Vec<Reply>) -> Scripted {
        Scripted {
            replies,
            seen: vec![],
            tools: vec![],
        }
    }

    fn call(name: &str, args: Value) -> Reply {
        Reply {
            text: String::new(),
            calls: vec![ToolCall {
                id: format!("id-{name}"),
                name: name.into(),
                arguments: args,
            }],
            ..Default::default()
        }
    }

    /// A picture model that paints the area green.
    struct Green;

    impl Generator for Green {
        fn generate(&self, prompt: &str, area: &str, mask: &str) -> Result<Vec<u8>, String> {
            assert_eq!(prompt, "a lawn");
            let a =
                crate::formats::load_bytes(&picture::decode_base64(area).unwrap(), None).unwrap();
            let m =
                crate::formats::load_bytes(&picture::decode_base64(mask).unwrap(), None).unwrap();
            assert_eq!((a.w, a.h), (m.w, m.h));
            assert!(m.px.iter().any(|p| p[0] == 255) && m.px.iter().any(|p| p[0] == 0));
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

    /// AS-38: the very same call twice in a row is refused; other
    /// calls in between make it fine again (select all, select none,
    /// select all); an edit clears the memory; refusals add up to giving up.
    /// a run stopped for going round in circles says what stays.
    /// AS-74: a call written as text is nudged once; ordinary words are not.
    #[test]
    fn a_call_written_out_as_text_is_nudged() {
        for said in [
            "light {exposure: -0.5}\nNothing was changed.",
            "`apply({operation: \"invert\"})`",
            "- layer {action: new}",
        ] {
            assert!(looks_like_a_call(said), "{said}");
            let n = answer_nudge(None, &[], false, "make it darker", said);
            assert!(n.unwrap().contains("text of a call"), "{said}");
        }
        for said in [
            "I made the picture darker.",
            "Light is what you need: try the exposure slider.",
            "You can apply a look from the Gallery tab.",
            "",
        ] {
            assert!(!looks_like_a_call(said), "{said}");
        }
        // Once something was done, the words are not second-guessed.
        let done = vec!["Light".to_string()];
        assert!(
            answer_nudge(
                None,
                &done,
                false,
                "make it darker",
                "light {exposure: -0.5}"
            )
            .is_none()
        );
    }

    /// AS-59, #671: a folder batch that wrote its copies leaves the open
    /// picture alone; "I made 3 JPG copies" is then true and is not sent
    /// back. A look alone still is.
    #[test]
    fn a_change_claimed_after_writing_files_is_believed() {
        let said = "I made 3 JPG copies in holiday-web-0.";
        let ask = "make JPG copies of the photos in /tmp/holiday in /tmp/web";
        assert!(answer_nudge(None, &[], false, ask, said).is_some());
        assert!(answer_nudge(None, &[], true, ask, said).is_none());
        assert!(writes_files(
            "macro",
            &json!({"action": "batch", "folder": "/tmp/a"})
        ));
        assert!(writes_files("save_image", &json!({"path": "/tmp/a.jpg"})));
        assert!(!writes_files("macro", &json!({"action": "list"})));
        assert!(!writes_files("view_image", &json!({})));
    }

    #[test]
    fn the_stopped_message_says_earlier_steps_stay() {
        assert!(REPEATING.contains("already did stays"));
        assert!(REPEATING.contains("History"));
    }

    #[test]
    fn repeated_calls_are_refused_and_then_given_up() {
        let a = json!({"shape": "all"});
        let b = json!({"shape": "none"});
        let mut r = Repeats::default();
        assert!(r.refuse("select", &a).is_none(), "first time runs");
        assert!(r.refuse("select", &b).is_none(), "other arguments run");
        assert!(r.refuse("select", &a).is_none(), "all, none, all is fine");
        let o = r.refuse("select", &a).expect("twice in a row is refused");
        assert!(o.error && o.text.contains("exact call"));
        r.edited();
        assert!(
            r.refuse("select", &a).is_none(),
            "after an edit it may run again"
        );
        assert!(!r.gave_up());
        for _ in 0..MAX_REPEATS {
            r.refuse("select", &a);
        }
        assert!(r.gave_up());
    }

    /// AS-49: an answer after only selecting, when selecting was not asked
    /// for, is sent back; asking to select is not.
    #[test]
    fn selecting_alone_is_sent_back_unless_selecting_was_asked() {
        let sel = vec!["Select object".to_string()];
        let n = answer_nudge(None, &sel, false, "make the lake bluer", "Done.").unwrap();
        assert!(n.contains("only made a selection"), "{n}");
        assert!(answer_nudge(None, &sel, false, "Select the sky", "Done.").is_none());
        assert!(answer_nudge(None, &[], false, "make it bluer", "Sure.").is_none());
        let done = vec!["Select object".to_string(), "Light".to_string()];
        assert!(answer_nudge(None, &done, false, "make the lake bluer", "Done.").is_none());
        // AS-59: a claimed change with nothing done is sent back.
        let n = answer_nudge(
            None,
            &[],
            false,
            "make it black and white",
            "I applied the effect.",
        )
        .unwrap();
        assert!(n.contains("no call changed the picture"), "{n}");
        assert!(answer_nudge(None, &[], false, "make it bw", "Which area do you mean?").is_none());
        assert!(
            answer_nudge(
                None,
                &[],
                false,
                "is it sharp?",
                "I have looked: it is sharp."
            )
            .is_none()
        );
        assert!(
            answer_nudge(
                None,
                &[],
                false,
                "[Guide me: x] make it bw",
                "I made the panel ready."
            )
            .is_none()
        );
        assert!(claims_change("I made it black and white."));
        assert!(!claims_change("I have opened the Light panel for you."));
        assert!(answer_nudge(None, &[], false, "make it bw", "I cannot do that.").is_none());
        assert!(claims_change("I have turned the image black and white."));
        // AS-59: any first-person past verb, and a promise, is a claim.
        assert!(claims_change(
            "I straightened the horizon by applying the tool."
        ));
        assert!(claims_change(
            "I selected the base layer and will now reduce the noise again."
        ));
        assert!(claims_change(
            "I lowered the vibrance to make it less saturated."
        ));
        assert!(!claims_change(
            "I wanted to check, but the picture is sharp."
        ));
        assert!(!claims_change("The lake is a muted blue-green."));
        assert!(!claims_change("I looked at the picture and it is sharp."));
        assert!(!claims_change("I have to ask: which one?"));
        // AS-56: words are asked for when there are none and nothing was done.
        assert!(
            answer_nudge(None, &[], false, "how do I crop?", "  ")
                .unwrap()
                .contains("no answer in words")
        );
        assert!(answer_nudge(None, &done, false, "x", "").is_none());
        assert!(
            answer_nudge(Some("bad".into()), &done, false, "x", "Done.")
                .unwrap()
                .contains("last call failed")
        );
    }

    /// LC-3: in another interface language the prompt says which, and to
    /// answer in it; in English it is unchanged.
    #[test]
    fn the_prompt_names_the_interface_language() {
        use crate::i18n::Lang;
        assert_eq!(interface_language(Lang::En), "");
        assert_eq!(interface_language(Lang::Pseudo), "");
        let ru = interface_language(Lang::Ru);
        assert!(
            ru.contains("interface is in Russian: answer in Russian"),
            "{ru}"
        );
        assert!(ru.contains("unless they write in another language"), "{ru}");
        assert!(interface_language(Lang::ZhHans).contains("Simplified Chinese"));
    }

    /// AS-48: the prompt says how to change all but a thing.
    #[test]
    fn the_prompt_says_to_invert_to_change_all_but_a_thing() {
        let p = system_prompt(false, Eyes::default());
        assert!(p.contains("select {shape: invert}"), "{p}");
        assert!(p.contains("undo everything -> undo {steps: 50}"), "{p}");
        // AS-70: flip, rotate and crop-what-stays examples.
        assert!(
            p.contains("upside down -> flip {axis: vertical}")
                && p.contains("crop {x, y, width, height} of what stays"),
            "{p}"
        );
        // AS-68: apply for ordinary edits, not a layer per edit.
        assert!(p.contains("For an ordinary edit use apply"), "{p}");
        // AS-67: a circle around a thing is select + stroke.
        assert!(p.contains("apply stroke {width: 6"), "{p}");
        // AS-65: the reply is in the person's language.
        assert!(
            p.contains("Reply in the language the person wrote in"),
            "{p}"
        );
        // AS-64: a frame is the border operation.
        assert!(p.contains("apply border {size: 30"), "{p}");
        // AS-62: crop around a thing.
        assert!(p.contains("crop around a thing -> select it"), "{p}");
        // AS-61: examples for "too saturated" and "cartoon".
        assert!(
            p.contains("vibrance {saturation: -30}") && p.contains("hand_drawing or posterize"),
            "{p}"
        );
        // AS-60: edits change the active layer only.
        assert!(p.contains("Edits change the ACTIVE layer only"), "{p}");
        // AS-50: a concrete call for "bluer", with the sign convention.
        assert!(
            p.contains("{midtones_yellow_blue: 30}")
                && p.contains("redder, bluer or greener")
                && p.contains("midtones_cyan_red: 30"),
            "{p}"
        );
    }

    /// UX-111: a failure reads in words; a success adds no line.
    #[test]
    fn only_failures_add_a_result_line() {
        assert_eq!(result_line(true), Some(FAILED_STEP));
        assert_eq!(result_line(false), None);
    }

    /// AS-58, AS-118: every request carries the state: the History
    /// numbered without parameters, the selection in force with what made
    /// it, the active layer when there are several.
    #[test]
    fn the_state_is_told_with_every_request() {
        let info = r#"{"image":"a","history":["Light {\"contrast\":30}","Select clothes","White balance {\"temperature\":20}"],
            "selection":{"x":0,"y":0,"width":1400,"height":171,"share":"18.0% of the image","made_by":"Select clothes"},
            "layers":3,"active_layer":1}"#;
        let n = state_note(info);
        assert!(
            n.contains("1. Light; 2. Select clothes; 3. White balance.")
                && n.contains("Selection in force: Select clothes, 18.0% of the image")
                && n.contains("target: whole")
                && n.contains("Active layer: 2 of 3"),
            "{n}"
        );
        assert!(!n.contains("contrast"), "{n}");
        let none = state_note(
            r#"{"image":"a","history":[],"selection":null,"layers":1,"active_layer":0}"#,
        );
        assert_eq!(
            none,
            "\n[State of \"a\": History, oldest first: no steps yet. Nothing selected.]"
        );
        // Only the newest twelve steps, numbered as the History numbers them.
        let many: Vec<String> = (1..=15).map(|i| format!("\"Step {i}\"")).collect();
        let n = state_note(&format!(
            r#"{{"image":"a","history":[{}]}}"#,
            many.join(",")
        ));
        assert!(
            n.contains("3 earlier, then 4. Step 4;") && n.contains("15. Step 15."),
            "{n}"
        );
        assert_eq!(state_note("not json"), "");
    }

    /// AS-57: a failed last call with nothing done still draws the note when
    /// the answer claims something; a plain "I could not" does not.
    #[test]
    fn a_claim_after_a_failed_call_with_nothing_done_is_flagged() {
        let mut p = Policy::default();
        p.step(policy::Event::Fail);
        let a = finish("I have opened the panel for a drop shadow.", &p);
        assert!(a.ends_with(&policy::failed_last()), "{a}");
        let b = finish("I applied the look.", &p);
        assert!(b.ends_with(&policy::failed_last()), "{b}");
        let c = finish("I could not do that.", &p);
        assert_eq!(c, "I could not do that.\nNothing was changed.");
        let ok = Policy::default();
        assert!(!finish("I have opened the panel.", &ok).contains("failed"));
    }

    /// AS-55: a question is not answered with an edit; a request phrased as
    /// a question is.
    #[test]
    fn a_question_is_not_an_edit() {
        assert!(is_question("Is my photo sharp enough to print?"));
        assert!(is_question("how do I crop a picture?"));
        assert!(!is_question("Can you make it brighter?"));
        // AS-55: other languages.
        assert!(is_question("Как обрезать картинку?"));
        assert!(is_question("Wie schneide ich ein Bild zu?"));
        assert!(!is_question("Сделай фото ярче"));
        assert!(!is_question("Mach das Bild schwarzweiß"));
        assert!(!is_question("make it sharper"));
        let o = unasked("apply", "is my photo sharp enough to print?").unwrap();
        assert!(o.error && o.text.contains("asked a question"));
        assert!(unasked("unsharp_mask", "what is sharpening?").is_some());
        assert!(unasked("view_image", "is my photo sharp enough to print?").is_none());
        assert!(unasked("show_panel", "how do I crop a picture?").is_none());
        assert!(unasked("apply", "can you make it brighter?").is_none());
    }

    /// AS-76: `overwrite: true` only when the request says replace.
    #[test]
    fn replacing_a_file_needs_the_word() {
        let args = json!({"path": "/x/a.jpg", "overwrite": true});
        let o = overwrites_unasked("save_image", &args, "save it as a.jpg").unwrap();
        assert!(o.error && o.text.contains("replacing a file"));
        assert!(
            overwrites_unasked("save_image", &args, "save it over a.jpg, replace it").is_none()
        );
        assert!(overwrites_unasked("save_image", &args, "Overwrite a.jpg").is_none());
        let plain = json!({"path": "/x/a.jpg"});
        assert!(overwrites_unasked("save_image", &plain, "save it as a.jpg").is_none());
        assert!(overwrites_unasked("apply", &args, "save it").is_none());
    }

    /// The prompt keeps "remove the background" apart from remove_object
    /// (the default model removed the subject itself in one try in two).
    #[test]
    fn remove_the_background_is_a_mask() {
        assert!(SYSTEM.contains("remove_object would delete the subject itself"));
        // "All but one thing": select it, invert, then edit.
        assert!(SYSTEM.contains("select the lake, invert, black_and_white"));
        // Sky edits: select the sky, then the operation that does it.
        assert!(SYSTEM.contains(
            "select {shape: sky, feather: 20}, then darken it with light {exposure: -0.5}"
        ));
        // AS-82: the selection tools and dodge and burn are named.
        for want in [
            "select {shape: expand | contract | smooth | border, amount: 4}",
            "select {shape: color_range, x, y}",
            "select {shape: save, name}",
            "dodge_burn {amount: 30, range: midtones}",
        ] {
            assert!(SYSTEM.contains(want), "{want}");
        }
    }

    /// AS-52: no saving or closing unless asked.
    #[test]
    fn saving_and_closing_need_asking() {
        let o = unasked("save_image", "make it smaller for email").unwrap();
        assert!(o.error && o.text.contains("File › Export"));
        assert!(unasked("save_image", "Save it as a jpg").is_none());
        assert!(unasked("save_image", "export for the web").is_none());
        assert!(unasked("close_image", "rotate it").is_some());
        assert!(unasked("close_image", "close this picture").is_none());
        assert!(unasked("apply", "make it smaller for email").is_none());
    }

    /// AS-47: Lens blur from a model needs the point to keep sharp.
    #[test]
    fn lens_blur_needs_a_focus_point() {
        let none = refused("apply", &json!({"operation": "lens_blur"}), None).unwrap();
        assert!(none.error && none.text.contains("focus"));
        assert!(refused("lens_blur", &json!({"amount": 50}), None).is_some());
        assert!(refused("lens_blur", &json!({"focus": []}), None).is_some());
        let ok = json!({"operation": "lens_blur", "parameters": {"focus": [[250, 650]]}});
        assert!(refused("apply", &ok, None).is_none());
        assert!(refused("lens_blur", &json!({"focus": [[250, 650]]}), None).is_none());
        assert!(refused("apply", &json!({"operation": "blur"}), None).is_none());
    }

    /// A model whose provider refuses pictures, as llama-server without a
    /// vision part does.
    struct TextOnly {
        replies: Vec<Reply>,
        refused: usize,
        last: Vec<Turn>,
    }

    impl Provider for TextOnly {
        fn chat(&mut self, turns: &[Turn], _tools: &[ToolDef]) -> Result<Reply, String> {
            if eyes::has_pictures(turns) {
                self.refused += 1;
                return Err("500: image input is not supported - hint: if this is unexpected, you may need to provide the mmproj".into());
            }
            self.last = turns.to_vec();
            Ok(if self.replies.is_empty() {
                Reply {
                    text: "It is a dark picture.".into(),
                    calls: vec![],
                    ..Default::default()
                }
            } else {
                self.replies.remove(0)
            })
        }
        fn describe(&self) -> String {
            "text only".into()
        }
    }

    /// AS-101: a provider that refuses a picture is asked again with the
    /// picture in words, once, and the rest of the conversation stays in
    /// words without being refused again.
    #[test]
    fn a_model_that_refuses_pictures_gets_them_in_words() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(40, 30, [10, 20, 30]),
            None,
        ));
        let mut model = TextOnly {
            replies: vec![call("view_image", json!({"max_size": 64}))],
            refused: 0,
            last: vec![],
        };
        let mut history = Vec::new();
        let mut said = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let answer = run(
            &mut model,
            &mut history,
            "what is in the picture?",
            &mut mcp,
            &mut |s| {
                if let Step::Said(t) = s {
                    said.push(t)
                }
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(answer.starts_with("It is a dark picture."), "{answer}");
        assert_eq!(model.refused, 1, "refused once, then in words");
        assert_eq!(said, vec![eyes::NOT_SEEING.to_string()]);
        assert!(eyes::is_blind(&history) && !eyes::has_pictures(&history));
        assert!(model.last.iter().any(
            |t| matches!(t, Turn::User(u) if u.starts_with("The picture from view_image") && u.contains(eyes::IN_WORDS))
        ));
        // The next request of the conversation is in words from the start.
        model.replies = vec![call("view_image", json!({"max_size": 64}))];
        run(
            &mut model,
            &mut history,
            "and now?",
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(model.refused, 1);
    }

    /// AS-99: the finding models change how things are found, and only
    /// then are find and describe offered.
    #[test]
    fn the_finding_models_change_the_recipe_and_the_tools() {
        assert!(SYSTEM.contains(RULER_LOOK) && SYSTEM.contains(RULER_FIRST));
        let none = system_prompt(true, Eyes::default());
        assert!(none.contains(RULER_LOOK) && !none.contains("shape: words"));
        assert!(!none.contains(PARTS_LINE));
        let words = system_prompt(
            true,
            Eyes {
                words: true,
                ..Eyes::default()
            },
        );
        assert!(words.contains(EYES_LOOK) && words.contains(EYES_FIRST));
        assert!(!words.contains(RULER_LOOK) && !words.contains(RULER_FIRST));
        let all = system_prompt(
            true,
            Eyes {
                words: true,
                parts: true,
                ..Eyes::default()
            },
        );
        assert!(all.contains(&format!("{EYES_LOOK}{PARTS_LINE}")));
        let parts = system_prompt(
            true,
            Eyes {
                parts: true,
                ..Eyes::default()
            },
        );
        assert!(parts.contains(&format!("{RULER_LOOK}{PARTS_LINE}")));
        let defs: Vec<ToolDef> = ["apply", "find", "describe", "select"]
            .iter()
            .map(|n| ToolDef {
                name: (*n).into(),
                description: String::new(),
                schema: json!({}),
            })
            .collect();
        let names = |e: Eyes| -> Vec<String> {
            model_tools(&defs, false, e)
                .into_iter()
                .map(|t| t.name)
                .collect()
        };
        assert_eq!(names(Eyes::default()), ["apply", "select"]);
        assert_eq!(
            names(Eyes {
                words: true,
                ..Eyes::default()
            }),
            ["apply", "find", "describe", "select"]
        );
        // OM-5: read_text and its line only with the text model.
        let mut with_read = defs.clone();
        with_read.push(ToolDef {
            name: "read_text".into(),
            description: String::new(),
            schema: json!({}),
        });
        let tools = |e: Eyes| -> Vec<String> {
            model_tools(&with_read, false, e)
                .into_iter()
                .map(|t| t.name)
                .collect()
        };
        assert!(!tools(Eyes::default()).contains(&"read_text".to_string()));
        let text = Eyes {
            text: true,
            ..Eyes::default()
        };
        assert!(tools(text).contains(&"read_text".to_string()));
        assert!(system_prompt(true, text).contains(READ_TEXT_LINE));
        assert!(!system_prompt(true, Eyes::default()).contains("call read_text"));
        // The removal of text is in every model's prompt (the editor finds it).
        assert!(SYSTEM.contains("apply remove_text"));
    }

    /// AS-105: a half turn asked for as a flip is made as the flip; a half
    /// turn that was asked for, a mirroring scale and other calls are not
    /// touched.
    #[test]
    fn a_half_turn_is_not_a_flip() {
        let turn = json!({"action": "transform", "degrees": 180, "image": "a-1"});
        let flip = |p: &str| flip_for_half_turn("layer", &turn, p);
        assert_eq!(
            flip("flip it upside down"),
            Some(json!({"operation": "flip", "parameters": {"axis": "vertical"}, "image": "a-1"}))
        );
        assert_eq!(
            flip("make it mirrored").unwrap()["parameters"]["axis"],
            "horizontal"
        );
        assert_eq!(flip("flip it").unwrap()["parameters"]["axis"], "vertical");
        // Asked to turn it 180 degrees: that is what it is.
        assert!(flip("rotate it 180 degrees").is_none());
        assert!(flip("turn it upside down").is_none());
        assert!(flip("make it warmer").is_none());
        // Both axes mirrored is the same half turn.
        let both_axes = json!({"action": "transform", "scale": -1, "dx": 0, "dy": 0});
        assert!(flip_for_half_turn("layer", &both_axes, "flip it upside down").is_some());
        // The model's habits: the picture's center in `x` and `y`, and the
        // scale written on both axes beside `scale`.
        let centered =
            json!({"action": "transform", "dx": 0, "dy": 0, "scale": -1, "x": 700, "y": 466});
        assert!(flip_for_half_turn("layer", &centered, "flip it upside down").is_some());
        let written = json!({"action": "transform", "scale": -1, "scale_x": -1, "scale_y": -1, "dx": 0, "dy": 0});
        assert!(flip_for_half_turn("layer", &written, "flip it upside down").is_some());
        // Not a half turn, or a mirror (a negative scale), or another tool.
        let quarter = json!({"action": "transform", "degrees": 90});
        assert!(flip_for_half_turn("layer", &quarter, "flip it").is_none());
        let mirror = json!({"action": "transform", "scale_y": -1});
        assert!(flip_for_half_turn("layer", &mirror, "flip it").is_none());
        let both = json!({"action": "transform", "degrees": 180, "scale_x": -1});
        assert!(flip_for_half_turn("layer", &both, "flip it").is_none());
        assert!(flip_for_half_turn("apply", &json!({"operation": "flip"}), "flip it").is_none());
    }

    /// AS-105: a quarter turn of the picture is made as `apply rotate`; a
    /// layer turned on purpose, a direction named, or another angle is not.
    #[test]
    fn a_quarter_turn_of_the_picture_is_apply_rotate() {
        let turn = json!({"action": "transform", "degrees": 90, "image": "a-1"});
        let call = |p: &str| picture_call_for_layer_turn("layer", &turn, p);
        assert_eq!(
            call("rotate it a quarter turn"),
            Some(json!({"operation": "rotate", "parameters": {"degrees": 90.0}, "image": "a-1"}))
        );
        assert!(call("turn the picture").is_some());
        // The layer, a direction, or a flip's words: left as the model made it.
        assert!(call("rotate this layer").is_none());
        assert!(call("rotate it clockwise").is_none());
        assert!(call("make it warmer").is_none());
        let other = json!({"action": "transform", "degrees": 45});
        assert!(picture_call_for_layer_turn("layer", &other, "rotate it").is_none());
        let moved = json!({"action": "transform", "degrees": 90, "dx": 30});
        assert!(picture_call_for_layer_turn("layer", &moved, "rotate it").is_none());
        let apply = json!({"operation": "rotate", "parameters": {"degrees": 90}});
        assert!(picture_call_for_layer_turn("apply", &apply, "rotate it").is_none());
        // A model's work asked for as an adjustment layer is made as a step.
        let adj = json!({"action": "add_adjustment", "operation": "line_drawing", "parameters": {"style": "fine"}});
        let made = picture_call_for_layer_turn("layer", &adj, "turn it into a pen drawing");
        assert_eq!(
            made,
            Some(json!({"operation": "line_drawing", "parameters": {"style": "fine"}}))
        );
        assert!(
            picture_call_for_layer_turn("layer", &adj, "add a line drawing adjustment layer")
                .is_none()
        );
        let classic = json!({"action": "add_adjustment", "operation": "unsharp_mask"});
        assert!(picture_call_for_layer_turn("layer", &classic, "sharpen it").is_none());
    }

    /// AS-121: a folder call refused for a missing folder is refused with
    /// the paths the person wrote in the request.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_folder_call_that_lost_its_folders_is_refused_with_the_paths_written() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("Shop photos").join("in");
        std::fs::create_dir_all(&src).unwrap();
        crate::formats::save(&src.join("a.png"), &Image::new(40, 20, [9, 9, 9]), None).unwrap();
        let out = dir.path().join("out-1");
        let mut session = crate::engine::Session::default();
        let mut model = scripted(vec![
            call(
                "macro",
                json!({"action": "batch", "format": "jpg", "long_side": 800}),
            ),
            call(
                "macro",
                json!({"action": "batch", "format": "jpg", "long_side": 800,
                       "from": src.to_str().unwrap(), "to": out.to_str().unwrap()}),
            ),
            Reply {
                text: "Done.".into(),
                calls: vec![],
                ..Default::default()
            },
        ]);
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let request = format!(
            "Copy every picture in {} as a JPEG no wider than 800 px into {}",
            src.display(),
            out.display()
        );
        run(
            &mut model,
            &mut history,
            &request,
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let refused = history
            .iter()
            .find_map(|t| match t {
                Turn::ToolResult { text, .. } if text.contains("give the `from` folder") => {
                    Some(text.clone())
                }
                _ => None,
            })
            .expect("the first call was refused");
        assert!(
            refused.contains(&format!("`{}` (an existing folder)", src.display())),
            "{refused}"
        );
        assert!(
            refused.contains(&format!("`{}` (not there yet)", out.display())),
            "{refused}"
        );
        assert!(out.join("a.jpg").exists(), "the mended call ran");
    }

    /// AS-137: a folder the model cut at the start is the one in the
    /// request: the call runs on it and the result says so.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_folder_cut_at_the_start_is_taken_from_the_request() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir
            .path()
            .join("work")
            .join("bench")
            .join("batch")
            .join("in");
        std::fs::create_dir_all(&src).unwrap();
        crate::formats::save(&src.join("a.png"), &Image::new(40, 20, [9, 9, 9]), None).unwrap();
        let out = src.with_file_name("out");
        let mut session = crate::engine::Session::default();
        let mut model = scripted(vec![
            call(
                "convert_folder",
                json!({"from": "/bench/batch/in", "to": "batch/out", "format": "jpg"}),
            ),
            Reply {
                text: "Done.".into(),
                calls: vec![],
                ..Default::default()
            },
        ]);
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let request = format!(
            "Make a JPEG of every picture in {} and put them in {}",
            src.display(),
            out.display()
        );
        run(
            &mut model,
            &mut history,
            &request,
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let result = history
            .iter()
            .find_map(|t| match t {
                Turn::ToolResult { text, .. } => Some(text.clone()),
                _ => None,
            })
            .unwrap();
        assert!(out.join("a.jpg").exists(), "{result}");
        assert!(
            result.contains(&format!(
                "`/bench/batch/in` was taken as `{}`, the path in the request.",
                src.display()
            )),
            "{result}"
        );
    }

    /// AS-124: a question about using Pixtorium is looked up, not refused
    /// (AS-55 refuses edits, not looking), and the lookup answers in the
    /// person's language with the menu path and the shortcut.
    #[test]
    fn a_how_to_question_is_answered_from_the_help() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(40, 30, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![
            call("help", json!({"question": "undo", "lang": "ja"})),
            Reply {
                text: "編集メニューから取り消せます（Ctrl+Z）。".into(),
                calls: vec![],
                ..Default::default()
            },
        ]);
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        run(
            &mut model,
            &mut history,
            "元に戻すにはどうすればいいですか？",
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let looked = history
            .iter()
            .find_map(|t| match t {
                Turn::ToolResult { name, text, .. } if name == "help" => Some(text.clone()),
                _ => None,
            })
            .expect("help was called");
        assert!(looked.contains("Ctrl+Z"), "{looked}");
        assert!(
            looked.contains(&crate::i18n::path_in(crate::i18n::Lang::Ja, "Edit › Undo")),
            "{looked}"
        );
        assert!(!looked.contains("Not done"), "{looked}");
    }

    /// AS-45: a model that answers right after a failed call is sent back to
    /// it once; a second answer is taken.
    #[test]
    fn a_failed_call_is_retried_once_before_the_answer() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(40, 30, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![
            call(
                "apply",
                json!({"operation": "invert", "parameters": {"bad": 1}}),
            ),
            Reply {
                text: "I inverted it.".into(),
                calls: vec![],
                ..Default::default()
            },
            call("apply", json!({"operation": "invert"})),
            Reply {
                text: "Now it is inverted.".into(),
                calls: vec![],
                ..Default::default()
            },
        ]);
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let answer = run(
            &mut model,
            &mut history,
            "invert it",
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(answer, "Now it is inverted.\nDone: Invert.");
        assert!(history.iter().any(
            |t| matches!(t, Turn::User(u) if u.contains("your last call failed") && u.contains("unknown parameter"))
        ));
        // Only once: a model that answers again after another failure is taken.
        let mut model = scripted(vec![
            call(
                "apply",
                json!({"operation": "invert", "parameters": {"bad": 1}}),
            ),
            Reply {
                text: "Sorry.".into(),
                calls: vec![],
                ..Default::default()
            },
            Reply {
                text: "I could not.".into(),
                calls: vec![],
                ..Default::default()
            },
        ]);
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let answer = run(
            &mut model,
            &mut history,
            "invert it",
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(answer, "I could not.\nNothing was changed.");
    }

    /// AS-38: "select" over and over with new arguments, nothing
    /// applied, is refused after a few; looking is exempt.
    #[test]
    fn a_streak_of_one_tool_without_an_edit_is_refused() {
        let mut r = Repeats::default();
        for i in 0..MAX_STREAK {
            assert!(r.refuse("select", &json!({"x": i})).is_none(), "try {i}");
        }
        let o = r.refuse("select", &json!({"x": 99})).expect("too many");
        assert!(o.text.contains("many times in a row"));
        let mut r = Repeats::default();
        for i in 0..20 {
            assert!(r.refuse("view_image", &json!({"x": i})).is_none());
        }
        assert!(!r.gave_up());
    }

    #[test]
    fn the_model_edits_through_the_editors_tools() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(40, 30, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![
            call("view_image", json!({"max_size": 64})),
            call("apply", json!({"operation": "invert"})),
            call("apply", json!({"operation": "no_such_thing"})),
        ]);
        let mut steps = Vec::new();
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let answer = run(
            &mut model,
            &mut history,
            "invert it",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
        )
        .unwrap();
        // AS-6: the record lists the steps made.
        assert_eq!(
            answer,
            format!("Done.\nDone: Invert.\n{}", policy::failed_last()),
            "the last call (no_such_thing) failed"
        );
        // The picture was shown to the model as an image.
        assert!(history.iter().any(|t| matches!(t, Turn::UserImage { .. })));
        assert!(steps.contains(&Step::Calling(
            "apply".into(),
            "{\"operation\":\"invert\"}".into()
        )));
        assert!(
            steps
                .iter()
                .any(|s| matches!(s, Step::Result(n, _, true) if n == "apply")),
            "errors are reported"
        );
        let id = session.list()[0].0.clone();
        let px = session.image(&id).unwrap().get(0, 0);
        assert_eq!(px, [245, 235, 225], "inverted");
        assert!(
            model.seen.windows(2).all(|w| w[1] > w[0]),
            "the conversation grows"
        );
        // Without a picture model: no generate tool, and the prompt says
        // what to answer (AS-31); the two halves are not the model's.
        assert!(!model.tools.iter().any(|t| t == "generate"));
        assert!(!model.tools.iter().any(|t| t == "generate_material"));
        assert!(matches!(&history[0], Turn::System(s) if s.contains(picture::NO_KEY)));
    }

    /// AS-94: after an adjustment layer is added, the next pixel edit
    /// changes the photo instead of failing on the adjustment layer.
    #[test]
    fn an_edit_after_an_adjustment_layer_changes_the_photo() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(40, 30, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![
            call(
                "layer",
                json!({"action": "add_adjustment", "operation": "white_balance", "parameters": {"method": "manual", "temperature": 30}}),
            ),
            call("apply", json!({"operation": "invert"})),
        ]);
        let mut steps = Vec::new();
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let answer = run(
            &mut model,
            &mut history,
            "make it warmer, then invert it",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(
            !steps.iter().any(|s| matches!(s, Step::Result(_, _, true))),
            "nothing failed: {steps:?}"
        );
        assert!(answer.contains("Invert"), "{answer}");
        let told = history
            .iter()
            .find_map(|t| match t {
                Turn::ToolResult { name, text, .. } if name == "layer" => Some(text.clone()),
                _ => None,
            })
            .unwrap();
        assert!(
            told.contains("Layer 0, below the new adjustment layer, is active again"),
            "{told}"
        );
        let (_, d) = session.get(None).unwrap();
        assert_eq!(d.stack.layers.len(), 2);
        assert_eq!(d.stack.active, 0, "the photo is active");
    }

    /// AS-21: one redo of a content edit; a third try after undoing is
    /// refused with words to answer instead.
    #[test]
    fn a_content_edit_is_redone_once_only() {
        let mut r = Repeats::default();
        let g = |p: &str| json!({"prompt": p});
        assert!(r.refuse("generate", &g("a boat")).is_none());
        assert!(r.refuse("view_image", &json!({})).is_none());
        assert!(r.refuse("undo", &json!({})).is_none());
        assert!(
            r.refuse("generate", &g("a small boat")).is_none(),
            "one redo"
        );
        assert!(r.refuse("undo", &json!({"steps": 1})).is_none());
        let o = r
            .refuse("generate", &g("a white boat"))
            .expect("a second redo");
        assert_eq!(o.text, ONE_REDO);
        // Two different things, without undoing, are not redos.
        let mut r = Repeats::default();
        assert!(r.refuse("generate", &g("a boat")).is_none());
        assert!(r.refuse("select", &json!({"shape": "rectangle"})).is_none());
        assert!(r.refuse("generate", &g("a bird")).is_none());
        assert!(r.refuse("select", &json!({"shape": "ellipse"})).is_none());
        assert!(r.refuse("generate", &g("a cloud")).is_none());
        // The vignette's sign is told plainly.
        assert!(SYSTEM.contains("vignette {amount: -30} (negative darkens"));
        let v = crate::engine::catalog::find("vignette").unwrap();
        assert!(
            v.params[0].help.starts_with("Negative darkens"),
            "{}",
            v.params[0].help
        );
    }

    #[test]
    fn the_layer_below_is_found_from_the_result() {
        let ok = |t: &str| Outcome {
            text: t.into(),
            ..Default::default()
        };
        let add = json!({"action": "add_adjustment", "operation": "light"});
        assert_eq!(
            reselect_below(
                "layer",
                &add,
                &ok("a: New adjustment layer: Light. 3 layers; active: 2 (Light).")
            ),
            Some(1)
        );
        assert_eq!(
            reselect_below("layer", &json!({"action": "new"}), &ok("active: 2 (x).")),
            None
        );
        let failed = Outcome {
            error: true,
            ..ok("active: 2 (x).")
        };
        assert_eq!(reselect_below("layer", &add, &failed), None);
    }

    /// AS-146: with no picture model, a generate call is refused with how
    /// to set one up, and the transcript shows the call and the refusal.
    #[test]
    fn a_refused_generate_is_shown_with_why() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(60, 40, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![call("generate", json!({"prompt": "a boat"}))]);
        let mut steps = Vec::new();
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        run_with(
            &mut model,
            &mut history,
            "add a boat to the lake",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
            false,
            None,
        )
        .unwrap();
        assert!(steps.contains(&Step::Calling("generate".into(), "a boat".into())));
        assert!(steps.iter().any(
            |s| matches!(s, Step::Result(n, t, true) if n == "generate" && t.starts_with("To add or change things"))
        ));
        assert!(history.iter().any(
            |t| matches!(t, Turn::ToolResult { name, text, .. } if name == "generate" && text.starts_with(picture::NO_KEY))
        ));
    }

    /// AS-20, AS-30, AS-6: generating places a masked layer, the check is
    /// shown before the answer, and the answer carries the record.
    #[test]
    fn generating_is_checked_before_the_answer() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(60, 40, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![
            call(
                "select",
                json!({"shape": "rectangle", "x": 20, "y": 10, "width": 20, "height": 10}),
            ),
            call("generate", json!({"prompt": "a lawn"})),
            Reply {
                text: "Added a lawn.".into(),
                calls: vec![],
                ..Default::default()
            },
        ]);
        let mut steps = Vec::new();
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let answer = run_with(
            &mut model,
            &mut history,
            "add a lawn",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
            false,
            Some(&Green),
        )
        .unwrap();
        // AS-117: the rectangle was made to generate in: cleared at the end.
        assert_eq!(
            answer,
            "Added a lawn.\nDone: Select rectangle, Generate: a lawn, Deselect."
        );
        assert!(model.tools.iter().any(|t| t == "generate"));
        assert!(matches!(&history[0], Turn::System(s) if !s.contains(picture::NO_KEY)));
        // The check came after the generate result and before the answer.
        let check = history
            .iter()
            .position(|t| matches!(t, Turn::UserImage { caption, .. } if caption.starts_with(CHECK_CAPTION)))
            .expect("a check");
        let result = history
            .iter()
            .position(|t| matches!(t, Turn::ToolResult { name, .. } if name == "generate"))
            .unwrap();
        let answered = history
            .iter()
            .rposition(|t| matches!(t, Turn::Assistant(r) if r.calls.is_empty()))
            .unwrap();
        assert!(result < check && check < answered, "{history:?}");
        assert!(steps.contains(&Step::Calling("generate".into(), "a lawn".into())));
        assert!(
            steps
                .iter()
                .any(|s| matches!(s, Step::Result(n, t, false) if n == "generate" && t.starts_with("Generated 52 x 36")))
        );
        // Inside the selection green, outside untouched; a masked layer.
        let id = session.list()[0].0.clone();
        let img = session.image(&id).unwrap();
        assert_eq!(img.get(25, 15), [0, 200, 0]);
        assert_eq!(img.get(5, 5), [10, 20, 30]);
        assert_eq!(
            img.get(12, 12),
            [10, 20, 30],
            "in the area but outside the selection"
        );
        let (_, d) = session.get(Some(&id)).unwrap();
        assert_eq!(
            d.history,
            ["Select rectangle", "Generate: a lawn", "Deselect"]
        );
        let l = d.stack.layers.last().unwrap();
        assert!(l.mask.is_some() && l.name == "Generated: a lawn");
    }

    /// AS-20: an answer while a check is pending is not accepted.
    #[test]
    fn an_answer_before_the_check_is_shown_the_result_first() {
        // The model answers right after a content edit whose check the
        // loop could not make (a tool that reports an edit with no
        // picture): the policy is still what decides.
        let mut p = Policy::default();
        p.step(Event::Edit(vec!["Generate: x".into()]));
        p.step(Event::Answer);
        assert!(!p.answered);
        assert_eq!(finish("  ", &p), "Done: Generate: x.");
        assert_eq!(finish("Ok", &Policy::default()), "Ok\nNothing was changed.");
    }

    /// AS-14: calls in the same reply as one that showed a picture are
    /// not run.
    #[test]
    fn calls_decided_before_a_picture_was_seen_are_not_run() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(40, 30, [10, 20, 30]),
            None,
        ));
        let both = Reply {
            text: String::new(),
            calls: vec![
                ToolCall {
                    id: "a".into(),
                    name: "view_image".into(),
                    arguments: json!({"max_size": 64}),
                },
                ToolCall {
                    id: "b".into(),
                    name: "apply".into(),
                    arguments: json!({"operation": "invert"}),
                },
            ],
            ..Default::default()
        };
        let mut model = scripted(vec![both]);
        let mut steps = Vec::new();
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let answer = run(
            &mut model,
            &mut history,
            "invert it",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(answer, "Done.\nNothing was changed.");
        assert!(matches!(
            history.iter().find(|t| matches!(t, Turn::ToolResult { id, .. } if id == "b")),
            Some(Turn::ToolResult { text, .. }) if text.starts_with("Not run: view_image")
        ));
        let id = session.list()[0].0.clone();
        assert_eq!(session.image(&id).unwrap().get(0, 0), [10, 20, 30]);
    }

    /// AS-12: a removal of more than a third of the picture is refused.
    #[test]
    fn a_removal_of_most_of_the_picture_is_refused() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(40, 30, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![
            call("select", json!({"shape": "all"})),
            call("apply", json!({"operation": "remove_object"})),
        ]);
        let mut steps = Vec::new();
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let answer = run(
            &mut model,
            &mut history,
            "remove the tree",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
        )
        .unwrap();
        // Select all on a whole image changes nothing: no step.
        assert_eq!(answer, "Done.\nNothing was changed.");
        assert!(
            steps.iter().any(
                |s| matches!(s, Step::Result(n, t, true) if n == "apply" && t.contains("100%"))
            ),
            "{steps:?}"
        );
        // AS-45: the model was sent back to the failed call once, so the
        // refusal is the fourth turn from the end (refusal, answer, nudge, answer).
        assert!(matches!(
            &history[history.len() - 4],
            Turn::ToolResult { text, .. } if text.starts_with("Not done")
        ));
        assert!(refused("apply", &json!({"operation": "remove_object"}), Some(20.0)).is_none());
        assert!(refused("apply", &json!({"operation": "invert"}), Some(90.0)).is_none());
        assert!(refused("remove_object", &json!({}), Some(90.0)).is_some());
    }

    #[test]
    fn guided_mode_opens_instead_of_applying() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(8, 8, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![call("apply", json!({"operation": "invert"}))]);
        let mut steps = Vec::new();
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        run_with(
            &mut model,
            &mut history,
            "invert it",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
            true,
            Some(&Green),
        )
        .unwrap();
        assert!(
            steps
                .iter()
                .any(|s| matches!(s, Step::Calling(n, _) if n == "show_panel")),
            "{steps:?}"
        );
        assert!(
            !steps
                .iter()
                .any(|s| matches!(s, Step::Calling(n, _) if n == "apply"))
        );
        let id = session.list()[0].0.clone();
        assert_eq!(
            session.image(&id).unwrap().get(0, 0),
            [10, 20, 30],
            "nothing applied"
        );
        assert!(matches!(&history[1], Turn::User(t) if t.starts_with("[Guide me")));
        // AS-7: no generating in Guide me.
        assert!(!model.tools.iter().any(|t| t == "generate"));
    }

    /// UX-429: an edit at marks on the picture, asked for without them,
    /// opens its panel for the person to place them; with them it is made.
    #[test]
    fn an_edit_without_its_marks_opens_its_panel() {
        assert!(needs_marks(&json!({"operation": "perspective"})));
        assert!(needs_marks(
            &json!({"operation": "perspective", "parameters": {"corners": []}})
        ));
        assert!(needs_marks(&json!({"operation": "heal", "parameters": {}})));
        assert!(needs_marks(&json!({"operation": "control_points"})));
        assert!(!needs_marks(&json!({"operation": "perspective",
            "parameters": {"corners": [[0, 0], [7, 0], [7, 7], [0, 7]]}})));
        assert!(!needs_marks(&json!({"operation": "invert"})));
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(8, 8, [10, 20, 30]),
            None,
        ));
        let mut model = scripted(vec![call("apply", json!({"operation": "perspective"}))]);
        let mut steps = Vec::new();
        let mut history = Vec::new();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        run_with(
            &mut model,
            &mut history,
            "flatten the page",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
            false,
            Some(&Green),
        )
        .unwrap();
        assert!(
            steps
                .iter()
                .any(|s| matches!(s, Step::Calling(n, _) if n == "show_panel")),
            "{steps:?}"
        );
        // Not refused for the missing corners (this server has no window
        // to open the panel in; the app's does).
        assert!(
            !steps
                .iter()
                .any(|s| matches!(s, Step::Result(_, t, true) if t.starts_with("corners"))),
            "{steps:?}"
        );
    }

    #[test]
    fn it_stops_when_asked_and_after_too_many_steps() {
        let mut session = crate::engine::Session::default();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let mut model = scripted(
            (0..40)
                .map(|i| call("list_images", json!({"again": i})))
                .collect(),
        );
        let e = run(
            &mut model,
            &mut Vec::new(),
            "loop",
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert!(e.contains("Stopped after"));
        assert!(e.contains("already did stays"), "{e}");
        let e = run(
            &mut model,
            &mut Vec::new(),
            "loop",
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(true),
        )
        .unwrap_err();
        assert_eq!(e, "Stopped.");
    }

    /// AS-38: a model that asks for the same thing over and over is
    /// stopped after a few tries, with a message that says so.
    #[test]
    fn a_model_that_repeats_itself_is_stopped() {
        let mut session = crate::engine::Session::default();
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let mut model = scripted((0..40).map(|_| call("list_images", json!({}))).collect());
        let mut steps = Vec::new();
        let e = run(
            &mut model,
            &mut Vec::new(),
            "loop",
            &mut mcp,
            &mut |s| steps.push(s),
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert_eq!(e, REPEATING);
        assert!(
            steps.len() < 20,
            "stopped early, not at the step limit: {}",
            steps.len()
        );
    }

    /// AS-38: trying one variation of select after another, nothing
    /// applied, ends the run with the plain message, not at the step limit.
    #[test]
    fn a_model_that_keeps_varying_one_tool_is_stopped() {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(40, 30, [10, 20, 30]),
            None,
        ));
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let mut model = scripted(
            (0..40)
                .map(|i| {
                    call(
                        "select",
                        json!({"shape": "rectangle", "x": i % 20, "y": 0, "width": 5, "height": 5}),
                    )
                })
                .collect(),
        );
        let e = run(
            &mut model,
            &mut Vec::new(),
            "blur the background",
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert_eq!(e, REPEATING);
    }

    #[test]
    fn a_key_stays_with_its_own_provider() {
        let mut m = ModelSettings::default();
        m.switch("anthropic");
        m.key = "ant-key".into();
        m.model = "claude-x".into();
        m.switch("openai");
        assert_eq!(m.key, "", "another provider starts without the key");
        assert_eq!(m.model, "gpt-5.4-mini");
        m.key = "oa-key".into();
        m.switch("deepseek");
        assert_eq!((m.key.as_str(), m.model.as_str()), ("", "deepseek-chat"));
        m.switch("anthropic");
        assert_eq!((m.key.as_str(), m.model.as_str()), ("ant-key", "claude-x"));
        m.switch("openai");
        assert_eq!(m.key, "oa-key");
        // Providers without a key do not take the key along.
        m.switch("ollama");
        assert!(m.key.is_empty());
        assert!(!ModelSettings::is_hosted("ollama") && ModelSettings::is_hosted("custom"));
    }

    /// UX-85: the assistant says where it runs before any engine
    /// name.
    #[test]
    fn where_the_assistant_runs_is_said_plainly() {
        for p in ["auto", "local", "ollama", presets::LOCAL] {
            assert!(
                where_it_runs(p, false).starts_with("Runs on this computer"),
                "{p}"
            );
        }
        let d = where_it_runs("deepseek", true);
        assert!(
            d.starts_with("Uses DeepSeek with your key") && d.contains("go to them"),
            "{d}"
        );
        // UX-263: without a key it does not say it uses one.
        let d = where_it_runs("anthropic", false);
        assert!(
            d.starts_with("Paste an Anthropic (Claude) key below"),
            "{d}"
        );
        assert!(d.contains("nothing is sent until then"), "{d}");
        for p in ["auto", "deepseek", "custom"] {
            assert!(!where_it_runs(p, true).contains("Ollama"));
        }
    }

    /// AS-148: the browser points someone with no key at the desktop app's
    /// built-in model, and stops once there is a key or a local server.
    #[test]
    fn the_browser_tells_someone_with_no_key_about_the_desktop_app() {
        for p in ["anthropic", "openai", "google", "deepseek"] {
            assert!(no_key_in_browser(p, false), "{p}");
            assert!(!no_key_in_browser(p, true), "{p}");
        }
        for p in ["ollama", presets::LOCAL, "custom"] {
            assert!(!no_key_in_browser(p, false), "{p}");
        }
        assert!(NO_KEY_IN_BROWSER.contains("desktop app"));
        assert!(NO_KEY_IN_BROWSER.contains("built-in assistant"));
    }

    /// UX-87: Guide me says when it is on, and what it does.
    #[test]
    fn guide_me_says_when_it_is_on() {
        assert_eq!(guide_label(true), "Guide me: on");
        assert_eq!(guide_label(false), "Guide me");
        assert!(GUIDE_TIP.contains("Nothing is applied for you"));
        // UX-117: Ask says what it does, and points to Guide me.
        assert!(ASK_TIP.contains("Enter") && ASK_TIP.contains("can be undone"));
        assert!(ASK_TIP.contains("Guide me"));
        assert!(GUIDE_HINT.starts_with("Guide me is on"));
    }

    /// AS-31: the picture key is its own, or the chat key of the same
    /// provider; each picture provider keeps its own key.
    #[test]
    fn the_picture_key_falls_back_to_the_chat_key_of_the_same_provider() {
        let mut m = ModelSettings::default();
        assert_eq!(m.picture_key(), "");
        assert!(!m.can_generate());
        m.switch("gemini");
        m.key = " g-key ".into();
        assert_eq!(m.picture_key(), "g-key");
        m.switch("openai");
        assert_eq!(m.picture_key(), "g-key", "the saved Gemini key");
        m.picture_key = "p-key".into();
        assert_eq!(m.picture_key(), "p-key");
        assert!(m.can_generate());
        m.switch_pictures("openai");
        assert_eq!(m.picture_key, "", "another provider starts without the key");
        assert_eq!(m.picture_model, picture::OPENAI_MODEL);
        m.key = "oa-chat".into();
        assert_eq!(m.picture_key(), "oa-chat", "the OpenAI chat key");
        m.switch_pictures("local");
        assert!(m.can_generate(), "a local server needs no key");
        m.switch_pictures("gemini");
        assert_eq!(m.picture_key, "p-key", "its own key again");
    }

    /// UX-72: tool calls read as words.
    #[test]
    fn steps_read_as_words() {
        assert_eq!(
            step_words(
                "apply",
                r#"{"operation":"white_balance","parameters":{"method":"manual","temperature":30}}"#
            ),
            "Applying White balance"
        );
        assert_eq!(
            step_words("select", r#"{"cells":["E1"],"shape":"object"}"#),
            "Finding the object"
        );
        assert_eq!(
            step_words("select", r#"{"shape":"rectangle","x":1}"#),
            "Selecting a rectangle"
        );
        assert_eq!(
            step_words("view_image", r#"{"max_size":800,"ruler":true}"#),
            "Looking at the picture"
        );
        assert_eq!(step_words("check", "the result"), "Checking the result");
        assert_eq!(
            step_words("generate", "a red boat"),
            "Generating: a red boat"
        );
        assert_eq!(
            step_words("apply", r#"{"operation":"invert","parame"#),
            "Applying an operation"
        );
        assert_eq!(step_words("split_channels", ""), "Split channels");
        assert!(!step_words("apply", r#"{"operation":"light"}"#).contains('{'));
    }

    #[test]
    fn the_check_looks_at_the_grown_region() {
        let a = check_args(Some(Rect {
            x: 100,
            y: 50,
            w: 40,
            h: 20,
        }));
        assert_eq!(
            [&a["x"], &a["y"], &a["width"], &a["height"]],
            [&json!(80), &json!(34), &json!(80), &json!(52)]
        );
        assert_eq!(a["max_size"], 768);
        assert!(check_args(None).get("x").is_none());
    }

    /// A session with one picture, and the editor's tools on it.
    fn one_picture() -> crate::engine::Session {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            Image::new(60, 40, [120, 110, 100]),
            None,
        ));
        session
    }

    fn said(session: &mut crate::engine::Session, name: &str, args: Value) {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                          "params": {"name": name, "arguments": args}})
        .to_string();
        crate::mcp::handle(session, &body).expect("the editor answers");
    }

    fn warmer() -> Reply {
        call(
            "apply",
            json!({"operation": "white_balance", "parameters": {"method": "manual", "temperature": 30}}),
        )
    }

    fn done(text: &str) -> Reply {
        Reply {
            text: text.into(),
            ..Default::default()
        }
    }

    /// Two requests on `session`, `between` done by hand after the first;
    /// the second request's words as the model got them.
    fn second_request(session: &mut crate::engine::Session, between: &[(&str, Value)]) -> String {
        let mut history = Vec::new();
        let mut model = scripted(vec![warmer(), done("Warmer."), done("Sure.")]);
        for (n, words) in ["make it warmer", "a bit more"].iter().enumerate() {
            if n == 1 {
                for (name, args) in between {
                    said(session, name, args.clone());
                }
            }
            let mut mcp = |body: &str| crate::mcp::handle(session, body);
            run(
                &mut model,
                &mut history,
                words,
                &mut mcp,
                &mut |_| {},
                &AtomicBool::new(false),
            )
            .unwrap();
        }
        history
            .iter()
            .rev()
            .find_map(|t| match t {
                Turn::User(s) if s.starts_with("a bit more") => Some(s.clone()),
                _ => None,
            })
            .expect("the second request")
    }

    /// AS-110: a run keeps on its last reply the History it left.
    #[test]
    fn a_reply_keeps_the_history_it_left() {
        let mut session = one_picture();
        let mut history = Vec::new();
        let mut model = scripted(vec![warmer(), done("Warmer.")]);
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        run(
            &mut model,
            &mut history,
            "make it warmer",
            &mut mcp,
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let seen = left_by_last_reply(&history).expect("kept");
        assert_eq!(seen.steps.len(), 1, "{seen:?}");
        assert!(seen.steps[0].starts_with("White balance"), "{seen:?}");
        // Never sent: the model's messages carry only the words and calls.
        let sent = Value::Array(provider::openai_messages(&history)).to_string();
        assert!(!sent.contains("\"seen\""), "{sent}");
    }

    /// AS-110: steps made by hand since the reply are said with the request.
    #[test]
    fn hand_steps_are_said_with_the_request() {
        let mut session = one_picture();
        let words = second_request(
            &mut session,
            &[(
                "apply",
                json!({"operation": "light", "parameters": {"exposure": 0.3}}),
            )],
        );
        assert!(
            words.contains("[Since your last reply the person did: Light"),
            "{words}"
        );
        // The person's line names their steps only (the state line, AS-118,
        // lists the whole History).
        let hand = words.split("[Since your last reply").nth(1).unwrap_or("");
        assert!(!hand.contains("White balance"), "{words}");
    }

    /// AS-110: and the steps taken back.
    #[test]
    fn an_undone_step_is_said() {
        let mut session = one_picture();
        let words = second_request(&mut session, &[("undo", json!({}))]);
        assert!(
            words.contains("[Since your last reply the person undid: White balance"),
            "{words}"
        );
        let both = hand_note(
            &Seen {
                image: "a".into(),
                steps: vec!["Crop".into(), "Blur".into()],
            },
            &json!({"image": "a", "history": ["Crop", "Light"]}).to_string(),
        );
        assert_eq!(
            both,
            "\n[Since your last reply the person undid: Blur, and did: Light]"
        );
    }

    /// AS-110: nothing when nothing changed, or for another picture; ten
    /// steps at most, the newest.
    #[test]
    fn no_line_when_the_history_is_as_left() {
        let mut session = one_picture();
        assert!(!second_request(&mut session, &[]).contains("Since your last reply"));
        let left = Seen {
            image: "a".into(),
            steps: vec!["Crop".into()],
        };
        assert_eq!(
            hand_note(
                &left,
                &json!({"image": "b", "history": ["Crop", "Light"]}).to_string()
            ),
            ""
        );
        assert_eq!(hand_note(&left, "not json"), "");
        let many: Vec<String> = (1..=12).map(|i| format!("Step {i}")).collect();
        let steps: Vec<String> = std::iter::once("Crop".to_string()).chain(many).collect();
        let now = json!({"image": "a", "history": steps}).to_string();
        let note = hand_note(&left, &now);
        assert!(
            note.contains("Step 3; ") && !note.contains("Step 2;") && note.ends_with("Step 12]"),
            "{note}"
        );
        // A reply that kept nothing (a stopped run) says nothing either.
        let stopped = vec![
            Turn::Assistant(Reply {
                seen: Some(left.clone()),
                ..Default::default()
            }),
            Turn::User("x".into()),
            Turn::Assistant(done("(Stopped)")),
        ];
        assert!(left_by_last_reply(&stopped).is_none());
    }

    /// AS-110: both prompts say what the line means.
    #[test]
    fn the_prompts_say_a_correction_is_about_the_newest_change() {
        for p in [system_prompt(false, Eyes::default()), short::system()] {
            assert!(
                p.contains("[Since your last reply the person did: ...]"),
                "{p}"
            );
        }
    }

    /// AS-133: the notes carry what the editor measured of the picture.
    #[test]
    fn the_notes_carry_the_measurements() {
        let m = measure::measure(&crate::core::Image::new(40, 30, [20, 20, 20]));
        let info = json!({"image": "a", "history": [], "measured": m}).to_string();
        let note = state_note(&info);
        assert!(
            note.contains(
                "[The editor looked at the picture: found too dark (underexposed): light {"
            ),
            "{note}"
        );
        assert!(
            !state_note(&json!({"image": "a", "history": []}).to_string()).contains("Measured")
        );
    }

    /// AS-130: an answer to a polite request that changed nothing is sent
    /// back once; one after a change, or to anything else, is not.
    #[test]
    fn an_answer_to_a_polite_request_that_changed_nothing_is_sent_back() {
        let asked =
            polite::is_polite_request("Подскажите, можно ли сделать фото теплее, пожалуйста?");
        assert!(asked);
        let n = polite_nudge(asked, &[], false).unwrap();
        assert!(n.contains("Make it now"), "{n}");
        assert!(polite_nudge(asked, &["White balance".to_string()], false).is_none());
        assert!(
            polite_nudge(
                polite::is_polite_request("How do I make it warmer?"),
                &[],
                false
            )
            .is_none()
        );
    }

    /// AS-130: a polite folder job that wrote its copies is not sent back
    /// as if nothing was done (the copies change no open picture's history).
    #[test]
    fn a_polite_folder_job_that_wrote_copies_is_not_sent_back() {
        let asked = polite::is_polite_request(
            "/tmp/a の写真を全部 1500 px にして、/tmp/b に保存してください。",
        );
        assert!(asked);
        assert!(polite_nudge(asked, &[], true).is_none());
        assert!(
            polite_nudge(
                polite::is_polite_request("Shrink the photos in /tmp/a into /tmp/b, please."),
                &[],
                true
            )
            .is_none()
        );
    }

    /// AS-114: an answer that claims a change to a part no step of the run
    /// touched is sent back once; one that names the part it did change,
    /// or the whole picture, is not.
    #[test]
    fn a_claim_about_a_part_that_was_not_edited_is_sent_back() {
        let whole = vec!["the whole image".to_string()];
        let light = vec!["Light".to_string()];
        let n = scope_nudge(&light, &whole, "I brightened her clothes.", "").unwrap();
        assert!(
            n.contains("clothes") && n.contains("the whole image"),
            "{n}"
        );
        assert!(scope_nudge(&light, &whole, "Я осветлил одежду.", "").is_some());
        assert!(scope_nudge(&light, &whole, "I brightened the photo.", "").is_none());
        let sel = vec!["the selection (Select clothes, 18.0% of the image)".to_string()];
        let steps = vec!["Select clothes".to_string(), "Light".to_string()];
        assert!(scope_nudge(&steps, &sel, "I brightened her clothes.", "").is_none());
        // The background: the person selected and the selection inverted.
        let bg = vec![
            "Select subject".to_string(),
            "Invert selection".to_string(),
            "Blur".to_string(),
        ];
        assert!(scope_nudge(&bg, &[], "I blurred the background.", "").is_none());
        // A question back, or nothing done: not this check's.
        assert!(scope_nudge(&light, &whole, "Should I brighten the clothes?", "").is_none());
        assert!(scope_nudge(&[], &whole, "I brightened her clothes.", "").is_none());
        // An offer or a condition names a part without claiming it.
        let blur = vec!["Blur".to_string()];
        let offer = "I blurred the whole picture. If you want only the background, tell me.";
        assert!(scope_nudge(&blur, &whole, offer, "").is_none());
        assert!(
            scope_nudge(&blur, &whole, "I blurred the background.", "").is_some(),
            "a claim is still sent back"
        );
        // A part an earlier request worked on, said to be undone.
        let hair = vec![
            "Undo".to_string(),
            "Select hair".to_string(),
            "Vibrance / saturation".to_string(),
        ];
        let sel_hair = vec!["the selection (Select hair, 22.8% of the image)".to_string()];
        let said = "I undid the change on the clothes and softened the hair.";
        assert!(scope_nudge(&hair, &sel_hair, said, "").is_some());
        let before =
            "applied vibrance / saturation to the selection (select clothes, 18.5% of the image)";
        assert!(scope_nudge(&hair, &sel_hair, said, before).is_none());
        assert_eq!(
            applied_to(
                "Applied Light to the selection (Select hair, 12.0% of the image) of \"a\" (now 4 x 4)."
            ),
            Some("the selection (Select hair, 12.0% of the image)".to_string())
        );
        assert_eq!(applied_to("Opened"), None);
    }

    /// AS-117: a selection made to edit inside is left over at the end;
    /// one that is the request's last step, or cleared already, is not.
    #[test]
    fn a_selection_made_to_edit_inside_is_cleared_at_the_end() {
        let r = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(own_selection_left(&r(&["Select clothes", "White balance"])));
        assert!(own_selection_left(&r(&[
            "Select subject",
            "Invert selection",
            "Blur"
        ])));
        assert!(!own_selection_left(&r(&["Select sky"])));
        assert!(!own_selection_left(&r(&["Light"])));
        assert!(!own_selection_left(&r(&[
            "Select hair",
            "Light",
            "Deselect"
        ])));
        assert!(!own_selection_left(&r(&["Select all", "Light"])));
    }
}
