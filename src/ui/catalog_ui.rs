//! Menus and dialogs generated from the operation catalog, for the
//! operations that have no hand-made dialog: one control per declared
//! parameter.

use crate::i18n::{n_, tr, tr_args, tr_ctx, tr_str, tr_str_ctx};
use eframe::egui::{self, RichText};
use serde_json::{Map, Value, json};

use super::tone_ui::{self, Histogram};
use super::widgets;
use crate::core::Rgb;
use crate::engine::catalog::{self, Kind, Operation};

/// Catalog operations the menus already offer as hand-made commands (with their own
/// dialogs and brush support).
const CLASSIC: &[&str] = &[
    "brightness_contrast",
    "auto_levels",
    "equalize",
    "minimum",
    "maximum",
    "outline",
    "clean_background",
    "mosaic",
    "faceted_glass",
    "scatter",
    "deform",
    "fill",
    "fill_fluctuated",
    "flip",
    "resize",
    "rotate",
    "crop",
    "emboss",
    "gradient",
    // UX-180: reached through the Gradient tool (agents call it directly).
    "gradient_line",
    // S-4: reached through the Shape tool (agents call it directly).
    "shape",
];

/// UX-242: operations kept for macros and agents that use them, but not
/// offered in the menus, the search or the filter layers: another does the
/// same (Pure deformation's styles are Reflections' kinds).
const NOT_OFFERED: &[&str] = &["pure_deform"];

/// Offered to people: in the menus, the search and the filter layers.
pub fn offered(op: &Operation) -> bool {
    !NOT_OFFERED.contains(&op.name)
}

/// Not one of the hand-made commands (it has no hand-made dialog).
pub fn is_new(op: &Operation) -> bool {
    !CLASSIC.contains(&op.name)
}

/// The English title of an operation or a classic command, as shown.
pub fn title_shown(title: &str) -> String {
    match catalog::all().find(|o| o.title == title) {
        Some(op) => ui_title(op),
        None => tr_str(title),
    }
}

/// An operation's description as the panel shows it to a person: the
/// agent-oriented text, with each sentence starting in a capital, and a
/// short line instead of the long list of looks (the Look list is right
/// below it).
pub fn for_people(name: &str, description: &str) -> String {
    if let Some(text) = people_text(name) {
        return text.into();
    }
    let mut out = String::with_capacity(description.len());
    let mut start = true;
    for c in description.chars() {
        if start && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            start = false;
        } else {
            // A sentence ends at a stop followed by a space; "e.g." and
            // "i.e." do not end one (UX-51).
            if c.is_whitespace() {
                start = start
                    || (out.ends_with(['.', '!', '?'])
                        && !["e.g.", "E.g.", "i.e.", "I.e."]
                            .iter()
                            .any(|a| out.ends_with(a)));
            } else {
                start = false;
            }
            out.push(c);
        }
    }
    out
}

/// The panel's own words for operations whose agent description carries
/// list formats or parameter names (UX-51).
fn people_text(name: &str) -> Option<&'static str> {
    Some(match name {
        "look" => n_(
            "A one-click style at the strength you choose. The same styles are in the Gallery tab.",
        ),
        "light" => n_(
            "Make the whole picture lighter or darker, and recover very bright or dark areas. Drag Exposure right to brighten. Unlike Brightness / contrast, it works like a camera and keeps highlights and shadows. Exposure is in stops (each stop doubles the light); highlights and shadows lift or recover areas locally without halos; whites and blacks move the end points. All 0 changes nothing.",
        ),
        "brightness_contrast" => n_(
            "Three simple sliders, brightness, contrast and saturation, that change the whole picture evenly. For photos, Light usually looks better: it also recovers bright and dark areas. 0 leaves each unchanged.",
        ),
        "blur" => n_(
            "Softens the picture. Gaussian: a smooth blur of the given radius in pixels. Box: averages each square of the given size. Focus: negative values sharpen, positive values blur.",
        ),
        "reduce_noise" => n_(
            "Removes noise, specks and grain. Edge preserving (the default) averages only similar neighbors: the choice for the grain of a dark or high-ISO photo; its contrast variant adds a contrast boost. Median removes specks, dust and scratches, keeping edges; Specks replaces only isolated odd pixels; Harmonic removes bright specks, keeping dark detail.",
        ),
        "curves" => n_(
            "Remaps tones through a curve: drag points on it to lighten or darken tones (an S shape adds contrast). The smooth curve never overshoots its points. Luminosity changes lightness only, keeping colors.",
        ),
        "remove_object" => n_(
            "Removes what you have selected (a person, a sign, a wire) and fills in what was probably behind it, using a model that runs on this computer. Select the object first (the Object selection tool works well); Expand grows the selection to catch edges and shadows.",
        ),
        "scan_document" => n_(
            "Flattens a photographed page with a model that runs on this computer: the curves and folds of the paper straightened and its perspective undone. The layers are merged into the result; Longest side is how large it is.",
        ),
        "remove_text" => n_(
            "Finds the text in the picture (captions, dates, watermarks, signs) with a model that runs on this computer and fills it in with what was probably behind it. With a selection, only the text inside it goes; Expand grows each line to catch the letters' edges.",
        ),
        "warp" => n_(
            "Bends the selection with a grid: drag on the picture to pull the nearest grid point.",
        ),
        "rubber" => n_(
            "Grabs a point and stretches the selection like rubber so it lands where you drag it.",
        ),
        "custom_deform" => {
            n_("Displaces pixels by a profile you draw, smoothly in between its points.")
        }
        "splash" => n_(
            "Scatters pixels outward from the center in random streaks; Involve sets how many pixels move.",
        ),
        "levels" => n_(
            "Sets the black point, white point and midtone brightness (gamma), then the output range: tones at or below In black become Out black, at or above In white become Out white. Luminosity changes lightness only.",
        ),
        "heal" => n_(
            "Removes blemishes, dust and small distractions: each spot is filled from the best-matching texture nearby, blended seamlessly into its surroundings.",
        ),
        "match_colors" => n_(
            "Gives the picture (or the selection) the color and brightness of another open image: its average and spread of lightness and color.",
        ),
        "lens_blur" => n_(
            "Blurs the background (or foreground) by how far it is from the focus, like a wide-aperture lens, using the depth of the scene seen by an on-device model. Click on the picture to choose the point to keep sharp (none: the middle). Range: how much depth around it stays sharp. Bokeh: bright points become bright discs.",
        ),
        "color_balance" => n_(
            "Shifts the colors of the shadows, midtones and highlights separately, as in Photoshop: each between cyan and red, magenta and green, yellow and blue. Preserve luminosity keeps each pixel's lightness.",
        ),
        "selective_color" => n_(
            "Changes the cyan, magenta, yellow and black in one color range at a time (reds, yellows, greens, cyans, blues, magentas, whites, neutrals or blacks), as in Photoshop. Relative scales by the ink already there; absolute adds.",
        ),
        "gradient_map" => n_(
            "Replaces each pixel's lightness by a color from a gradient, darkest to lightest; Reverse runs it backwards.",
        ),
        "color_lookup" => n_(
            "Applies a 3D color lookup table: choose one that comes with Pixtorium (Preset), or load a film emulation or a grade from a .cube file. With neither, nothing changes.",
        ),
        "perspective" => n_(
            "Straightens a quadrilateral into a rectangle, for example a document, painting or screen photographed at an angle, given its four corners clockwise from the top left. The result is that region, flat.",
        ),
        _ => return None,
    })
}

