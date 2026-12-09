//! Tools and their settings (the tool bar is drawn in shell.rs).

use crate::i18n::n_;
use eframe::egui;

use crate::core::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Rect,
    Ellipse,
    Polygon,
    Lasso,
    Wand,
    Text,
    Brush,
    /// The brush that copies one spot of the picture onto another (the
    /// Brush's Clone effect as a tool of its own).
    Clone,
    Eyedropper,
    Crop,
    Heal,
    Object,
    /// Moves the active layer.
    Move,
    /// UX-180: drags a gradient.
    Gradient,
    /// UX-177: measures a line on the picture.
    Ruler,
    /// S-1: draws rectangles, ellipses, lines and arrows.
    Shape,
}

impl Tool {
    /// Paints with the brush (the Clone stamp is the brush, cloning).
    pub fn paints(self) -> bool {
        matches!(self, Tool::Brush | Tool::Clone)
    }

    pub fn is_selection(self) -> bool {
        !matches!(
            self,
            Tool::Brush
                | Tool::Clone
                | Tool::Eyedropper
                | Tool::Crop
                | Tool::Heal
                | Tool::Object
                | Tool::Move
                | Tool::Gradient
                | Tool::Ruler
                | Tool::Shape
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Rect => n_("Rectangle"),
            Tool::Ellipse => n_("Ellipse"),
            Tool::Polygon => n_("Polygon"),
            Tool::Lasso => n_("Lasso"),
            Tool::Wand => n_("Magic wand"),
            Tool::Text => n_("Text"),
            Tool::Brush => n_("Brush"),
            Tool::Clone => n_("Clone stamp"),
            Tool::Eyedropper => n_("Eyedropper"),
            Tool::Crop => n_("Crop"),
            Tool::Heal => n_("Spot healing"),
            Tool::Object => n_("Object selection"),
            Tool::Move => n_("Move"),
            Tool::Gradient => n_("Gradient"),
            Tool::Ruler => n_("Ruler"),
            Tool::Shape => n_("Shape"),
        }
    }

    /// Single-key shortcut.
    /// UX-188: Object selection runs a model on this computer, so
    /// the web build has no such tool (no button, key or search entry).
    pub fn here(self) -> bool {
        self.here_on(cfg!(target_arch = "wasm32"))
    }

    pub fn here_on(self, web: bool) -> bool {
        !(web && self == Tool::Object)
    }

    pub fn key(self) -> egui::Key {
        use egui::Key;
        match self {
            Tool::Rect => Key::M,
            Tool::Ellipse => Key::E,
            Tool::Polygon => Key::P,
            Tool::Lasso => Key::L,
            Tool::Wand => Key::W,
            Tool::Text => Key::T,
            Tool::Brush => Key::B,
            Tool::Clone => Key::S,
            Tool::Eyedropper => Key::I,
            Tool::Crop => Key::C,
            Tool::Heal => Key::J,
            Tool::Object => Key::O,
            Tool::Move => Key::V,
            Tool::Gradient => Key::G,
            Tool::Ruler => Key::R,
            Tool::Shape => Key::U,
        }
    }

    pub const ALL: [Tool; 16] = [
        Tool::Rect,
        Tool::Ellipse,
        Tool::Polygon,
        Tool::Lasso,
        Tool::Wand,
        Tool::Text,
        Tool::Brush,
        Tool::Clone,
        Tool::Eyedropper,
        Tool::Crop,
        Tool::Heal,
        Tool::Object,
        Tool::Move,
        Tool::Ruler,
        Tool::Gradient,
        Tool::Shape,
    ];
}

/// UX-266: the toolbox shows one slot per group of related tools.
pub struct Group {
    pub name: &'static str,
    pub tools: &'static [Tool],
}

