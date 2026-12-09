//! Settings kept between runs in `pixtorium.ini`, an INI file with
//! sections such as [MODE] and [COLOR].

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

use super::apply::OpParams;
use super::tools::{Brush, Edge, Tool, Tools};

pub const MAX_RECENT: usize = 8;

/// The `MODE` key of the graphics-card choice for the on-device models
/// (OM-19). An Apple-silicon Mac, where it starts on (OM-35), has its own.
const AI_GPU_KEY: &str = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "AICOREML"
} else {
    "AIGPU"
};

/// Per-user settings file: `~/.config/pixtorium/pixtorium.ini` (Linux),
/// `~/Library/Application Support/Pixtorium/pixtorium.ini` (macOS),
/// `%APPDATA%\Pixtorium\pixtorium.ini` (Windows).
#[cfg(not(target_arch = "wasm32"))]
pub fn path() -> Option<PathBuf> {
    PINNED
        .with(|p| p.borrow().clone())
        .unwrap_or_else(path_from_environment)
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static PINNED: std::cell::RefCell<Option<Option<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

/// ST-3: where a run told to use scratch settings keeps its window's own
/// state (position and size), beside the settings file `settings` so it
/// never overwrites the user's.
#[cfg(not(target_arch = "wasm32"))]
pub fn window_state_beside(settings: &std::path::Path) -> PathBuf {
    settings.with_file_name("app.ron")
}

/// Where this run keeps the window's own state: beside `PIXTORIUM_SETTINGS`
/// when it names a file (ST-3), else `None` (eframe's usual place).
#[cfg(not(target_arch = "wasm32"))]
pub fn window_state_path() -> Option<PathBuf> {
    std::env::var_os("PIXTORIUM_SETTINGS")
        .filter(|p| !p.is_empty())
        .map(|p| window_state_beside(std::path::Path::new(&p)))
}

/// Fixes where this thread's editor keeps its settings, as the environment
/// says now: the editor runs on one thread, and tests run several editors
/// side by side, so a later change of `PIXTORIUM_SETTINGS` must not
/// redirect a running editor's saves into another's file.
/// Tests: this thread's settings (and macros, looks) in `p`, never the
/// user's.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub fn pin_for_test(p: PathBuf) {
    PINNED.with(|x| *x.borrow_mut() = Some(Some(p)));
}

#[cfg(not(target_arch = "wasm32"))]
pub fn pin_path() {
    PINNED.with(|p| *p.borrow_mut() = Some(path_from_environment()));
}

#[cfg(not(target_arch = "wasm32"))]
fn path_from_environment() -> Option<PathBuf> {
    // Tests and ad hoc runs point this at a scratch file so they never
    // touch the user's settings.
    if let Some(p) = std::env::var_os("PIXTORIUM_SETTINGS").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let dir = if cfg!(target_os = "windows") {
        env("APPDATA")?.join("Pixtorium")
    } else if cfg!(target_os = "macos") {
        env("HOME")?.join("Library/Application Support/Pixtorium")
    } else {
        env("XDG_CONFIG_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".config")))?
            .join("pixtorium")
    };
    Some(dir.join("pixtorium.ini"))
}

type Ini = BTreeMap<String, BTreeMap<String, String>>;

fn parse(text: &str) -> Ini {
    let mut ini = Ini::new();
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s.trim().to_ascii_uppercase();
        } else if let Some((k, v)) = line.split_once('=') {
            ini.entry(section.clone())
                .or_default()
                .insert(k.trim().to_ascii_uppercase(), v.trim().to_string());
        }
    }
    ini
}

pub struct Loaded {
    pub show_toolbox: bool,
    pub recent: Vec<PathBuf>,
}