/// The hint of a list parameter's text field: the list format in its help
/// ("Spots to heal: [[x, y, radius], …] in pixels" gives
/// `[[x, y, radius], …]`, "Curve points [input, output]" gives
/// `[[input, output], …]`) (UX-51).
pub fn list_hint(help: &str, arity: usize) -> String {
    if let Some(i) = help.find('[') {
        let mut depth = 0;
        for (j, c) in help[i..].char_indices() {
            match c {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                let found = &help[i..=i + j];
                return if found.starts_with("[[") {
                    found.into()
                } else {
                    format!("[{found}, …]")
                };
            }
        }
    }
    if arity == 4 {
        "[[x, y, dx, dy], …]".into()
    } else {
        "[[x, y], …]".into()
    }
}

/// An operation's description for people: its names for agents
/// (`golden_hour`, `from_x`) read as words (UX-6).
pub fn plain(text: &str) -> String {
    let cs: Vec<char> = text.chars().collect();
    cs.iter()
        .enumerate()
        .map(|(i, &c)| {
            let word =
                |c: Option<&char>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
            if c == '_' && i > 0 && word(cs.get(i - 1)) && word(cs.get(i + 1)) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Can the brush paint with `op` (B-3, OM-14): a pixel operation needing no
/// other image and no spot or point to work at (the model operations that
/// work on the picture as a whole or around a pixel can: they are made
/// once, or where the brush goes).
pub fn paints(op: &Operation) -> bool {
    op.reach == crate::engine::catalog::Reach::Pixels
        && catalog::here(op)
        && !op
            .params
            .iter()
            .any(|p| matches!(p.kind, crate::engine::catalog::Kind::Image))
        && !matches!(
            op.name,
            "remove_object"
                | "remove_text"
                | "lens_blur"
                | "heal"
                | "red_eye"
                | "control_points"
                | "path_blur"
        )
}

/// The generated part of a menu: operations of `groups` that are not
/// hand-made commands.
pub fn ops_in(groups: &[&str]) -> Vec<&'static Operation> {
    catalog::all()
        .filter(|o| {
            groups.contains(&o.group)
                && !CLASSIC.contains(&o.name)
                && catalog::here(o)
                && offered(o)
        })
        .collect()
}

/// [`ops_in`] for a menu: the browser lists the operations it only teases
/// too (UX-327), marked.
pub fn menu_ops_in(groups: &[&str]) -> Vec<&'static Operation> {
    catalog::all()
        .filter(|o| {
            groups.contains(&o.group)
                && !CLASSIC.contains(&o.name)
                && (catalog::here(o) || catalog::teaser(o))
                && offered(o)
        })
        .collect()
}

/// Where a menu's generated operations go (UX-10): `(first, then)`, in this
/// order; the hand-made commands sit between the two. Operations not listed
/// follow the rest.
fn menu_order(menu: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match menu {
        "Adjust" => (
            &[
                "auto_enhance",
                "light",
                "white_balance",
                "vibrance",
                "black_and_white",
                "look",
            ],
            &[
                "levels",
                "curves",
                "clarity",
                "dehaze",
                "hue_saturation",
                "color_balance",
                "color_mixer",
                "selective_color",
                "channel_mixer",
                "match_colors",
                "color_grade",
                "gradient_map",
                "dodge_burn",
                "vignette",
                "colorize",
                "threshold",
                "color_lookup",
                "invert",
            ],
        ),
        "Filters" => (
            &[
                "blur",
                "unsharp_mask",
                "reduce_noise",
                "reduce_color_noise",
                "denoise",
                "colorize_ai",
            ],
            &[],
        ),
        _ => (&[], &[]),
    }
}

/// `ops` split for `menu`: the ones to show before the hand-made commands,
/// and the ones after.
pub fn split_for_menu(
    menu: &str,
    ops: Vec<&'static Operation>,
) -> (Vec<&'static Operation>, Vec<&'static Operation>) {
    let (first, then) = menu_order(menu);
    let pick = |names: &[&str]| -> Vec<&'static Operation> {
        names
            .iter()
            .filter_map(|n| ops.iter().find(|o| o.name == *n).copied())
            .collect()
    };
    let (a, mut b) = (pick(first), pick(then));
    for o in &ops {
        if !first.contains(&o.name) && !then.contains(&o.name) {
            b.push(*o);
        }
    }
    (a, b)
}