/// The toolbox's slots, top to bottom. Every tool is in exactly one.
pub const GROUPS: [Group; 7] = [
    Group {
        name: n_("Move"),
        tools: &[Tool::Move],
    },
    Group {
        name: n_("Selection tools"),
        tools: &[
            Tool::Rect,
            Tool::Ellipse,
            Tool::Polygon,
            Tool::Lasso,
            Tool::Wand,
            Tool::Object,
        ],
    },
    Group {
        name: n_("Text"),
        tools: &[Tool::Text],
    },
    Group {
        name: n_("Painting tools"),
        tools: &[Tool::Brush, Tool::Clone, Tool::Heal],
    },
    Group {
        name: n_("Drawing tools"),
        tools: &[Tool::Shape, Tool::Gradient],
    },
    Group {
        name: n_("Picking tools"),
        tools: &[Tool::Eyedropper, Tool::Ruler],
    },
    Group {
        name: n_("Crop"),
        tools: &[Tool::Crop],
    },
];

impl Tool {
    /// The index in `GROUPS` of the slot this tool lives in.
    pub fn group(self) -> usize {
        GROUPS
            .iter()
            .position(|g| g.tools.contains(&self))
            .expect("every tool is in a group")
    }

    /// The tools of a slot this build has.
    pub fn group_tools(group: usize, web: bool) -> Vec<Tool> {
        GROUPS[group]
            .tools
            .iter()
            .copied()
            .filter(|t| t.here_on(web))
            .collect()
    }