/// Apply the saved settings; unknown or malformed values keep the defaults.
pub fn load(tools: &mut Tools, params: &mut OpParams) -> Loaded {
    let mut out = Loaded {
        show_toolbox: true,
        recent: Vec::new(),
    };
    let Some(text) = crate::storage::read(crate::storage::Item::Settings) else {
        return out;
    };
    let ini = parse(&text);
    let get = |s: &str, k: &str| ini.get(s).and_then(|m| m.get(k));
    let num = |s: &str, k: &str| get(s, k).and_then(|v| v.parse::<i64>().ok());
    let byte = |s: &str, k: &str| num(s, k).map(|v| v.clamp(0, 255) as u8);
    let flag = |s: &str, k: &str| num(s, k).map(|v| v != 0);

    // FRAGMENT numbers the tools (1..=7 as `selection::AreaKind`); 0
    // (whole image) has no tool.
    if let Some(v) = num("MODE", "FRAGMENT") {
        tools.tool = match v {
            2 => Tool::Ellipse,
            3 => Tool::Polygon,
            4 => Tool::Text,
            5 => Tool::Lasso,
            6 => Tool::Wand,
            7 => Tool::Brush,
            8 => Tool::Eyedropper,
            9 => Tool::Crop,
            10 => Tool::Heal,
            11 => Tool::Object,
            12 => Tool::Move,
            13 => Tool::Ruler,
            14 => Tool::Gradient,
            16 => Tool::Clone,
            15 => Tool::Shape,
            _ => Tool::Rect,
        };
    }
    if let Some(v) = num("MODE", "EDGE") {
        tools.edge = match v {
            1 => Edge::Low,
            2 => Edge::Medium,
            3 => Edge::High,
            _ => Edge::Sharp,
        };
    }
    if let Some(v) = num("ONBOARDING", "DONE") {
        tools.onboarded = v != 0;
    }
    if let Some(v) = num("ONBOARDING", "SAMPLE") {
        tools.sample_next = v as usize % crate::engine::samples::SAMPLES.len();
    }
    if let Some(v) = num("AGENTS", "ENABLED") {
        tools.agents = v != 0;
    }
    if let Some(v) = num("AGENTS", "PORT").filter(|p| (1024..=65535).contains(p)) {
        tools.agent_port = v as u16;
    }
    // The assistant's model. The key is kept only if one was given.
    if let Some(v) = get("ASSISTANT", "PROVIDER").filter(|v| {
        ["auto", "local", "ollama", "custom", "localhost"].contains(&v.as_str())
            || crate::assistant::presets::preset(v).is_some()
    }) {
        tools.model.provider = v.clone();
    }
    if let Some(v) = get("ASSISTANT", "URL").filter(|v| !v.is_empty()) {
        tools.model.url = v.clone();
    }
    if let Some(v) = get("ASSISTANT", "MODEL").filter(|v| !v.is_empty()) {
        tools.model.model = v.clone();
    }
    if let Some(v) = get("ASSISTANT", "KEY") {
        tools.model.key = v.clone();
    }
    // AS-107: the short prompt.
    if let Some(v) = get("ASSISTANT", "PROMPT") {
        tools.model.short_prompt = v == "short";
    }
    // AS-138: the built-in model chosen.
    if let Some(c) =
        get("ASSISTANT", "BUILTIN").and_then(|v| crate::assistant::BuiltinChoice::from_id(v))
    {
        tools.model.builtin = c;
    }
    // The picture model (docs/requirements/assistant.md, AS-31).
    if let Some(v) = get("PICTURES", "PROVIDER").filter(|v| !v.is_empty()) {
        tools.model.picture_provider = v.clone();
    }
    if let Some(v) = get("PICTURES", "URL").filter(|v| !v.is_empty()) {
        tools.model.picture_url = v.clone();
    }
    if let Some(v) = get("PICTURES", "KEY") {
        tools.model.picture_key = v.clone();
    }
    if let Some(v) = get("PICTURES", "MODEL").filter(|v| !v.is_empty()) {
        tools.model.picture_model = v.clone();
    }
    for (id, _) in crate::assistant::picture::PROVIDERS {
        if let Some(v) = get("PICTURES", &format!("KEY_{}", id.to_ascii_uppercase()))
            && !v.is_empty()
        {
            tools.model.picture_saved.insert(id.to_string(), v.clone());
        }
    }
    // Before providers had their own presets, "openai" meant any
    // OpenAI-compatible server, at the address saved with it.
    if tools.model.provider == "openai"
        && !tools.model.url.contains("openai.com")
        && !tools.model.url.contains("11434")
    {
        tools.model.provider = "custom".into();
    }
    // Each provider's own key and model (UX-43).
    let ids = crate::assistant::presets::PRESETS
        .iter()
        .map(|p| p.id)
        .chain(["custom", "localhost"]);
    for id in ids {
        let up = id.to_ascii_uppercase();
        let key = get("KEYS", &up).cloned().unwrap_or_default();
        let model = get("MODELS", &up).cloned().unwrap_or_default();
        if !key.is_empty() || !model.is_empty() {
            tools.model.saved.insert(id.to_string(), (key, model));
        }
    }
    if let Some(v) = num("VIEW", "THEME") {
        tools.theme = match v {
            1 => eframe::egui::ThemePreference::Light,
            2 => eframe::egui::ThemePreference::System,
            _ => eframe::egui::ThemePreference::Dark,
        };
    }
    // F-35: the monitor's space.
    if let Some(v) = get("VIEW", "MONITOR") {
        use crate::formats::icc::Monitor;
        tools.monitor = match v.as_str() {
            "p3" => Monitor::DisplayP3,
            "adobe" => Monitor::AdobeRgb,
            f if f.starts_with("file:") => Monitor::File(f[5..].to_string()),
            _ => Monitor::Srgb,
        };
    }
    // LC-5: a language chosen in View › Language.
    if let Some(l) = get("VIEW", "LANGUAGE").and_then(|v| crate::i18n::Lang::from_tag(v)) {
        tools.language = Some(l);
    }
    // UX-296: the watermark.
    {
        let w = &mut tools.watermark;
        if let Some(t) = get("WATERMARK", "TEXT") {
            w.text = t.replace("\\n", " ");
        }
        if let Some(c) =
            get("WATERMARK", "CORNER").and_then(|v| crate::watermark::Corner::from_key(v))
        {
            w.corner = c;
        }
        if let Some(v) = num("WATERMARK", "SIZE") {
            w.size = v.clamp(1, 40) as u8;
        }
        if let Some(v) = num("WATERMARK", "OPACITY") {
            w.opacity = v.clamp(0, 100) as u8;
        }
        if let Some(v) = num("WATERMARK", "DARK") {
            w.dark = v != 0;
        }
    }
    // #530: cutouts with fine edges.
    if let Some(v) = num("CUTOUT", "FINE") {
        tools.fine_edges = v != 0;
    }
    // UX-389: the brand.
    {
        let b = &mut tools.brand;
        if let Some(c) = get("BRAND", "ACCENT").and_then(|v| crate::text::parse_hex(v)) {
            b.accent = c;
        }
        if let Some(c) = get("BRAND", "TEXT").and_then(|v| crate::text::parse_hex(v)) {
            b.text = c;
        }
        if let Some(f) = get("BRAND", "FONT") {
            b.font = f.to_string();
        }
        if let Some(l) = get("BRAND", "LOGO") {
            b.logo = l.to_string();
        }
    }
    // UX-393: brands kept under a name.
    if let Some(n) = num("BRANDS", "COUNT") {
        for i in 1..=n.min(50) {
            let key = |k: &str| format!("{k}{i}");
            let Some(name) = get("BRANDS", &key("NAME")).filter(|n| !n.trim().is_empty()) else {
                continue;
            };
            let mut b = crate::engine::layouts::Brand::default();
            if let Some(c) = get("BRANDS", &key("ACCENT")).and_then(|v| crate::text::parse_hex(v)) {
                b.accent = c;
            }
            if let Some(c) = get("BRANDS", &key("TEXT")).and_then(|v| crate::text::parse_hex(v)) {
                b.text = c;
            }
            b.font = get("BRANDS", &key("FONT")).map_or(String::new(), |f| f.to_string());
            b.logo = get("BRANDS", &key("LOGO")).map_or(String::new(), |f| f.to_string());
            tools.brands.push((name.to_string(), b));
        }
    }
    // UX-274.
    if let Some(v) = num("MODE", "PRESSURE") {
        tools.pressure = match v {
            1 => super::pressure::Pressure::Speed,
            2 => super::pressure::Pressure::Hardware,
            _ => super::pressure::Pressure::Off,
        };
    }
    // OM-19: the graphics card for the on-device models.
    if let Some(v) = flag("MODE", AI_GPU_KEY) {
        tools.ai_gpu = v;
    }
    if let Some(v) = num("MODE", "PRESSURELEAST").filter(|v| (0..=100).contains(v)) {
        tools.pressure_least = v as u8;
    }
    if let Some(v) = num("MODE", "PRESSURETARGET") {
        tools.pressure_target = match v {
            1 => super::pressure::Target::Opacity,
            2 => super::pressure::Target::Both,
            _ => super::pressure::Target::Size,
        };
    }
    if let Some(v) = num("MODE", "BRUSHEDGE") {
        tools.brush_edge = match v {
            1 => Edge::Low,
            2 => Edge::Medium,
            3 => Edge::High,
            _ => Edge::Sharp,
        };
    }
    if let Some(v) =
        num("MODE", "PENSIZE").filter(|v| super::tools::PEN_RANGE.contains(&(*v as u32)))
    {
        tools.pen_size = v as u32;
        // Older files wrote the old default (11) every time: not a choice.
        tools.pen_user = v != 11;
    }
    if let Some(v) = num("MODE", "HEALSIZE").filter(|v| (2..=400).contains(v)) {
        tools.heal_size = v as u32;
        tools.heal_user = v != 24;
    }
    // UX-179: saved brushes, in their order (B1, B2, …).
    if let Some(b) = ini.get("BRUSHES") {
        let mut keyed: Vec<(usize, &String)> = b
            .iter()
            .filter_map(|(k, v)| Some((k.strip_prefix('B')?.parse().ok()?, v)))
            .collect();
        keyed.sort();
        tools.brush_presets = keyed
            .into_iter()
            .filter_map(|(_, v)| super::tools::BrushPreset::from_json(v))
            .collect();
    }
    if let Some(v) = num("MODE", "BRUSH") {
        tools.brush = if v == 1 { Brush::Circle } else { Brush::Square };
    }
    if let Some(v) = num("MODE", "TOLERANCE") {
        tools.wand_tolerance = v.clamp(1, 100) as u8;
    }
    tools.wand_unifold = flag("MODE", "UNIFOLD").unwrap_or(tools.wand_unifold);
    tools.wand_hsv = flag("MODE", "RGBMATCH").map_or(tools.wand_hsv, |rgb| !rgb);
    tools.animate = flag("MODE", "ANIMATE").unwrap_or(tools.animate);
    tools.grid = flag("MODE", "GRID").unwrap_or(tools.grid);
    tools.snap = flag("MODE", "SNAP").unwrap_or(tools.snap);
    tools.rulers = flag("MODE", "RULERS").unwrap_or(tools.rulers);
    if let Some(v) = num("MODE", "GRIDSIZE") {
        tools.grid_size = v.clamp(2, 1000) as u32;
    }
    // Older files may hold a setting that switched undo off; undo is
    // always on now (UX-24).
    out.show_toolbox = flag("MODE", "TOOLBOX").unwrap_or(true);

    if let (Some(r), Some(g), Some(b)) = (
        byte("COLOR", "RED"),
        byte("COLOR", "GREEN"),
        byte("COLOR", "BLUE"),
    ) {
        tools.color = [r, g, b];
    }
    if let (Some(r), Some(g), Some(b)) = (
        byte("COLOR", "LEFTRED"),
        byte("COLOR", "LEFTGREEN"),
        byte("COLOR", "LEFTBLUE"),
    ) {
        params.grad.0 = [r, g, b];
    }
    if let (Some(r), Some(g), Some(b)) = (
        byte("COLOR", "RIGHTRED"),
        byte("COLOR", "RIGHTGREEN"),
        byte("COLOR", "RIGHTBLUE"),
    ) {
        params.grad.1 = [r, g, b];
    }
    // S-1: the Shape tool's options.
    if let Some(k) = get("SHAPE", "KIND").and_then(|k| crate::ops::shapes::Kind::from_name(k)) {
        tools.shape_kind = k;
    }
    if let Some(v) = num("SHAPE", "WIDTH") {
        tools.shape_width = v.clamp(0, 100) as u32;
    }
    tools.shape_fill = flag("SHAPE", "FILL").unwrap_or(tools.shape_fill);
    if let (Some(r), Some(g), Some(b)) = (
        byte("SHAPE", "FILLRED"),
        byte("SHAPE", "FILLGREEN"),
        byte("SHAPE", "FILLBLUE"),
    ) {
        tools.shape_fill_color = [r, g, b];
    }
    if let Some(v) = num("SHAPE", "RADIUS") {
        tools.shape_radius = v.clamp(0, 500) as u32;
    }

    if let Some(v) = num("GAMMA", "CHANNELS") {
        params.gamma_rgb = [v & 4 != 0, v & 2 != 0, v & 1 != 0];
    }
    if let Some(v) = num("FLUCTUATION", "GRAIN") {
        params.fluct.grain = v.clamp(1, 16) as i32;
    }
    if let Some(v) = num("FLUCTUATION", "DEPTH") {
        params.fluct.depth = v.clamp(1, 100) as i32;
    }
    if let Some(v) = num("TEXT", "FONT") {
        params.font = v.max(0) as usize;
    }
    if let Some(v) = num("TEXT", "SIZE") {
        params.font_px = (v as f32).clamp(8.0, 400.0);
        params.font_user = v != 48;
    }
    if let Some(v) = get("TEXT", "STRING") {
        params.text = v.replace("\\n", "\n");
    }
    for i in 1..=MAX_RECENT {
        if let Some(p) = get("FILES", &format!("RECENT{i}")) {
            out.recent.push(PathBuf::from(p));
        }
    }
    out
}