/// UX-315: an operation whose effects are the items of the submenu it is
/// the head of (Effects › Texture › Cracks; Filters › Blur › Gaussian), not a
/// submenu of its own inside it.
pub fn inline_variants(op: &Operation) -> bool {
    matches!(op.name, "texture" | "blur")
}

/// UX-230: operations shown inside another's submenu, after its own
/// items: (parent, child). Posterize is a flat-color look.
pub const INSIDE: &[(&str, &str)] = &[("flat_color", "posterize")];

/// The operation whose submenu holds `name`'s entry (UX-230).
pub fn parent_of(name: &str) -> Option<&'static Operation> {
    INSIDE
        .iter()
        .find(|(_, c)| *c == name)
        .and_then(|(p, _)| catalog::find(p))
}

/// UX-243: operations shown together in a submenu of this name; inside it
/// each is named by its title after "NAME: " ("Running paint: drips" is
/// "Drips").
pub const SUBMENUS: &[(&str, &[&str])] = &[(
    crate::i18n::n_("Running paint"),
    &["gravity", "wind", "wash_out"],
)];

/// The submenu `name` is shown in, if any (UX-243).
fn submenu_of(name: &str) -> Option<(&'static str, &'static [&'static str])> {
    SUBMENUS.iter().find(|(_, m)| m.contains(&name)).copied()
}

/// Menu entries for `ops`; returns the one clicked.
pub fn menu_items(ui: &mut egui::Ui, ops: &[&'static Operation]) -> Option<&'static Operation> {
    let mut chosen = None;
    for op in ops {
        // UX-230: drawn in its parent's submenu instead.
        if parent_of(op.name).is_some_and(|p| ops.iter().any(|o| o.name == p.name)) {
            continue;
        }
        // UX-243: together in their submenu, where the first of them is.
        if let Some((group, members)) = submenu_of(op.name) {
            if ops
                .iter()
                .find(|o| members.contains(&o.name))
                .map(|o| o.name)
                != Some(op.name)
            {
                continue;
            }
            ui.menu_button(crate::i18n::tr(group), |ui| {
                for o in ops.iter().filter(|o| members.contains(&o.name)) {
                    let title = ui_title(o);
                    let short = title
                        .strip_prefix(&format!("{}: ", tr(group)))
                        .unwrap_or(&title);
                    let mut c = short.chars();
                    let short: String = c
                        .next()
                        .map(|f| f.to_uppercase().chain(c).collect())
                        .unwrap_or_default();
                    let text = if o.params.is_empty() {
                        short
                    } else {
                        format!("{short}…")
                    };
                    if ui.button(text).on_hover_text(ui_description(o)).clicked() {
                        chosen = Some(*o);
                        ui.close();
                    }
                }
            });
            continue;
        }
        // UX-211: one item per effect; straight in the menu when the
        // menu is the operation's own (Effects › Texture › Cracks).
        if let Some((_, options)) = catalog::variants(op) {
            let mut items = |ui: &mut egui::Ui| {
                for o in options.iter().filter(|o| catalog::listed(op, o)) {
                    if ui
                        .button(format!("{}…", ui_choice(o)))
                        .on_hover_text(ui_description(op))
                        .clicked()
                    {
                        pick_variant(ui.ctx(), op, o);
                        chosen = Some(*op);
                        ui.close();
                    }
                }
                let inside: Vec<&'static Operation> = INSIDE
                    .iter()
                    .filter(|(p, _)| *p == op.name)
                    .filter_map(|(_, c)| catalog::find(c))
                    .filter(|c| catalog::here(c))
                    .collect();
                if !inside.is_empty() {
                    ui.separator();
                    chosen = chosen.or(menu_items(ui, &inside));
                }
            };
            if inline_variants(op) {
                items(ui);
            } else {
                ui.menu_button(ui_title(op), items);
            }
            continue;
        }
        let label = if op.params.is_empty() {
            ui_title(op)
        } else {
            format!("{}…", ui_title(op))
        };
        // UX-327: what only the desktop app does is listed, dimmed, with
        // "Desktop" where a shortcut would be; choosing it says what it is.
        let clicked = if catalog::teaser(op) {
            ui.add(
                egui::Button::new(egui::RichText::new(label).weak())
                    .shortcut_text(egui::RichText::new(tr("Desktop")).weak()),
            )
            .on_hover_text(tr_args(
                "Desktop app only: {what}",
                &[("what", &first_sentence(&ui_description(op)))],
            ))
            .clicked()
        } else {
            ui.button(label).on_hover_text(ui_description(op)).clicked()
        };
        if clicked {
            chosen = Some(*op);
            ui.close();
        }
    }
    chosen
}

/// The first sentence of `text` (up to the first full stop followed by a
/// space), for a line that has room for one.
pub fn first_sentence(text: &str) -> String {
    match text.find(". ") {
        Some(i) => text[..=i].to_string(),
        None => text.to_string(),
    }
}

/// The parameters as stored: every declared parameter with its default
/// (image and point parameters only once set).
pub fn defaults(op: &Operation) -> Map<String, Value> {
    let mut m = Map::new();
    for p in op.params {
        let v = match p.kind {
            Kind::Int { default, .. } => json!(default),
            Kind::Float { default, .. } => json!(default),
            Kind::Color { default } => json!(catalog::to_hex(default)),
            Kind::Choice { default, .. } => json!(default),
            Kind::Bool { default } => json!(default),
            Kind::Image | Kind::Points { .. } => continue,
        };
        m.insert(p.name.into(), v);
    }
    m
}

/// UX-211: the effect chosen in a menu, for the panel that opens next.
pub fn pick_variant(ctx: &egui::Context, op: &Operation, option: &'static str) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("menu-variant"), (op.name, option)));
}

/// UX-211: the effect picked for `op`, if one was (taken once).
pub fn take_variant(ctx: &egui::Context, op: &Operation) -> Option<&'static str> {
    let v = ctx
        .data_mut(|d| d.remove_temp::<(&'static str, &'static str)>(egui::Id::new("menu-variant")));
    v.filter(|(name, _)| *name == op.name).map(|(_, o)| o)
}

/// UX-211: the panel's title: the operation, and the effect when it has
/// several ("Texture: Cracks").
pub fn titled(op: &Operation, p: &Map<String, Value>) -> String {
    match catalog::variants(op) {
        Some((name, _)) => match p.get(name).and_then(Value::as_str) {
            Some(v) => format!("{}: {}", ui_title(op), ui_choice(v)),
            None => ui_title(op),
        },
        None => ui_title(op),
    }
}

pub fn label(name: &str) -> String {
    // A name.
    if name == "van_gogh" {
        return "Van Gogh".into();
    }
    if name == "cezanne" {
        return "Cézanne".into();
    }
    // Names the id spells badly or without a space.
    match name {
        "ceramc" => return "Ceramic".into(),
        "leaves1" => return "Leaves 1".into(),
        "leaves3" => return "Leaves 3".into(),
        "trees1" => return "Trees 1".into(),
        "trees3" => return "Trees 3".into(),
        "y2k_flash" => return "Y2K flash".into(),
        "cga" => return "CGA".into(),
        "game_boy" => return "Game Boy".into(),
        "floyd_steinberg" => return "Floyd-Steinberg".into(),
        "rgb_8" => return "8 colors".into(),
        "3d" => return "3D".into(),
        "hand_drawn" => return "Hand-drawn".into(),
        _ => {}
    }
    // Color models are acronyms.
    if matches!(name, "rgb" | "hsv" | "cmy" | "cmyk") {
        return name.to_ascii_uppercase();
    }
    let mut s = name.replace('_', " ");
    if let Some(f) = s.get_mut(0..1) {
        f.make_ascii_uppercase();
    }
    s
}

/// An operation's title as the interface shows it (LC-1). The catalog's own
/// text stays English for agents (LC-2).
pub fn ui_title(op: &Operation) -> String {
    tr_str_ctx("operation", op.title)
}

/// An operation's description as the panel shows it, in the person's
/// language.
pub fn ui_description(op: &Operation) -> String {
    tr_str(&for_people(op.name, op.description))
}

/// A parameter's label as the panel shows it.
pub fn ui_label(name: &str) -> String {
    tr_str_ctx("parameter", &label(name))
}

/// A parameter's label in operation `op`: the points of Red eye are eyes
/// (UX-332), though the parameter is named `spots` for agents, as in Heal.
fn ui_param_label(op: &str, name: &str) -> String {
    if op == "red_eye" && name == "spots" {
        return tr_ctx("parameter", "Eyes").to_string();
    }
    if op == "control_points" && name == "spots" {
        return tr_ctx("parameter", "Points").to_string();
    }
    ui_label(name)
}

/// A parameter's explanation, shown when pointing at its label.
pub fn ui_help(par: &catalog::Param) -> String {
    tr_str_ctx("parameter help", par.help)
}

/// A choice's label (an effect, a method, a direction).
pub fn ui_choice(option: &str) -> String {
    tr_str_ctx("choice", &label(option))
}

/// What a History step says, as shown: the operation's title and the
/// settings after it translated, the stored words staying English (LC-2).
/// A step is "Title", "Title (name value, name value)" (see
/// [`catalog::history_text`]) or "Title: Effect" ("Look: Matte"); any other
/// text is shown as it is unless it is a message of its own.
pub fn history_shown(step: &str) -> String {
    use crate::i18n::{Lang, current, shown};
    if current() == Lang::En {
        return step.to_string();
    }
    let whole = shown(step);
    if whole != step || current() == Lang::Pseudo {
        return whole;
    }
    history_with(step, &|ctx, s| {
        if ctx.is_empty() {
            tr_str(s)
        } else {
            tr_str_ctx(ctx, s)
        }
    })
}

/// [`history_shown`] with `t(context, text)` as the translation.
fn history_with(step: &str, t: &dyn Fn(&str, &str) -> String) -> String {
    if let Some(op) = catalog::all().find(|o| o.title == step) {
        return t("operation", op.title);
    }
    if let Some((head, rest)) = step.split_once(" (")
        && let Some(settings) = rest.strip_suffix(')')
        && let Some(op) = catalog::all().find(|o| o.title == head)
    {
        let parts: Vec<String> = settings
            .split(", ")
            .map(|p| setting_with(op, p, t))
            .collect();
        return format!("{} ({})", t("operation", op.title), parts.join(", "));
    }
    if let Some((head, tail)) = step.split_once(": ") {
        let head_shown = match catalog::all().find(|o| o.title == head) {
            Some(op) => t("operation", op.title),
            None => t("", head),
        };
        // What follows: a look, an operation (an adjustment layer), or
        // text kept as typed (a prompt).
        let value = if let Some(l) = crate::engine::looks::LOOKS.iter().find(|l| l.title == tail) {
            t("look", l.title)
        } else if let Some(op) = catalog::all().find(|o| o.title == tail) {
            t("operation", op.title)
        } else {
            tail.to_string()
        };
        return format!("{head_shown}: {value}");
    }
    step.to_string()
}

/// One setting of a History step, "contrast 10" or "kind horizontal wave",
/// whose parameter is one of `op`'s.
fn setting_with(op: &Operation, setting: &str, t: &dyn Fn(&str, &str) -> String) -> String {
    for par in op.params {
        let name = par.name.replace('_', " ");
        let Some(value) = setting.strip_prefix(&format!("{name} ")) else {
            continue;
        };
        let value: String = match (value, par.kind) {
            ("on" | "off", _) => t("", value),
            (v, Kind::Choice { options, .. }) => options
                .iter()
                .find(|o| o.replace('_', " ") == v)
                .map_or_else(|| v.to_string(), |o| t("choice", &label(o)).to_lowercase()),
            (v, _) => v.to_string(),
        };
        return format!(
            "{} {value}",
            t("parameter", &label(par.name)).to_lowercase()
        );
    }
    setting.to_string()
}

/// UX-195: an image the operation needs (another open picture) is not
/// chosen yet: there is nothing to preview, and Apply waits.
pub fn missing_image(op: &Operation, p: &Map<String, Value>) -> bool {
    op.params.iter().any(|par| {
        matches!(par.kind, Kind::Image)
            && !catalog::optional_image(par)
            && catalog::used(op, p, par)
            && !p.get(par.name).is_some_and(Value::is_string)
    })
}

/// UX-363: one row for each control point: its own brightness, contrast,
/// color richness and structure, and a button that takes the point off.
fn control_point_rows(ui: &mut egui::Ui, p: &mut Map<String, Value>) {
    let n = p.get("spots").and_then(Value::as_array).map_or(0, Vec::len);
    let mut adjust: Vec<Value> = p
        .get("adjustments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut take_off = None;
    for i in 0..n {
        ui.horizontal(|ui| {
            let name = tr_args("Point {n}", &[("n", &(i + 1))]);
            ui.label(RichText::new(name.clone()).weak());
            for (k, key) in ["brightness", "contrast", "saturation", "structure"]
                .into_iter()
                .enumerate()
            {
                let mut v = adjust[i].get(k).and_then(Value::as_i64).unwrap_or(0);
                let label = format!("{name}: {}", ui_label(key));
                let r = ui
                    .add(egui::DragValue::new(&mut v).range(-100..=100))
                    .on_hover_text(ui_label(key));
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::DragValue, true, &label)
                });
                if r.changed() {
                    adjust[i][k] = json!(v);
                }
            }
            let off = tr_args("Take point {n} off", &[("n", &(i + 1))]);
            let r = ui
                .small_button(egui_phosphor::regular::X)
                .on_hover_text(&off);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &off));
            if r.clicked() {
                take_off = Some(i);
            }
        });
    }
    if let Some(i) = take_off {
        if let Some(Value::Array(a)) = p.get_mut("spots") {
            a.remove(i);
        }
        adjust.remove(i);
    }
    p.insert("adjustments".into(), Value::Array(adjust));
}