    /// The key of `self` was pressed with `current` active: the tool to
    /// switch to. Pressing the key of the tool in use goes on to the next
    /// tool of its group (and round), so a repeated key cycles the group.
    pub fn after_key(self, current: Tool, web: bool) -> Tool {
        if self != current {
            return self;
        }
        let tools = Tool::group_tools(self.group(), web);
        match tools.iter().position(|&t| t == self) {
            Some(i) => tools[(i + 1) % tools.len()],
            None => self,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Edge {
    Sharp,
    Low,
    Medium,
    High,
}

impl Edge {
    pub fn name(self) -> &'static str {
        match self {
            Edge::Sharp => n_("Sharp"),
            Edge::Low => n_("Soft"),
            Edge::Medium => n_("Softer"),
            Edge::High => n_("Softest"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    Square,
    Circle,
}

pub struct Tools {
    pub tool: Tool,
    /// Soft edge of selections.
    pub edge: Edge,
    /// Brush softness (the original used the selection edge as the pen's
    /// transparency; here they are separate).
    pub brush_edge: Edge,
    pub pen_size: u32,
    /// The size was chosen by the user (kept in the settings); until then
    /// it follows the image: a tenth of a percent of nothing is no brush
    /// on a 12-megapixel photo (docs/requirements/usability.md, UX-7).
    pub pen_user: bool,
    /// UX-274: what decides how hard the brush presses, and how small a
    /// dab gets at no pressure (percent of the brush).
    pub pressure: super::pressure::Pressure,
    pub pressure_least: u8,
    /// UX-352: what the pressure drives: the dab's size, its opacity or both.
    pub pressure_target: super::pressure::Target,
    /// OM-19: the on-device models are run on the graphics card (where the
    /// build has a way to use one).
    pub ai_gpu: bool,
    /// The eyedropper averages this many pixels square (1, 3 or 5).
    pub sample: u8,
    /// Painting a mask shows the layer (white) rather than hides it (black).
    pub mask_reveal: bool,
    pub brush: Brush,
    /// UX-176: how the brush's effect is blended onto the picture.
    pub brush_mode: crate::engine::blend::BlendMode,
    /// UX-181: how far each dab's color may vary: hue, saturation,
    /// brightness, percent.
    pub variation: [u8; 3],
    /// UX-203: the square brush's angle (degrees), how far each dab
    /// may turn at random (percent of a full turn), and whether it follows
    /// the stroke's direction instead.
    pub brush_angle: f32,
    pub angle_jitter: u8,
    pub angle_follow: bool,
    pub color: Rgb,
    /// UX-180: the Gradient tool's end color and shape.
    pub color2: Rgb,
    pub gradient: crate::ops::fill::Shape,
    /// S-1: the Shape tool's kind, stroke width, fill (and its color) and
    /// the rounded rectangle's corner radius.
    pub shape_kind: crate::ops::shapes::Kind,
    pub shape_width: u32,
    pub shape_fill: bool,
    pub shape_fill_color: Rgb,
    pub shape_radius: u32,
    pub wand_tolerance: u8,
    pub wand_hsv: bool,
    pub wand_unifold: bool,
    pub animate: bool,
    /// UX-155: the grid over the picture, its spacing in image
    /// pixels, and snapping of selection corners to it.
    pub grid: bool,
    pub grid_size: u32,
    pub snap: bool,
    /// UX-179: brushes saved by name.
    pub brush_presets: Vec<BrushPreset>,
    /// UX-159: rulers along the top and left of the canvas.
    pub rulers: bool,
    /// UX-307: clipped shadows and highlights painted over the picture.
    pub clipping: bool,
    pub backup: bool,
    pub theme: egui::ThemePreference,
    /// F-35: the space the monitor shows (View › Monitor profile).
    pub monitor: crate::formats::icc::Monitor,
    /// LC-5: the interface's language, once chosen in View › Language;
    /// until then the system's.
    pub language: Option<crate::i18n::Lang>,
    /// UX-296: the watermark exports and batch conversions can add.
    pub watermark: crate::watermark::Watermark,
    /// UX-389: the brand the starting layouts use.
    pub brand: crate::engine::layouts::Brand,
    /// UX-393: brands kept under a name (a shop, a client), each a [`Brand`].
    pub brands: Vec<(String, crate::engine::layouts::Brand)>,
    /// #530: cutouts use the matting model (soft edges around hair).
    pub fine_edges: bool,
    /// Serve MCP so AI agents can edit the open images.
    pub agents: bool,
    /// The first-run welcome has been seen (UX-44).
    pub onboarded: bool,
    /// UX-269: the sample the next "Try a sample" opens (the samples take
    /// turns, and the turn is kept between runs).
    pub sample_next: usize,
    pub agent_port: u16,
    /// Spot healing diameter, pixels.
    pub heal_size: u32,
    /// As `pen_user`, for the healing tool (UX-7).
    pub heal_user: bool,
    /// The assistant's model.
    pub model: crate::assistant::ModelSettings,
}

impl Default for Tools {
    fn default() -> Self {
        // Defaults from the shipped settings file [MODE] / [COLOR].
        Tools {
            tool: Tool::Rect,
            edge: Edge::Sharp,
            brush_edge: Edge::Sharp,
            pen_size: 24,
            pen_user: false,
            pressure: super::pressure::Pressure::Off,
            // OM-35: on from the start on an Apple-silicon Mac.
            ai_gpu: cfg!(all(target_os = "macos", target_arch = "aarch64")),
            pressure_least: 20,
            pressure_target: super::pressure::Target::Size,
            sample: 1,
            mask_reveal: false,
            heal_size: 24,
            heal_user: false,
            model: Default::default(),
            brush: Brush::Circle,
            brush_mode: crate::engine::blend::BlendMode::Normal,
            variation: [0; 3],
            brush_angle: 0.0,
            angle_jitter: 0,
            angle_follow: false,
            color: [0, 166, 166],
            color2: [255, 255, 255],
            gradient: crate::ops::fill::Shape::Linear,
            shape_kind: crate::ops::shapes::Kind::Rectangle,
            shape_width: 4,
            shape_fill: false,
            // A light tint of the stroke's color: it shows on a white
            // picture, where white did not (S-1).
            shape_fill_color: [178, 228, 228],
            shape_radius: 12,
            wand_tolerance: 51,
            wand_hsv: false,
            wand_unifold: true,
            animate: true,
            grid: false,
            grid_size: 32,
            snap: false,
            brush_presets: Vec::new(),
            rulers: false,
            clipping: false,
            backup: true,
            theme: egui::ThemePreference::Dark,
            monitor: Default::default(),
            language: None,
            watermark: Default::default(),
            brand: Default::default(),
            brands: Vec::new(),
            fine_edges: false,
            agents: false,
            onboarded: false,
            sample_next: 0,
            agent_port: 8737,
        }
    }
}

/// The brush's size range, in image pixels.
pub const PEN_RANGE: std::ops::RangeInclusive<u32> = 1..=500;

/// The size that suits an image of this size: about 1/30 of its shorter
/// side.
pub fn suggested_pen(w: usize, h: usize) -> u32 {
    ((w.min(h) / 30) as u32).clamp(3, 200)
}

/// The healing tool's size for an image: about a sixtieth of its shorter
/// side, enough to cover a blemish.
pub fn suggested_heal(w: usize, h: usize) -> u32 {
    ((w.min(h) / 60) as u32).clamp(8, 200)
}

/// `[` and `]`: a step finer below 8 px, a quarter larger or smaller above.
pub fn step_pen(size: u32, larger: bool) -> u32 {
    let s = if size < 8 {
        if larger {
            size + 1
        } else {
            size.saturating_sub(1)
        }
    } else if larger {
        ((size as f32 * 1.25).round() as u32).max(size + 1)
    } else {
        ((size as f32 / 1.25).round() as u32).min(size - 1)
    };
    s.clamp(*PEN_RANGE.start(), *PEN_RANGE.end())
}

#[cfg(test)]
mod pen_tests {
    use super::*;

    #[test]
    fn the_brush_suits_the_image() {
        assert_eq!(suggested_pen(640, 480), 16);
        assert_eq!(suggested_pen(3840, 2560), 85);
        assert_eq!(suggested_pen(10, 10), 3);
        assert_eq!(suggested_pen(20000, 20000), 200);
    }

    #[test]
    fn brackets_step_finely_when_small_and_by_a_quarter_when_large() {
        assert_eq!(step_pen(1, false), 1);
        assert_eq!(step_pen(5, true), 6);
        assert_eq!(step_pen(5, false), 4);
        assert_eq!(step_pen(8, true), 10);
        assert_eq!(step_pen(100, true), 125);
        assert_eq!(step_pen(100, false), 80);
        assert_eq!(step_pen(500, true), 500);
        // Every press moves, and the range is respected.
        let mut s = 1;
        for _ in 0..80 {
            let n = step_pen(s, true);
            assert!(n >= s && PEN_RANGE.contains(&n));
            s = n;
        }
        assert_eq!(s, 500);
    }
}

/// UX-177: a ruler line from `a` to `b` (image pixels): its length, its
/// angle in degrees counter-clockwise from horizontal (−180..180; image y
/// grows down), and its width and height.
pub fn measure(a: egui::Pos2, b: egui::Pos2) -> (f32, f32, f32, f32) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    // + 0.0 turns −0 (a level line drawn leftward-down) into 0.
    let angle = (-dy).atan2(dx).to_degrees() + 0.0;
    ((dx * dx + dy * dy).sqrt(), angle, dx.abs(), dy.abs())
}

/// UX-177: the turn (degrees, counter-clockwise) that makes a line at
/// `angle` level or upright, whichever is nearer.
pub fn level_turn(angle: f32) -> f32 {
    (angle / 90.0).round() * 90.0 - angle
}

/// S-2: where a Shape drag's end lands with Shift held: a closed shape's
/// box becomes square (a square, a circle), a line or an arrow turns to the
/// nearest multiple of 45°, keeping its length.
pub fn constrain_shape(
    kind: crate::ops::shapes::Kind,
    a: egui::Pos2,
    b: egui::Pos2,
    shift: bool,
) -> egui::Pos2 {
    if !shift {
        return b;
    }
    let d = b - a;
    if kind.closed() {
        let s = d.x.abs().max(d.y.abs());
        return a + egui::vec2(s * d.x.signum(), s * d.y.signum());
    }
    let len = d.length();
    if len == 0.0 {
        return b;
    }
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (d.y.atan2(d.x) / step).round() * step;
    a + egui::vec2(angle.cos(), angle.sin()) * len
}

#[cfg(test)]
mod shape_constraint_tests {
    use super::*;
    use crate::ops::shapes::Kind;
    use egui::pos2;

    /// S-2: Shift squares a box and snaps a line to 45° steps.
    #[test]
    fn shift_squares_boxes_and_snaps_lines() {
        let a = pos2(10.0, 10.0);
        assert_eq!(
            constrain_shape(Kind::Rectangle, a, pos2(70.0, 30.0), false),
            pos2(70.0, 30.0)
        );
        assert_eq!(
            constrain_shape(Kind::Rectangle, a, pos2(70.0, 30.0), true),
            pos2(70.0, 70.0)
        );
        assert_eq!(
            constrain_shape(Kind::Ellipse, a, pos2(-20.0, 50.0), true),
            pos2(-30.0, 50.0)
        );
        let b = constrain_shape(Kind::Line, a, pos2(110.0, 12.0), true);
        assert!(
            (b.x - 110.02).abs() < 0.05 && (b.y - 10.0).abs() < 0.05,
            "level: {b:?}"
        );
        let b = constrain_shape(Kind::Arrow, a, pos2(60.0, 55.0), true);
        assert!(
            (b.x - b.y).abs() < 1e-3 && (b.x - 10.0 - 67.3 / 2f32.sqrt()).abs() < 0.1,
            "diagonal: {b:?}"
        );
        assert_eq!(constrain_shape(Kind::Line, a, a, true), a);
    }
}

/// UX-177: the status line for a ruler line.
pub fn ruler_text(a: egui::Pos2, b: egui::Pos2) -> String {
    let (len, angle, w, h) = measure(a, b);
    crate::i18n::tr_args(
        "Length {len} px · Angle {angle}° · W {w} px · H {h} px",
        &[
            ("len", &format!("{len:.1}")),
            ("angle", &format!("{angle:.1}")),
            ("w", &format!("{w:.0}")),
            ("h", &format!("{h:.0}")),
        ],
    )
}

#[cfg(test)]
mod ruler_tests {
    use super::*;
    use egui::pos2;

    /// UX-177: length, angle (counter-clockwise, y down), width and height;
    /// the turn that levels a line goes to the nearer of level and upright.
    #[test]
    fn the_ruler_measures_and_levels() {
        let (l, a, w, h) = measure(pos2(10.0, 10.0), pos2(40.0, 50.0));
        assert!((l - 50.0).abs() < 1e-4 && (w, h) == (30.0, 40.0));
        assert!(
            (a - (-53.130_1)).abs() < 1e-3,
            "down-right is negative: {a}"
        );
        assert!((measure(pos2(0.0, 0.0), pos2(0.0, -5.0)).1 - 90.0).abs() < 1e-4);
        assert!(
            (level_turn(3.0) + 3.0).abs() < 1e-4,
            "3° up turns 3° clockwise"
        );
        assert!((level_turn(-2.0) - 2.0).abs() < 1e-4);
        assert!(
            (level_turn(88.0) - 2.0).abs() < 1e-4,
            "near upright goes upright"
        );
        assert!((level_turn(178.0) - 2.0).abs() < 1e-4);
        assert_eq!(
            ruler_text(pos2(0.0, 0.0), pos2(100.0, 0.0)),
            "Length 100.0 px · Angle 0.0° · W 100 px · H 0 px"
        );
    }
}

/// UX-179: a brush kept under a name. `effect` is "Color", "Clone",
/// "Push", or an operation as `{"op": name, "params": {…}}`.
#[derive(Clone, Debug, PartialEq)]
pub struct BrushPreset {
    pub name: String,
    pub size: u32,
    pub square: bool,
    pub edge: Edge,
    pub mode: crate::engine::blend::BlendMode,
    pub color: Rgb,
    pub effect: serde_json::Value,
}

impl BrushPreset {
    /// One line of the settings file.
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "name": self.name,
            "size": self.size,
            "square": self.square,
            "edge": self.edge as u8,
            "mode": self.mode.name(),
            "color": self.color,
            "effect": self.effect,
        })
        .to_string()
    }

    /// Back from [`to_json`]; None when it is not one.
    pub fn from_json(s: &str) -> Option<BrushPreset> {
        let v: serde_json::Value = serde_json::from_str(s).ok()?;
        let name = v["name"].as_str()?.trim().to_string();
        if name.is_empty() {
            return None;
        }
        let edge = match v["edge"].as_u64()? {
            1 => Edge::Low,
            2 => Edge::Medium,
            3 => Edge::High,
            _ => Edge::Sharp,
        };
        let mode = crate::engine::blend::BlendMode::ALL
            .into_iter()
            .find(|m| Some(m.name()) == v["mode"].as_str())
            .unwrap_or_default();
        let c = v["color"].as_array()?;
        let ch = |i: usize| c.get(i).and_then(|x| x.as_u64()).map(|x| x.min(255) as u8);
        Some(BrushPreset {
            name,
            size: (v["size"].as_u64()? as u32).clamp(*PEN_RANGE.start(), *PEN_RANGE.end()),
            square: v["square"].as_bool().unwrap_or(false),
            edge,
            mode,
            color: [ch(0)?, ch(1)?, ch(2)?],
            effect: v["effect"].clone(),
        })
    }
}

#[cfg(test)]
mod preset_tests {
    use super::*;