/// The settings as INI text (also used to detect changes).
pub fn serialize(
    tools: &Tools,
    params: &OpParams,
    show_toolbox: bool,
    recent: &[PathBuf],
) -> String {
    let mut s = String::from("; Pixtorium settings\n[MODE]\n");
    let area = match tools.tool {
        Tool::Rect => 1,
        Tool::Ellipse => 2,
        Tool::Polygon => 3,
        Tool::Text => 4,
        Tool::Lasso => 5,
        Tool::Wand => 6,
        Tool::Brush => 7,
        Tool::Eyedropper => 8,
        Tool::Crop => 9,
        Tool::Heal => 10,
        Tool::Object => 11,
        Tool::Move => 12,
        Tool::Ruler => 13,
        Tool::Gradient => 14,
        Tool::Shape => 15,
        Tool::Clone => 16,
    };
    let edge = match tools.edge {
        Edge::Sharp => 0,
        Edge::Low => 1,
        Edge::Medium => 2,
        Edge::High => 3,
    };
    let b = |v: bool| v as u8;
    let _ = writeln!(
        s,
        "FRAGMENT={area}\nEDGE={edge}\nBRUSHEDGE={}\nPRESSURE={}\nPRESSURELEAST={}\nPRESSURETARGET={}\n{AI_GPU_KEY}={}",
        tools.brush_edge as u8,
        tools.pressure as u8,
        tools.pressure_least,
        tools.pressure_target as u8,
        u8::from(tools.ai_gpu)
    );
    if tools.heal_user {
        let _ = writeln!(s, "HEALSIZE={}", tools.heal_size);
    }
    if tools.pen_user {
        let _ = writeln!(s, "PENSIZE={}", tools.pen_size);
    }
    let _ = writeln!(
        s,
        "BRUSH={}\nTOLERANCE={}",
        (tools.brush == Brush::Circle) as u8,
        tools.wand_tolerance
    );
    let _ = writeln!(
        s,
        "UNIFOLD={}\nRGBMATCH={}",
        b(tools.wand_unifold),
        b(!tools.wand_hsv)
    );
    let _ = writeln!(
        s,
        "ANIMATE={}\nBACKUP={}\nTOOLBOX={}",
        b(tools.animate),
        b(tools.backup),
        b(show_toolbox)
    );
    let _ = writeln!(
        s,
        "GRID={}\nGRIDSIZE={}\nSNAP={}\nRULERS={}",
        b(tools.grid),
        tools.grid_size,
        b(tools.snap),
        b(tools.rulers)
    );
    let [r, g, bl] = tools.color;
    let ([lr, lg, lb], [rr, rg, rb]) = params.grad;
    let _ = writeln!(s, "\n[COLOR]\nRED={r}\nGREEN={g}\nBLUE={bl}");
    let _ = writeln!(
        s,
        "LEFTRED={lr}\nLEFTGREEN={lg}\nLEFTBLUE={lb}\nRIGHTRED={rr}\nRIGHTGREEN={rg}\nRIGHTBLUE={rb}"
    );
    let [fr, fg, fb] = tools.shape_fill_color;
    let _ = writeln!(
        s,
        "\n[SHAPE]\nKIND={}\nWIDTH={}\nFILL={}\nFILLRED={fr}\nFILLGREEN={fg}\nFILLBLUE={fb}\nRADIUS={}",
        tools.shape_kind.name(),
        tools.shape_width,
        b(tools.shape_fill),
        tools.shape_radius
    );
    let [gr, gg, gb] = params.gamma_rgb;
    let _ = writeln!(
        s,
        "\n[GAMMA]\nCHANNELS={}",
        (gr as u8) << 2 | (gg as u8) << 1 | gb as u8
    );
    let _ = writeln!(
        s,
        "\n[FLUCTUATION]\nGRAIN={}\nDEPTH={}",
        params.fluct.grain, params.fluct.depth
    );
    let _ = writeln!(
        s,
        "\n[TEXT]\nFONT={}\nSTRING={}",
        params.font,
        params.text.replace('\n', "\\n")
    );
    if params.font_user {
        let _ = writeln!(s, "SIZE={}", params.font_px.round());
    }
    let theme = match tools.theme {
        eframe::egui::ThemePreference::Dark => 0,
        eframe::egui::ThemePreference::Light => 1,
        eframe::egui::ThemePreference::System => 2,
    };
    let _ = writeln!(s, "\n[VIEW]\nTHEME={theme}");
    {
        use crate::formats::icc::Monitor;
        let v = match &tools.monitor {
            Monitor::Srgb => "srgb".to_string(),
            Monitor::DisplayP3 => "p3".to_string(),
            Monitor::AdobeRgb => "adobe".to_string(),
            Monitor::File(p) => format!("file:{p}"),
        };
        let _ = writeln!(s, "MONITOR={v}");
    }
    if let Some(l) = tools.language {
        let _ = writeln!(s, "LANGUAGE={}", l.tag());
    }
    // UX-296: the watermark, once it has text.
    if !tools.watermark.text.is_empty() {
        let w = &tools.watermark;
        let _ = writeln!(
            s,
            "\n[WATERMARK]\nTEXT={}\nCORNER={}\nSIZE={}\nOPACITY={}\nDARK={}",
            w.text.replace('\n', " "),
            w.corner.key(),
            w.size,
            w.opacity,
            w.dark as u8
        );
    }
    // #530: kept once chosen.
    if tools.fine_edges {
        let _ = writeln!(s, "\n[CUTOUT]\nFINE=1");
    }
    // UX-389: the brand, once it is not the starting one.
    if tools.brand != Default::default() {
        let b = &tools.brand;
        let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        let _ = writeln!(
            s,
            "\n[BRAND]\nACCENT={}\nTEXT={}\nFONT={}\nLOGO={}",
            hex(b.accent),
            hex(b.text),
            b.font,
            b.logo
        );
    }
    // UX-393: the named brands.
    if !tools.brands.is_empty() {
        let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        let _ = writeln!(s, "\n[BRANDS]\nCOUNT={}", tools.brands.len());
        for (i, (name, b)) in tools.brands.iter().enumerate() {
            let i = i + 1;
            let _ = writeln!(
                s,
                "NAME{i}={}\nACCENT{i}={}\nTEXT{i}={}\nFONT{i}={}\nLOGO{i}={}",
                name.replace('\n', " "),
                hex(b.accent),
                hex(b.text),
                b.font,
                b.logo
            );
        }
    }
    // UX-179: saved brushes, one JSON line each.
    if !tools.brush_presets.is_empty() {
        let _ = writeln!(s, "\n[BRUSHES]");
        for (i, p) in tools.brush_presets.iter().enumerate() {
            let _ = writeln!(s, "B{}={}", i + 1, p.to_json());
        }
    }
    let _ = writeln!(
        s,
        "\n[ONBOARDING]\nDONE={}\nSAMPLE={}",
        b(tools.onboarded),
        tools.sample_next
    );
    let _ = writeln!(
        s,
        "\n[AGENTS]\nENABLED={}\nPORT={}",
        b(tools.agents),
        tools.agent_port
    );
    let mut m = tools.model.clone();
    m.stash();
    let _ = writeln!(
        s,
        "\n[ASSISTANT]\nPROVIDER={}\nURL={}\nMODEL={}\nKEY={}",
        m.provider, m.url, m.model, m.key
    );
    if m.short_prompt {
        s.push_str("PROMPT=short\n");
    }
    if m.builtin != crate::assistant::BuiltinChoice::Automatic {
        let _ = writeln!(s, "BUILTIN={}", m.builtin.id());
    }
    s.push_str("\n[KEYS]\n");
    for (id, (key, _)) in &m.saved {
        let _ = writeln!(s, "{}={key}", id.to_ascii_uppercase());
    }
    s.push_str("\n[MODELS]\n");
    for (id, (_, model)) in &m.saved {
        let _ = writeln!(s, "{}={model}", id.to_ascii_uppercase());
    }
    let _ = writeln!(
        s,
        "\n[PICTURES]\nPROVIDER={}\nURL={}\nKEY={}\nMODEL={}",
        m.picture_provider, m.picture_url, m.picture_key, m.picture_model
    );
    for (id, key) in &m.picture_saved {
        if *id != m.picture_provider && !key.is_empty() {
            let _ = writeln!(s, "KEY_{}={key}", id.to_ascii_uppercase());
        }
    }
    s.push_str("\n[FILES]\n");
    for (i, p) in recent.iter().take(MAX_RECENT).enumerate() {
        let _ = writeln!(s, "RECENT{}={}", i + 1, p.display());
    }
    s
}