/// The picture's size, set by the panel before drawing (for Resize).
pub fn set_image_size(ui: &egui::Ui, size: (usize, usize)) {
    ui.data_mut(|d| d.insert_temp(egui::Id::new("image_size"), size));
}

/// Resize image as people expect it: the current size to start, and
/// Keep proportions (UX-52).
fn resize_ui(ui: &mut egui::Ui, p: &mut Map<String, Value>) {
    let (w0, h0) = ui
        .data(|d| d.get_temp::<(usize, usize)>(egui::Id::new("image_size")))
        .unwrap_or((640, 480));
    let get = |k: &str| p.get(k).and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let (mut w, mut h) = (get("width"), get("height"));
    if w == 0 && h == 0 {
        (w, h) = (w0, h0);
    } else if w == 0 {
        w = ((w0 * h) as f64 / h0.max(1) as f64).round().max(1.0) as usize;
    } else if h == 0 {
        h = ((h0 * w) as f64 / w0.max(1) as f64).round().max(1.0) as usize;
    }
    let keep_id = egui::Id::new("resize_keep");
    let mut keep = ui.data(|d| d.get_temp(keep_id).unwrap_or(true));
    let (mut nw, mut nh) = (w, h);
    egui::Grid::new("resize")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            // UX-131: each box is named by its label.
            let l = ui.label(tr("Width"));
            ui.add(egui::DragValue::new(&mut nw).range(1..=30000).suffix(" px"))
                .labelled_by(l.id);
            ui.end_row();
            let l = ui.label(tr("Height"));
            ui.add(egui::DragValue::new(&mut nh).range(1..=30000).suffix(" px"))
                .labelled_by(l.id);
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut keep, tr("Keep proportions"));
            ui.end_row();
        });
    ui.data_mut(|d| d.insert_temp(keep_id, keep));
    if keep && nw != w {
        nh = ((h0 * nw) as f64 / w0.max(1) as f64).round().max(1.0) as usize;
    } else if keep && nh != h {
        nw = ((w0 * nh) as f64 / h0.max(1) as f64).round().max(1.0) as usize;
    }
    p.insert("width".into(), json!(nw));
    p.insert("height".into(), json!(nh));
}