    /// UX-179: a saved brush comes back from its settings line as it was;
    /// a damaged line is no brush.
    #[test]
    fn a_saved_brush_round_trips() {
        let p = BrushPreset {
            name: "Fine \"blur\" = soft".into(),
            size: 12,
            square: true,
            edge: Edge::Medium,
            mode: crate::engine::blend::BlendMode::Darken,
            color: [10, 20, 30],
            effect: serde_json::json!({"op": "blur", "params": {"radius": 3.0}}),
        };
        assert_eq!(BrushPreset::from_json(&p.to_json()), Some(p));
        assert_eq!(BrushPreset::from_json("{not json"), None);
        assert_eq!(BrushPreset::from_json(r#"{"name": "", "size": 3}"#), None);
    }
}

/// UX-181: `c` varied by up to `amount` percent in hue (half a turn at
/// 100), saturation and brightness, by `r` in −1..1 for each.
pub fn vary(c: Rgb, amount: [u8; 3], r: [f32; 3]) -> Rgb {
    if amount == [0; 3] {
        return c;
    }
    let [h, s, v] = super::widgets::to_hsv(c);
    let k = |i: usize| amount[i] as f32 / 100.0 * r[i].clamp(-1.0, 1.0);
    super::widgets::from_hsv([
        h + k(0) * 0.5,
        (s + k(1)).clamp(0.0, 1.0),
        (v + k(2)).clamp(0.0, 1.0),
    ])
}

#[cfg(test)]
mod vary_tests {
    use super::*;

    /// UX-181: no variation is the color itself; variation stays within
    /// its range and moves only what it is set for.
    #[test]
    fn vary_moves_only_what_is_set() {
        let c = [200, 80, 40];
        assert_eq!(vary(c, [0; 3], [1.0, 1.0, 1.0]), c);
        let [h, s, v] = crate::ui::widgets::to_hsv(c);
        let only_hue = crate::ui::widgets::to_hsv(vary(c, [40, 0, 0], [1.0, 1.0, 1.0]));
        assert!(
            ((only_hue[0] - h).rem_euclid(1.0) - 0.2).abs() < 0.02,
            "{only_hue:?}"
        );
        assert!((only_hue[1] - s).abs() < 0.02 && (only_hue[2] - v).abs() < 0.02);
        let darker = crate::ui::widgets::to_hsv(vary(c, [0, 0, 50], [0.0, 0.0, -1.0]));
        assert!((darker[2] - (v - 0.5)).abs() < 0.02, "{darker:?}");
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;

    /// UX-266: every tool is in exactly one slot, the slots are few, and a
    /// repeated key cycles the slot.
    #[test]
    fn the_groups_hold_every_tool_once() {
        for t in Tool::ALL {
            let n = GROUPS.iter().filter(|g| g.tools.contains(&t)).count();
            assert_eq!(n, 1, "{}", t.name());
        }
        let total: usize = GROUPS.iter().map(|g| g.tools.len()).sum();
        assert_eq!(total, Tool::ALL.len());
        assert!(GROUPS.len() <= 8);
    }

    #[test]
    fn a_repeated_key_cycles_its_group() {
        // A key of another tool just picks that tool.
        assert_eq!(Tool::Brush.after_key(Tool::Rect, false), Tool::Brush);
        assert_eq!(Tool::Rect.after_key(Tool::Rect, false), Tool::Ellipse);
        assert_eq!(Tool::Object.after_key(Tool::Object, false), Tool::Rect);
        // The web has no Object selection: the cycle skips it.
        assert_eq!(Tool::Wand.after_key(Tool::Wand, true), Tool::Rect);
        assert_eq!(Tool::Wand.after_key(Tool::Wand, false), Tool::Object);
        // A tool alone in its group stays.
        assert_eq!(Tool::Text.after_key(Tool::Text, false), Tool::Text);
    }
}