/// Keeps the settings (a file on the desktop, browser storage on the web).
pub fn save(text: &str) -> Result<(), String> {
    crate::storage::write(crate::storage::Item::Settings, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let t = Tools {
            tool: Tool::Brush,
            edge: Edge::High,
            color: [1, 2, 3],
            wand_hsv: true,
            ..Default::default()
        };
        let p = OpParams {
            text: "two\nlines".into(),
            gamma_rgb: [true, false, true],
            ..Default::default()
        };
        let text = serialize(&t, &p, false, &[PathBuf::from("/a b/ü.png")]);
        let ini = parse(&text);
        assert_eq!(ini["MODE"]["FRAGMENT"], "7");
        assert_eq!(ini["COLOR"]["BLUE"], "3");
        assert_eq!(ini["FILES"]["RECENT1"], "/a b/ü.png");
        assert_eq!(ini["TEXT"]["STRING"], "two\\nlines");
        assert_eq!(ini["GAMMA"]["CHANNELS"], "5");
        // UX-155: the grid is off, 32 px, snapping off by default.
        assert_eq!(ini["MODE"]["GRID"], "0");
        assert_eq!(ini["MODE"]["GRIDSIZE"], "32");
        assert_eq!(ini["MODE"]["SNAP"], "0");
        assert_eq!(ini["MODE"]["RULERS"], "0");
        // S-1: the Shape tool's options, and their defaults.
        assert_eq!(ini["SHAPE"]["KIND"], "rectangle");
        assert_eq!(ini["SHAPE"]["WIDTH"], "4");
        assert_eq!(ini["SHAPE"]["FILL"], "0");
        assert_eq!(ini["SHAPE"]["RADIUS"], "12");
        let g = Tools {
            grid: true,
            grid_size: 16,
            snap: true,
            ..Default::default()
        };
        let ini = parse(&serialize(&g, &p, false, &[]));
        assert_eq!(
            (
                ini["MODE"]["GRID"].as_str(),
                ini["MODE"]["GRIDSIZE"].as_str(),
                ini["MODE"]["SNAP"].as_str()
            ),
            ("1", "16", "1")
        );
        // F-35: the monitor's space is kept.
        assert_eq!(ini["VIEW"]["MONITOR"], "srgb");
        for (m, want) in [
            (crate::formats::icc::Monitor::DisplayP3, "p3"),
            (crate::formats::icc::Monitor::AdobeRgb, "adobe"),
            (
                crate::formats::icc::Monitor::File("/x/y.icc".into()),
                "file:/x/y.icc",
            ),
        ] {
            let t = Tools {
                monitor: m.clone(),
                ..Default::default()
            };
            let ini = parse(&serialize(&t, &p, false, &[]));
            assert_eq!(ini["VIEW"]["MONITOR"], want);
        }
        // LC-5: the system's language until one is chosen, then that one.
        assert!(!ini["VIEW"].contains_key("LANGUAGE"));
        let l = Tools {
            language: Some(crate::i18n::Lang::Ru),
            ..Default::default()
        };
        let ini = parse(&serialize(&l, &p, false, &[]));
        assert_eq!(ini["VIEW"]["LANGUAGE"], "ru");
        // UX-393: named brands come back in their order.
        assert!(!ini.contains_key("BRANDS"));
        let named = Tools {
            brands: vec![
                (
                    "Shop".into(),
                    crate::engine::layouts::Brand {
                        accent: [1, 2, 3],
                        ..Default::default()
                    },
                ),
                (
                    "Client".into(),
                    crate::engine::layouts::Brand {
                        text: [9, 8, 7],
                        font: "Serif".into(),
                        ..Default::default()
                    },
                ),
            ],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pixtorium.ini");
        std::fs::write(&path, serialize(&named, &p, false, &[])).unwrap();
        pin_for_test(path);
        let mut back = Tools::default();
        load(&mut back, &mut OpParams::default());
        assert_eq!(back.brands, named.brands, "the named brands come back");
        // UX-389: the brand is kept once it is not the starting one.
        assert!(!ini.contains_key("BRAND"));
        let b = Tools {
            brand: crate::engine::layouts::Brand {
                accent: [200, 20, 20],
                text: [10, 20, 30],
                font: "Serif".into(),
                logo: "/pictures/logo.png".into(),
            },
            ..Default::default()
        };
        let ini = parse(&serialize(&b, &p, false, &[]));
        assert_eq!(ini["BRAND"]["ACCENT"], "#c81414");
        assert_eq!(ini["BRAND"]["TEXT"], "#0a141e");
        assert_eq!(ini["BRAND"]["FONT"], "Serif");
        assert_eq!(ini["BRAND"]["LOGO"], "/pictures/logo.png");
        let mut back = Tools::default();
        let mut params = OpParams::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pixtorium.ini");
        std::fs::write(&path, serialize(&b, &p, false, &[])).unwrap();
        pin_for_test(path);
        load(&mut back, &mut params);
        assert_eq!(back.brand, b.brand, "the brand comes back");
        // UX-296: the watermark is kept once it has text.
        assert!(!ini.contains_key("WATERMARK"));
        let w = Tools {
            watermark: crate::watermark::Watermark {
                text: "© Igor".into(),
                corner: crate::watermark::Corner::TopLeft,
                size: 7,
                opacity: 55,
                dark: true,
            },
            ..Default::default()
        };
        let ini = parse(&serialize(&w, &p, false, &[]));
        assert_eq!(ini["WATERMARK"]["TEXT"], "© Igor");
        assert_eq!(ini["WATERMARK"]["CORNER"], "top-left");
        assert_eq!(
            (
                &ini["WATERMARK"]["SIZE"][..],
                &ini["WATERMARK"]["OPACITY"][..],
                &ini["WATERMARK"]["DARK"][..]
            ),
            ("7", "55", "1")
        );
        // Garbage is ignored rather than trusted.
        let bad =
            parse("[MODE]\nPENSIZE=999999999999999999999\nEDGE=x\nno equals sign\n[COLOR\nRED=-5");
        assert!(bad["MODE"].contains_key("PENSIZE"));
    }

    /// AS-107: the short prompt setting is kept, and only when it is on.
    #[test]
    fn the_short_prompt_setting_comes_back() {
        let p = OpParams::default();
        let plain = parse(&serialize(&Tools::default(), &p, false, &[]));
        assert!(!plain["ASSISTANT"].contains_key("PROMPT"));
        let mut t = Tools::default();
        t.model.short_prompt = true;
        let text = serialize(&t, &p, false, &[]);
        assert_eq!(parse(&text)["ASSISTANT"]["PROMPT"], "short");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pixtorium.ini");
        std::fs::write(&path, text).unwrap();
        pin_for_test(path);
        let mut back = Tools::default();
        load(&mut back, &mut OpParams::default());
        assert!(back.model.short_prompt);
    }

    /// AS-138: the built-in model chosen is kept; Automatic is not written.
    #[test]
    fn the_built_in_model_choice_comes_back() {
        use crate::assistant::BuiltinChoice;
        let p = OpParams::default();
        let plain = parse(&serialize(&Tools::default(), &p, false, &[]));
        assert!(!plain["ASSISTANT"].contains_key("BUILTIN"));
        for c in [BuiltinChoice::Assistant4B, BuiltinChoice::Assistant2B] {
            let mut t = Tools::default();
            t.model.builtin = c;
            let text = serialize(&t, &p, false, &[]);
            assert_eq!(parse(&text)["ASSISTANT"]["BUILTIN"], c.id());
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("pixtorium.ini");
            std::fs::write(&path, text).unwrap();
            pin_for_test(path);
            let mut back = Tools::default();
            load(&mut back, &mut OpParams::default());
            assert_eq!(back.model.builtin, c);
        }
    }

    #[test]
    fn each_providers_key_and_model_are_written_under_its_own_name() {
        let mut t = Tools::default();
        t.model.switch("anthropic");
        t.model.key = "ant".into();
        t.model.model = "claude-x".into();
        t.model.switch("deepseek");
        t.model.key = "ds".into();
        let ini = parse(&serialize(&t, &OpParams::default(), true, &[]));
        assert_eq!(ini["ASSISTANT"]["PROVIDER"], "deepseek");
        assert_eq!(ini["ASSISTANT"]["KEY"], "ds");
        assert_eq!(ini["KEYS"]["ANTHROPIC"], "ant");
        assert_eq!(ini["KEYS"]["DEEPSEEK"], "ds");
        assert_eq!(ini["MODELS"]["ANTHROPIC"], "claude-x");
        // AS-31: the picture model's key and model.
        t.model.picture_key = "pk".into();
        t.model.picture_model = "gemini-x-image".into();
        t.model.switch_pictures("local");
        t.model.picture_url = "http://127.0.0.1:4321".into();
        let ini = parse(&serialize(&t, &OpParams::default(), true, &[]));
        assert_eq!(ini["PICTURES"]["PROVIDER"], "local");
        assert_eq!(ini["PICTURES"]["URL"], "http://127.0.0.1:4321");
        assert_eq!(
            ini["PICTURES"]["KEY_GEMINI"], "pk",
            "the other provider's key is kept"
        );
    }

    #[test]
    fn saved_provider_keys_load_back_and_an_old_openai_server_becomes_custom() {
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: the variable is set before this thread reads it, to a
        // folder of its own (as the storage tests do).
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", dir.path().join("pixtorium.ini")) };
        pin_path();
        let mut t = Tools::default();
        t.model.switch("anthropic");
        t.model.key = "ant".into();
        t.model.model = "claude-x".into();
        t.model.switch("deepseek");
        t.model.key = "ds".into();
        let text = serialize(&t, &OpParams::default(), true, &[]);
        crate::storage::write(crate::storage::Item::Settings, &text).unwrap();
        let mut back = Tools::default();
        load(&mut back, &mut OpParams::default());
        assert_eq!(back.model.provider, "deepseek");
        assert_eq!(back.model.key, "ds");
        assert_eq!(
            back.model.saved["anthropic"],
            ("ant".into(), "claude-x".into())
        );
        // The picture providers' keys come back too (AS-31).
        t.model.picture_key = "pk".into();
        t.model.switch_pictures("local");
        t.model.picture_url = "http://127.0.0.1:4321".into();
        let text = serialize(&t, &OpParams::default(), true, &[]);
        crate::storage::write(crate::storage::Item::Settings, &text).unwrap();
        let mut back = Tools::default();
        load(&mut back, &mut OpParams::default());
        assert_eq!(back.model.picture_provider, "local");
        assert_eq!(back.model.picture_url, "http://127.0.0.1:4321");
        assert_eq!(back.model.picture_saved["gemini"], "pk");
        back.model.switch_pictures("gemini");
        assert_eq!(back.model.picture_key, "pk");
        let mut back = Tools::default();
        load(&mut back, &mut OpParams::default());
        back.model.switch("anthropic");
        assert_eq!(
            (back.model.key.as_str(), back.model.model.as_str()),
            ("ant", "claude-x")
        );
        // Before presets, "openai" meant any OpenAI-compatible server.
        crate::storage::write(
            crate::storage::Item::Settings,
            "[ASSISTANT]\nPROVIDER=openai\nURL=http://192.168.1.9:8080\nMODEL=m\nKEY=k\n",
        )
        .unwrap();
        let mut old = Tools::default();
        load(&mut old, &mut OpParams::default());
        assert_eq!(old.model.provider, "custom");
        assert_eq!(old.model.url, "http://192.168.1.9:8080");
        // The real OpenAI stays itself; the welcome is remembered.
        crate::storage::write(
            crate::storage::Item::Settings,
            "[ASSISTANT]\nPROVIDER=openai\nURL=https://api.openai.com\n[ONBOARDING]\nDONE=1\n",
        )
        .unwrap();
        let mut real = Tools::default();
        load(&mut real, &mut OpParams::default());
        assert_eq!(real.model.provider, "openai");
        assert!(real.onboarded);
    }

    /// UX-274: the pressure source and its least size are kept; off by
    /// default, and the key is written so a later change of the default
    /// does not move anybody.
    #[test]
    fn the_pressure_setting_is_kept() {
        let p = OpParams::default();
        let ini = parse(&serialize(&Tools::default(), &p, true, &[]));
        assert_eq!(ini["MODE"]["PRESSURE"], "0");
        assert_eq!(ini["MODE"]["PRESSURELEAST"], "20");
        let t = Tools {
            pressure: super::super::pressure::Pressure::Hardware,
            pressure_least: 35,
            pressure_target: super::super::pressure::Target::Both,
            ..Default::default()
        };
        let ini = parse(&serialize(&t, &p, true, &[]));
        assert_eq!(ini["MODE"]["PRESSURETARGET"], "2");
        assert_eq!(ini["MODE"]["PRESSURE"], "2");
        assert_eq!(ini["MODE"]["PRESSURELEAST"], "35");
    }

    /// OM-19: the graphics-card choice is kept, and the key is written so a
    /// later change of the default does not move anybody. OM-35: it starts
    /// on only on an Apple-silicon Mac, which keeps it under a key of its
    /// own: the `AIGPU=0` its settings hold was written when no Mac build
    /// offered the choice, so it is nobody's choice.
    #[test]
    fn the_graphics_card_choice_is_kept() {
        let mac = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        assert_eq!(AI_GPU_KEY, if mac { "AICOREML" } else { "AIGPU" });
        let p = OpParams::default();
        let ini = parse(&serialize(&Tools::default(), &p, true, &[]));
        assert_eq!(ini["MODE"][AI_GPU_KEY], if mac { "1" } else { "0" });
        pin_for_test(std::env::temp_dir().join("pixtorium-aigpu-test.ini"));
        for on in [true, false] {
            let t = Tools {
                ai_gpu: on,
                ..Default::default()
            };
            let text = serialize(&t, &p, true, &[]);
            assert_eq!(parse(&text)["MODE"][AI_GPU_KEY], u8::from(on).to_string());
            let mut back = Tools {
                ai_gpu: !on,
                ..Default::default()
            };
            std::fs::write(path().unwrap(), &text).unwrap();
            load(&mut back, &mut OpParams::default());
            assert_eq!(back.ai_gpu, on);
        }
        // The other systems' key says nothing on an Apple-silicon Mac.
        let mut back = Tools::default();
        std::fs::write(path().unwrap(), "[MODE]\nAIGPU=0\nAICOREML=0\n").unwrap();
        load(&mut back, &mut OpParams::default());
        assert!(!back.ai_gpu);
        let mut back = Tools::default();
        std::fs::write(path().unwrap(), "[MODE]\nAIGPU=0\n").unwrap();
        load(&mut back, &mut OpParams::default());
        assert_eq!(back.ai_gpu, mac);
        let _ = std::fs::remove_file(path().unwrap());
    }

    #[test]
    fn sizes_are_kept_only_when_chosen() {
        // Defaults: the sizes follow the image, so nothing is written.
        let text = serialize(&Tools::default(), &OpParams::default(), true, &[]);
        let ini = parse(&text);
        assert!(!ini["MODE"].contains_key("PENSIZE"));
        assert!(!ini["MODE"].contains_key("HEALSIZE"));
        assert!(!ini["TEXT"].contains_key("SIZE"));
        // Chosen: written.
        let t = Tools {
            pen_size: 120,
            pen_user: true,
            heal_size: 60,
            heal_user: true,
            ..Default::default()
        };
        let p = OpParams {
            font_px: 90.0,
            font_user: true,
            ..Default::default()
        };
        let ini = parse(&serialize(&t, &p, true, &[]));
        assert_eq!(ini["MODE"]["PENSIZE"], "120");
        assert_eq!(ini["MODE"]["HEALSIZE"], "60");
        assert_eq!(ini["TEXT"]["SIZE"], "90");
    }
    /// ST-3: a scratch run's window state is beside its settings file.
    #[test]
    fn the_window_state_goes_beside_scratch_settings() {
        assert_eq!(
            window_state_beside(std::path::Path::new("/tmp/qa/pixtorium.ini")),
            std::path::PathBuf::from("/tmp/qa/app.ron")
        );
    }
}