/// Other open images an image parameter can name: (id, title).
pub type ImageChoices = Vec<(String, String)>;

/// The dialog body. Returns whether the parameters can run (required
/// images chosen, point lists parse).
pub fn dialog_ui(
    ui: &mut egui::Ui,
    op: &Operation,
    p: &mut Map<String, Value>,
    images: &ImageChoices,
    hist: Option<&Histogram>,
) -> bool {
    let mut ok = true;
    let channel = p
        .get("channel")
        .and_then(Value::as_str)
        .unwrap_or("rgb")
        .to_string();
    // Curves and Levels are edited on the histogram.
    let visual = match op.name {
        "curves" => {
            let mut pts: Vec<[f64; 2]> = p
                .get("points")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|q| Some([q.get(0)?.as_f64()?, q.get(1)?.as_f64()?]))
                        .collect()
                })
                .unwrap_or_default();
            let smooth = p.get("smooth").and_then(Value::as_bool).unwrap_or(true);
            if tone_ui::curve_editor(ui, &mut pts, hist, &channel, smooth)
                || !p.contains_key("points")
            {
                pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
                p.insert("points".into(), json!(pts));
            }
            &["points"][..]
        }
        "levels" => {
            let mut b = p.get("in_black").and_then(Value::as_i64).unwrap_or(0);
            let mut w = p.get("in_white").and_then(Value::as_i64).unwrap_or(255);
            let mut g = p.get("gamma").and_then(Value::as_f64).unwrap_or(1.0);
            let auto = ui
                .button(tr("Auto"))
                .on_hover_text(tr(
                    "Black and white points at the darkest and brightest values",
                ))
                .clicked();
            let mut moved = tone_ui::levels_editor(ui, hist, &channel, &mut b, &mut w, &mut g);
            if auto && let Some((lo, hi)) = hist.and_then(|h| tone_ui::auto_points(h, &channel)) {
                (b, w) = (lo, hi);
                moved = true;
            }
            if moved {
                p.insert("in_black".into(), json!(b));
                p.insert("in_white".into(), json!(w));
                p.insert("gamma".into(), json!(g));
            }
            &[][..]
        }
        // Lists get their own controls (UX-53).
        "selective_color" => {
            super::list_ui::selective_color(ui, p);
            &["ranges"][..]
        }
        "gradient_map" => {
            super::list_ui::gradient_map(ui, p);
            &["stops"][..]
        }
        "resize" => {
            resize_ui(ui, p);
            &["width", "height"][..]
        }
        // Loaded from a .cube file (the panel's Load button).
        "color_lookup" => &["size", "table"][..],
        _ => &[][..],
    };
    if !visual.is_empty() || op.name == "levels" {
        ui.add_space(6.0);
    }
    egui::Grid::new(("catalog", op.name))
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            for par in op.params {
                // UX-77: only what the chosen method uses; UX-211: the
                // effect itself was chosen in the menu.
                if visual.contains(&par.name)
                    || !catalog::used(op, p, par)
                    || catalog::variants(op).is_some_and(|(v, _)| v == par.name)
                    // UX-425: Perspective's corners are dragged on the
                    // picture; an agent still passes the list.
                    || (op.name == "perspective" && par.name == "corners")
                {
                    continue;
                }
                let name_label = ui
                    .label(ui_param_label(op.name, par.name))
                    .on_hover_text(ui_help(par));
                // UX-131: the control is named for a screen reader and for the
                // driver by its label (the visible label beside it is a
                // separate node).
                let _ = &name_label;
                let pname = ui_param_label(op.name, par.name);
                let v = p.get(par.name).cloned();
                match par.kind {
                    Kind::Int { min, max, .. } => {
                        let mut x = v.and_then(|v| v.as_i64()).unwrap_or(min);
                        let changed = if max - min > 2000 {
                            let r = ui.add(egui::DragValue::new(&mut x).range(min..=max));
                            r.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::DragValue, true, &pname)
                            });
                            r.changed()
                        } else {
                            let mut slider = egui::Slider::new(&mut x, min..=max);
                            if zero_is_auto(par) {
                                // UX-275: zero reads as the word, not as "none".
                                slider = slider
                                    .custom_formatter(|n, _| {
                                        if n == 0.0 {
                                            tr("Auto").to_string()
                                        } else {
                                            format!("{n}")
                                        }
                                    })
                                    .custom_parser(|t| {
                                        let t = t.trim();
                                        if t.eq_ignore_ascii_case("auto") || t == tr("Auto") {
                                            Some(0.0)
                                        } else {
                                            t.parse().ok()
                                        }
                                    });
                            }
                            let r = ui.add(slider);
                            r.widget_info(|| egui::WidgetInfo::slider(true, x as f64, &pname));
                            r.changed()
                        };
                        if changed || !p.contains_key(par.name) {
                            p.insert(par.name.into(), json!(x));
                        }
                    }
                    Kind::Float { min, max, .. } => {
                        let mut x = v.and_then(|v| v.as_f64()).unwrap_or(min);
                        let r = ui.add(egui::Slider::new(&mut x, min..=max).fixed_decimals(1));
                        r.widget_info(|| egui::WidgetInfo::slider(true, x, &pname));
                        if r.changed() {
                            p.insert(par.name.into(), json!(x));
                        }
                    }
                    Kind::Color { default } => {
                        let mut c: Rgb = v
                            .and_then(|v| v.as_str().and_then(catalog::parse_color))
                            .unwrap_or(default);
                        if widgets::swatch(ui, &mut c, 22.0, false).changed() {
                            p.insert(par.name.into(), json!(catalog::to_hex(c)));
                        }
                    }
                    Kind::Choice { options, default } => {
                        let cur = v
                            .and_then(|v| v.as_str().map(String::from))
                            .unwrap_or(default.into());
                        let mut pick = cur.clone();
                        let combo = egui::ComboBox::from_id_salt((op.name, par.name))
                            .selected_text(ui_choice(&cur))
                            .show_ui(ui, |ui| {
                                for o in options {
                                    ui.selectable_value(&mut pick, o.to_string(), ui_choice(o));
                                }
                            });
                        combo.response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, &pname)
                        });
                        if pick != cur {
                            p.insert(par.name.into(), json!(pick));
                        }
                    }
                    Kind::Bool { default } => {
                        let mut b = v.and_then(|v| v.as_bool()).unwrap_or(default);
                        let r = ui.checkbox(&mut b, "");
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, b, &pname)
                        });
                        if r.changed() {
                            p.insert(par.name.into(), json!(b));
                        }
                    }
                    Kind::Image => {
                        let cur = v.and_then(|v| v.as_str().map(String::from));
                        let shown = cur
                            .as_ref()
                            .and_then(|id| images.iter().find(|(i, _)| i == id))
                            .map_or(
                                (if catalog::optional_image(par) {
                                    tr("None")
                                } else {
                                    tr("Choose an open image…")
                                })
                                .to_string(),
                                |(_, t)| t.clone(),
                            );
                        let mut pick = cur.clone();
                        ui.add_enabled_ui(!images.is_empty(), |ui| {
                            let combo = egui::ComboBox::from_id_salt((op.name, par.name))
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    if catalog::optional_image(par) {
                                        ui.selectable_value(&mut pick, None, tr("None"));
                                    }
                                    for (id, title) in images {
                                        ui.selectable_value(&mut pick, Some(id.clone()), title);
                                    }
                                });
                            // UX-132: named by its parameter, as the others.
                            combo.response.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, &pname)
                            });
                        });
                        if images.is_empty() {
                            ui.end_row();
                            ui.label("");
                            ui.label(RichText::new(tr("Open another image first")).weak());
                        }
                        match pick {
                            Some(id) => {
                                p.insert(par.name.into(), json!(id));
                            }
                            None if catalog::optional_image(par) => {
                                p.remove(par.name);
                            }
                            None => ok = false,
                        }
                    }
                    // UX-330: Heal spots is painted on the picture; the panel
                    // says how many spots it has (an agent still passes the
                    // list).
                    Kind::Points { .. } if op.name == "heal" => {
                        let now = v.clone().unwrap_or(json!([]));
                        let n = now.as_array().map_or(0, Vec::len);
                        ui.label(RichText::new(tr_args("{n} spots marked", &[("n", &n)])).weak());
                        p.insert(par.name.into(), now);
                    }
                    // UX-332: Red eye is clicked on the picture the same way;
                    // none marked means it looks for the pupils itself.
                    // UX-363: the control points' own settings are listed under
                    // the points, in the same rows.
                    Kind::Points { .. }
                        if op.name == "control_points" && par.name == "adjustments" => {}
                    Kind::Points { .. } if op.name == "control_points" => {
                        let now = v.clone().unwrap_or(json!([]));
                        let n = now.as_array().map_or(0, Vec::len);
                        let said = if n == 0 {
                            tr("Click on the picture to place a point").into()
                        } else {
                            tr_args("Points placed: {n}", &[("n", &n)])
                        };
                        ui.vertical(|ui| {
                            ui.label(RichText::new(said).weak());
                            p.insert(par.name.into(), now);
                            super::drags::keep_adjustments_in_step(p);
                            control_point_rows(ui, p);
                        });
                    }
                    Kind::Points { .. } if op.name == "red_eye" => {
                        let now = v.clone().unwrap_or(json!([]));
                        let n = now.as_array().map_or(0, Vec::len);
                        let said = if n == 0 {
                            tr("No eyes marked: it looks for red pupils itself").into()
                        } else {
                            tr_args("Eyes marked: {n}", &[("n", &n)])
                        };
                        ui.label(RichText::new(said).weak());
                        p.insert(par.name.into(), now);
                    }
                    Kind::Points { arity, .. } => {
                        // Edited as text: [[x, y], ...].
                        let id = egui::Id::new(("points", op.name, par.name));
                        // The text being typed, and the value it was for: if
                        // the value changed elsewhere (a drag on the picture,
                        // an agent), the text follows it.
                        let now = v.clone().unwrap_or(json!([]));
                        let mut text: String = ui
                            .data_mut(|d| d.get_temp::<(String, Value)>(id))
                            .filter(|(_, seen)| *seen == now)
                            .map(|(t, _)| t)
                            .unwrap_or_else(|| v.map(|v| v.to_string()).unwrap_or_default());
                        let hint = list_hint(par.help, arity);
                        // UX-132: named by its label beside it.
                        ui.add(
                            egui::TextEdit::singleline(&mut text)
                                .hint_text(hint.as_str())
                                .desired_width(260.0),
                        )
                        .labelled_by(name_label.id);
                        let parsed: Option<Value> = if text.trim().is_empty() {
                            Some(json!([]))
                        } else {
                            serde_json::from_str(&text).ok().filter(|v: &Value| {
                                v.as_array().is_some_and(|a| {
                                    a.iter().all(|pt| {
                                        pt.as_array().is_some_and(|c| {
                                            c.len() == arity && c.iter().all(Value::is_number)
                                        })
                                    })
                                })
                            })
                        };
                        match parsed {
                            Some(v) => {
                                p.insert(par.name.into(), v);
                            }
                            None => {
                                ok = false;
                                ui.end_row();
                                ui.label("");
                                ui.label(
                                    RichText::new(crate::i18n::tr_args(
                                        "Expected {hint}",
                                        &[("hint", &hint)],
                                    ))
                                    .color(egui::Color32::from_rgb(220, 90, 60)),
                                );
                            }
                        }
                        let seen = p.get(par.name).cloned().unwrap_or(json!([]));
                        ui.data_mut(|d| d.insert_temp(id, (text, seen)));
                    }
                }
                ui.end_row();
            }
        });
    ok
}

#[cfg(test)]
mod plain_tests {
    use super::plain;

    #[test]
    fn agent_names_read_as_words() {
        assert_eq!(
            plain("vivid, golden_hour, cool_morning"),
            "vivid, golden hour, cool morning"
        );
        assert_eq!(
            plain("(from_x, from_y) to (to_x, to_y)"),
            "(from x, from y) to (to x, to y)"
        );
        assert_eq!(
            plain("snake_case_words stay readable"),
            "snake case words stay readable"
        );
        // Underscores that are not between lowercase letters stay.
        assert_eq!(plain("_x_ and A_B"), "_x_ and A_B");
    }
}

#[cfg(test)]
mod people_tests {
    use super::for_people;

    #[test]
    fn sentences_start_in_capitals_and_the_look_list_is_short() {
        assert_eq!(
            for_people(
                "grain",
                "Adds grain. roughness runs wide; color too. seed: x"
            ),
            "Adds grain. Roughness runs wide; color too. Seed: x"
        );
        assert_eq!(for_people("x", "3.5 px. next"), "3.5 px. Next");
        assert!(for_people("look", "vivid, golden_hour, ...").len() < 120);
        assert_eq!(
            for_people("x", "To its edges: e.g. sharp face. i.e. not"),
            "To its edges: e.g. sharp face. I.e. not"
        );
    }

    /// UX-51: no panel shows agent syntax.
    #[test]
    fn panels_show_no_agent_syntax() {
        for op in crate::engine::catalog::all() {
            let text = for_people(op.name, op.description);
            for bad in [
                "`",
                "[[",
                " = ",
                "e.G.",
                "0..",
                "N³",
                "select shape",
                "shape object",
            ] {
                assert!(!text.contains(bad), "{}: {bad:?} in {text:?}", op.name);
            }
            assert!(
                !text.split_whitespace().any(|w| {
                    let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
                    w.contains('_')
                }),
                "{}: a parameter name in {text:?}",
                op.name
            );
        }
    }

    /// UX-66: a novice's first sentence comes before the detail.
    #[test]
    fn light_opens_with_a_plain_sentence() {
        let text = for_people("light", "");
        assert!(
            text.starts_with("Make the whole picture lighter or darker"),
            "{text}"
        );
        assert!(text.contains("Drag Exposure right to brighten."), "{text}");
    }

    /// UX-51: a list field's hint is the list's own format.
    #[test]
    fn list_hints_follow_the_parameter() {
        use super::list_hint;
        assert_eq!(
            list_hint("[[position 0..100, red, green, blue], …]", 4),
            "[[position 0..100, red, green, blue], …]"
        );
        assert_eq!(
            list_hint("N³ colors [[red, green, blue], …], 0..1", 3),
            "[[red, green, blue], …]"
        );
        assert_eq!(
            list_hint("Curve points [input, output], 0..255", 2),
            "[[input, output], …]"
        );
        assert_eq!(list_hint("Points", 2), "[[x, y], …]");
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    /// LC-2: a History step is stored in English and shown with its title,
    /// settings and choices translated.
    #[test]
    fn a_history_step_is_shown_in_parts() {
        let t = |ctx: &str, s: &str| format!("<{ctx}:{s}>");
        assert_eq!(history_with("Straighten", &t), "<operation:Straighten>");
        assert_eq!(
            history_with("Match colors (strength 50, brightness off)", &t),
            "<operation:Match colors> (<parameter:strength> 50, <parameter:brightness> <:off>)"
        );
        assert_eq!(
            history_with("Look: Matte", &t),
            "<operation:Look>: <look:Matte>"
        );
        assert_eq!(history_with("Brush stroke", &t), "Brush stroke");
    }
}

#[cfg(test)]
mod extraction_tests {
    use super::*;
    use crate::engine::catalog::Kind;

    /// LC-1, LC-8: every operation text the interface asks to translate
    /// is a message in locales/pixtorium.pot (scripts/i18n_catalog.py
    /// reads the catalog's source for them), so none is left in English
    /// for lack of being listed.
    #[test]
    fn every_catalog_text_is_extracted() {
        let pot: std::collections::HashSet<(Option<String>, String)> =
            crate::i18n::parse_po(include_str!("../../locales/pixtorium.pot"))
                .into_iter()
                .map(|e| (e.ctx, e.id))
                .collect();
        let mut missing = Vec::new();
        let mut want = |ctx: Option<&str>, id: &str| {
            if !pot.contains(&(ctx.map(String::from), id.to_string())) {
                missing.push(format!("{ctx:?} {id:?}"));
            }
        };
        for op in catalog::all() {
            want(Some("operation"), op.title);
            want(None, &for_people(op.name, op.description));
            for par in op.params {
                want(Some("parameter"), &label(par.name));
                want(Some("parameter help"), par.help);
                if let Kind::Choice { options, .. } = par.kind {
                    for o in options {
                        want(Some("choice"), &label(o));
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "{} not extracted:\n{}",
            missing.len(),
            missing.join("\n")
        );
    }
}

/// A whole-number setting whose zero means "taken from the picture's size":
/// its slider shows "Auto" there (UX-275).
fn zero_is_auto(par: &catalog::Param) -> bool {
    matches!(par.kind, Kind::Int { min: 0, .. })
        && par.help.contains("(0: from the picture's size)")
}

#[cfg(test)]
mod auto_tests {
    use super::*;

    #[test]
    fn only_sizes_taken_from_the_picture_read_auto() {
        // UX-275.
        let op = catalog::find("rippled_glass").expect("the effect");
        let size = op.params.iter().find(|p| p.name == "size").unwrap();
        let strength = op.params.iter().find(|p| p.name == "strength").unwrap();
        assert!(zero_is_auto(size));
        assert!(!zero_is_auto(strength));
    }
}
