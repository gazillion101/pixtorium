//! Layer styles (docs/requirements/layer-styles.md, L-130 to L-136): effects
//! drawn from a layer's shape and kept on the layer, editable. A layer has
//! up to nine, one of each kind. The formal spec (`spec/Layers.agda`) knows
//! how many a layer has; the settings are here, and unit-tested.

use serde_json::{Map, Value, json};

/// The kinds of layer style, in the order they are drawn from the back
/// (L-ordering in the requirement): shadows and glows behind, then the
/// layer, overlays on it, and the interior effects over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleKind {
    DropShadow,
    OuterGlow,
    ColorOverlay,
    GradientOverlay,
    InnerShadow,
    Satin,
    InnerGlow,
    Bevel,
    Stroke,
}

impl StyleKind {
    /// All nine (L-130, L-131).
    pub const ALL: [StyleKind; 9] = [
        StyleKind::DropShadow,
        StyleKind::OuterGlow,
        StyleKind::ColorOverlay,
        StyleKind::GradientOverlay,
        StyleKind::InnerShadow,
        StyleKind::Satin,
        StyleKind::InnerGlow,
        StyleKind::Bevel,
        StyleKind::Stroke,
    ];

    /// The name agents and files use.
    pub fn name(self) -> &'static str {
        match self {
            StyleKind::DropShadow => "drop_shadow",
            StyleKind::OuterGlow => "outer_glow",
            StyleKind::ColorOverlay => "color_overlay",
            StyleKind::GradientOverlay => "gradient_overlay",
            StyleKind::InnerShadow => "inner_shadow",
            StyleKind::InnerGlow => "inner_glow",
            StyleKind::Bevel => "bevel_emboss",
            StyleKind::Satin => "satin",
            StyleKind::Stroke => "stroke",
        }
    }

    pub fn from_name(name: &str) -> Option<StyleKind> {
        StyleKind::ALL.into_iter().find(|k| k.name() == name)
    }

    /// The title the interface shows (translated where it is shown).
    pub fn title(self) -> &'static str {
        use crate::i18n::n_;
        match self {
            StyleKind::DropShadow => n_("Drop shadow"),
            StyleKind::OuterGlow => n_("Outer glow"),
            StyleKind::ColorOverlay => n_("Color overlay"),
            StyleKind::GradientOverlay => n_("Gradient overlay"),
            StyleKind::InnerShadow => n_("Inner shadow"),
            StyleKind::InnerGlow => n_("Inner glow"),
            StyleKind::Bevel => n_("Bevel & emboss"),
            StyleKind::Satin => n_("Satin"),
            StyleKind::Stroke => n_("Stroke"),
        }
    }

    /// The settings a new style of this kind starts with (Photoshop's
    /// defaults, where it has them): colors as `#rrggbb`, sizes in pixels,
    /// angles in degrees, opacities in percent.
    pub fn defaults(self) -> Map<String, Value> {
        let v = match self {
            StyleKind::DropShadow | StyleKind::InnerShadow => json!({
                "color": "#000000", "blend": "multiply", "opacity": 75,
                "angle": 120, "distance": 5, "spread": 0, "size": 5,
            }),
            StyleKind::OuterGlow | StyleKind::InnerGlow => json!({
                "color": "#ffffbe", "blend": "screen", "opacity": 75,
                "spread": 0, "size": 5, "source": "edge",
            }),
            StyleKind::Bevel => json!({
                "style": "inner_bevel", "depth": 100, "direction": "up",
                "size": 5, "soften": 0, "angle": 120, "altitude": 30,
                "highlight_color": "#ffffff", "highlight_opacity": 75,
                "shadow_color": "#000000", "shadow_opacity": 75,
            }),
            StyleKind::Satin => json!({
                "color": "#000000", "blend": "multiply", "opacity": 50,
                "angle": 19, "distance": 11, "size": 14, "invert": 1,
            }),
            StyleKind::Stroke => json!({
                "color": "#ff0000", "blend": "normal", "opacity": 100,
                "size": 3, "position": "outside",
            }),
            StyleKind::ColorOverlay => json!({
                "color": "#ff0000", "blend": "normal", "opacity": 100,
            }),
            StyleKind::GradientOverlay => json!({
                "start": "#000000", "end": "#ffffff", "style": "linear",
                "angle": 90, "scale": 100, "blend": "normal", "opacity": 100,
            }),
        };
        match v {
            Value::Object(m) => m,
            _ => Map::new(),
        }
    }
}

/// One layer style: its kind, whether it is shown, and its settings.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerStyle {
    pub kind: StyleKind,
    /// L-142: switched off, it is not drawn but keeps its settings.
    pub enabled: bool,
    pub params: Map<String, Value>,
}

impl LayerStyle {
    /// A new style of `kind` with its default settings, shown.
    pub fn new(kind: StyleKind) -> LayerStyle {
        LayerStyle {
            kind,
            enabled: true,
            params: kind.defaults(),
        }
    }

    /// The settings as JSON (for agents, macros and files).
    pub fn to_json(&self) -> Value {
        json!({"kind": self.kind.name(), "enabled": self.enabled, "settings": self.params})
    }

    /// The reverse of [`to_json`](Self::to_json): the kind's defaults with
    /// the stated settings on top; `None` for an unknown kind.
    pub fn from_json(v: &Value) -> Option<LayerStyle> {
        let kind = StyleKind::from_name(v.get("kind")?.as_str()?)?;
        let mut style = LayerStyle::new(kind);
        if let Some(e) = v.get("enabled").and_then(Value::as_bool) {
            style.enabled = e;
        }
        if let Some(s) = v.get("settings").and_then(Value::as_object) {
            for (k, val) in s {
                style.params.insert(k.clone(), val.clone());
            }
        }
        Some(style)
    }
}

/// A layer's styles as JSON (for files and for passing between threads).
pub fn list_to_json(styles: &[LayerStyle]) -> Value {
    Value::Array(styles.iter().map(LayerStyle::to_json).collect())
}

/// The reverse: the styles it holds, one of each kind in drawing order;
/// anything unreadable is left out.
pub fn list_from_json(v: &Value) -> Vec<LayerStyle> {
    let all: Vec<LayerStyle> = v
        .as_array()
        .map(|a| a.iter().filter_map(LayerStyle::from_json).collect())
        .unwrap_or_default();
    one_of_each(&all)
}

/// The styles in the order the kinds are drawn in.
pub fn in_drawing_order(styles: &mut [LayerStyle]) {
    styles.sort_by_key(|s| StyleKind::ALL.iter().position(|k| *k == s.kind));
}

/// `styles` with one of each kind (the last of a kind wins), in drawing
/// order: what a layer can hold (L-130).
pub fn one_of_each(styles: &[LayerStyle]) -> Vec<LayerStyle> {
    let mut out: Vec<LayerStyle> = Vec::new();
    for s in styles {
        match out.iter_mut().find(|o| o.kind == s.kind) {
            Some(o) => *o = s.clone(),
            None => out.push(s.clone()),
        }
    }
    in_drawing_order(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// There are nine kinds, each with a name that finds it again and
    /// settings of its own.
    #[test]
    fn the_nine_kinds_have_names_and_settings() {
        assert_eq!(StyleKind::ALL.len(), 9);
        let mut names: Vec<&str> = StyleKind::ALL.iter().map(|k| k.name()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 9, "names are distinct");
        for k in StyleKind::ALL {
            assert_eq!(StyleKind::from_name(k.name()), Some(k));
            assert!(!k.defaults().is_empty(), "{k:?} has settings");
        }
        assert_eq!(StyleKind::from_name("nonsense"), None);
    }

    /// A layer's list survives its JSON; junk and repeats are dropped.
    #[test]
    fn a_list_round_trips_and_ignores_junk() {
        let mut shadow = LayerStyle::new(StyleKind::DropShadow);
        shadow.enabled = false;
        let list = vec![shadow, LayerStyle::new(StyleKind::Stroke)];
        assert_eq!(list_from_json(&list_to_json(&list)), list);
        let junk = json!([{"kind": "stroke"}, 5, {"kind": "nope"}, {"kind": "stroke", "settings": {"size": 9}}]);
        let got = list_from_json(&junk);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].params["size"], json!(9), "the last of a kind wins");
        assert!(list_from_json(&json!("x")).is_empty());
    }

    /// A style survives its JSON, and the reading fills in what is missing.
    #[test]
    fn a_style_round_trips_through_json() {
        let mut s = LayerStyle::new(StyleKind::DropShadow);
        s.params.insert("distance".into(), json!(12));
        s.enabled = false;
        let back = LayerStyle::from_json(&s.to_json()).unwrap();
        assert_eq!(back, s);
        // Only the kind: the defaults.
        let d = LayerStyle::from_json(&json!({"kind": "stroke"})).unwrap();
        assert_eq!(d, LayerStyle::new(StyleKind::Stroke));
        assert!(LayerStyle::from_json(&json!({"kind": "bogus"})).is_none());
        assert!(LayerStyle::from_json(&json!({})).is_none());
    }

    /// The order the kinds are drawn in: shadows and glows behind the layer,
    /// the interior effects and the stroke over it.
    #[test]
    fn the_kinds_are_listed_in_drawing_order() {
        let at = |k| StyleKind::ALL.iter().position(|x| *x == k).unwrap();
        assert!(at(StyleKind::DropShadow) < at(StyleKind::OuterGlow));
        assert!(at(StyleKind::OuterGlow) < at(StyleKind::ColorOverlay));
        assert!(at(StyleKind::GradientOverlay) < at(StyleKind::InnerShadow));
        assert!(at(StyleKind::Bevel) < at(StyleKind::Stroke));
    }
    use crate::core::Image;
    use crate::engine::layers::{LayerCmd, Locks, Stack};

    fn stack() -> Stack {
        Stack::new(Image::new(8, 6, [90, 120, 150]))
    }

    fn kinds(st: &Stack) -> Vec<StyleKind> {
        st.active_layer().styles.iter().map(|s| s.kind).collect()
    }

    /// L-131: styles are added one of each kind, up to nine, in the order
    /// they are drawn in; a kind the layer has is not added twice.
    #[test]
    fn a_layer_gets_one_style_of_each_kind_up_to_nine() {
        let mut st = stack();
        // Added in a scrambled order, kept in drawing order.
        for k in [StyleKind::Stroke, StyleKind::DropShadow, StyleKind::Bevel] {
            assert_eq!(st.apply_cmd(&LayerCmd::AddStyle(k), None), Ok(true));
        }
        assert_eq!(
            kinds(&st),
            vec![StyleKind::DropShadow, StyleKind::Bevel, StyleKind::Stroke]
        );
        assert!(
            st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Bevel), None)
                .is_err(),
            "not twice"
        );
        for k in StyleKind::ALL {
            let _ = st.apply_cmd(&LayerCmd::AddStyle(k), None);
        }
        assert_eq!(kinds(&st), StyleKind::ALL.to_vec(), "all nine, in order");
        // At nine nothing more can be added: every kind is there.
        assert!(
            st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Stroke), None)
                .is_err()
        );
        assert_eq!(st.active_layer().styles.len(), 9);
    }

    /// L-130: an adjustment layer has no styles, and the commands do nothing
    /// on it.
    #[test]
    fn an_adjustment_layer_has_no_styles() {
        let mut st = stack();
        let op = crate::engine::catalog::find("invert").unwrap();
        st.apply_cmd(
            &LayerCmd::AddAdjustment {
                op: op.name,
                params: Default::default(),
            },
            None,
        )
        .unwrap();
        assert!(st.active_layer().is_adjustment());
        let style = LayerStyle::new(StyleKind::DropShadow);
        for cmd in [
            LayerCmd::AddStyle(StyleKind::DropShadow),
            LayerCmd::EditStyle(style.clone()),
            LayerCmd::RemoveStyle(StyleKind::DropShadow),
            LayerCmd::ClearStyles,
            LayerCmd::PasteStyles(vec![style.clone()]),
        ] {
            assert!(st.apply_cmd(&cmd, None).is_err(), "{cmd:?}");
        }
        assert!(st.active_layer().styles.is_empty());
    }

    /// L-18: Lock all refuses all five; the other locks do not.
    #[test]
    fn lock_all_refuses_the_style_commands() {
        let mut st = stack();
        st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Stroke), None)
            .unwrap();
        st.active_layer_mut().lock = Locks {
            all: true,
            ..Locks::default()
        };
        let style = LayerStyle::new(StyleKind::Stroke);
        for cmd in [
            LayerCmd::AddStyle(StyleKind::DropShadow),
            LayerCmd::EditStyle(style.clone()),
            LayerCmd::RemoveStyle(StyleKind::Stroke),
            LayerCmd::ClearStyles,
            LayerCmd::PasteStyles(vec![]),
        ] {
            assert!(st.apply_cmd(&cmd, None).is_err(), "{cmd:?}");
        }
        assert_eq!(kinds(&st), vec![StyleKind::Stroke]);
        // Transparency, pixels and position locks leave styles alone.
        st.active_layer_mut().lock = Locks {
            alpha: true,
            image: true,
            position: true,
            all: false,
        };
        assert_eq!(
            st.apply_cmd(&LayerCmd::AddStyle(StyleKind::DropShadow), None),
            Ok(true)
        );
    }

    /// L-132: a change is a change only if the style differs afterwards, and
    /// needs the style.
    #[test]
    fn changing_a_style_changes_only_what_differs() {
        let mut st = stack();
        assert!(
            st.apply_cmd(
                &LayerCmd::EditStyle(LayerStyle::new(StyleKind::Stroke)),
                None
            )
            .is_err(),
            "needs the style"
        );
        st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Stroke), None)
            .unwrap();
        let same = LayerStyle::new(StyleKind::Stroke);
        assert_eq!(
            st.apply_cmd(&LayerCmd::EditStyle(same.clone()), None),
            Ok(false)
        );
        let mut wider = same.clone();
        wider.params.insert("size".into(), json!(9));
        assert_eq!(
            st.apply_cmd(&LayerCmd::EditStyle(wider.clone()), None),
            Ok(true)
        );
        assert_eq!(st.active_layer().styles[0], wider);
        // Switching it off is a change too, and keeps the settings.
        let mut off = wider.clone();
        off.enabled = false;
        assert_eq!(st.apply_cmd(&LayerCmd::EditStyle(off), None), Ok(true));
        assert_eq!(st.active_layer().styles[0].params["size"], json!(9));
        assert!(!st.active_layer().styles[0].enabled);
        assert_eq!(
            st.active_layer().styles.len(),
            1,
            "an off style still counts (L-142)"
        );
    }

    /// L-133, L-134: remove and clear.
    #[test]
    fn removing_and_clearing() {
        let mut st = stack();
        assert!(
            st.apply_cmd(&LayerCmd::RemoveStyle(StyleKind::Bevel), None)
                .is_err(),
            "none to remove"
        );
        assert_eq!(
            st.apply_cmd(&LayerCmd::ClearStyles, None),
            Ok(false),
            "clearing none changes nothing"
        );
        for k in [StyleKind::Bevel, StyleKind::Stroke, StyleKind::InnerGlow] {
            st.apply_cmd(&LayerCmd::AddStyle(k), None).unwrap();
        }
        assert_eq!(
            st.apply_cmd(&LayerCmd::RemoveStyle(StyleKind::Stroke), None),
            Ok(true)
        );
        assert_eq!(kinds(&st), vec![StyleKind::InnerGlow, StyleKind::Bevel]);
        assert!(
            st.apply_cmd(&LayerCmd::RemoveStyle(StyleKind::Stroke), None)
                .is_err(),
            "already off"
        );
        assert_eq!(st.apply_cmd(&LayerCmd::ClearStyles, None), Ok(true));
        assert!(st.active_layer().styles.is_empty());
    }

    /// L-135: pasting gives the layer the copied styles, one of each kind
    /// in drawing order; it is a change iff they differ.
    #[test]
    fn pasting_replaces_the_styles() {
        let mut st = stack();
        let mut big = LayerStyle::new(StyleKind::DropShadow);
        big.params.insert("distance".into(), json!(20));
        let copied = vec![
            LayerStyle::new(StyleKind::Stroke),
            LayerStyle::new(StyleKind::DropShadow),
            big.clone(), // a second drop shadow: the last wins
        ];
        assert_eq!(
            st.apply_cmd(&LayerCmd::PasteStyles(copied.clone()), None),
            Ok(true)
        );
        assert_eq!(kinds(&st), vec![StyleKind::DropShadow, StyleKind::Stroke]);
        assert_eq!(st.active_layer().styles[0], big);
        // The same again: nothing changes.
        assert_eq!(
            st.apply_cmd(&LayerCmd::PasteStyles(copied), None),
            Ok(false)
        );
        // An empty copy takes them all off.
        assert_eq!(st.apply_cmd(&LayerCmd::PasteStyles(vec![]), None), Ok(true));
        assert!(st.active_layer().styles.is_empty());
    }

    /// L-136: duplicate keeps the styles; merge down and flatten draw them
    /// in (the result has none); a new layer has none; ungroup drops the
    /// group's own.
    #[test]
    fn what_the_other_commands_do_to_styles() {
        // Duplicate.
        let mut st = stack();
        st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Bevel), None)
            .unwrap();
        st.apply_cmd(&LayerCmd::Duplicate, None).unwrap();
        assert_eq!(st.layers.len(), 2);
        assert_eq!(st.layers[0].styles, st.layers[1].styles);
        assert_eq!(st.layers[1].styles.len(), 1);
        // Merge down: the merged layer has none.
        st.apply_cmd(&LayerCmd::MergeDown, None).unwrap();
        assert_eq!(st.layers.len(), 1);
        assert!(
            st.layers[0].styles.is_empty(),
            "styles drawn into the pixels"
        );
        // Flatten.
        let mut st = stack();
        st.apply_cmd(&LayerCmd::New, None).unwrap();
        st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Stroke), None)
            .unwrap();
        st.apply_cmd(&LayerCmd::Flatten, None).unwrap();
        assert_eq!(st.layers.len(), 1);
        assert!(st.layers[0].styles.is_empty());
        // A new layer starts with none, even above a styled one.
        let mut st = stack();
        st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Stroke), None)
            .unwrap();
        st.apply_cmd(&LayerCmd::New, None).unwrap();
        assert!(st.active_layer().styles.is_empty());
        // Ungroup drops the group's styles; its layers keep theirs.
        let mut st = stack();
        st.apply_cmd(&LayerCmd::AddStyle(StyleKind::DropShadow), None)
            .unwrap();
        st.apply_cmd(&LayerCmd::Group, None).unwrap();
        assert!(st.active_layer().is_group());
        st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Stroke), None)
            .unwrap();
        st.apply_cmd(&LayerCmd::Ungroup, None).unwrap();
        assert!(st.layers.iter().all(|l| !l.is_group()));
        assert_eq!(st.layers[0].styles.len(), 1, "the layer keeps its own");
        assert_eq!(st.layers[0].styles[0].kind, StyleKind::DropShadow);
    }

    /// Painting on the layer (the picture checked out for editing) keeps its
    /// styles.
    #[test]
    fn painting_keeps_the_styles() {
        let mut st = stack();
        st.apply_cmd(&LayerCmd::AddStyle(StyleKind::Stroke), None)
            .unwrap();
        let mut painted = st.active_pixels().unwrap().clone();
        painted.set(0, 0, [1, 2, 3]);
        let after = st.with_active_pixels(painted);
        assert_eq!(after.active_layer().styles.len(), 1);
    }

    /// A group can have styles too (L-130).
    #[test]
    fn a_group_can_have_styles() {
        let mut st = stack();
        st.apply_cmd(&LayerCmd::Group, None).unwrap();
        assert_eq!(
            st.apply_cmd(&LayerCmd::AddStyle(StyleKind::OuterGlow), None),
            Ok(true)
        );
        assert_eq!(kinds(&st), vec![StyleKind::OuterGlow]);
    }

    /// Every one is a History step that Undo takes back and Redo brings
    /// again, through the engine's document.
    #[test]
    fn style_commands_are_undoable_history_steps() {
        let mut doc = crate::engine::Document::new(Image::new(8, 6, [90, 120, 150]), None);
        doc.layer(&LayerCmd::AddStyle(StyleKind::DropShadow))
            .unwrap();
        doc.layer(&LayerCmd::AddStyle(StyleKind::Stroke)).unwrap();
        assert_eq!(doc.history.len(), 2);
        // A command that changes nothing is no step (L-3).
        let _ = doc.layer(&LayerCmd::ClearStyles);
        assert_eq!(doc.history.len(), 3);
        let _ = doc.layer(&LayerCmd::PasteStyles(vec![]));
        assert_eq!(doc.history.len(), 3, "pasting nothing onto none is no step");
        doc.undo();
        assert_eq!(doc.stack.active_layer().styles.len(), 2, "clear undone");
        doc.undo();
        assert_eq!(doc.stack.active_layer().styles.len(), 1);
        doc.undo();
        assert!(doc.stack.active_layer().styles.is_empty());
    }
    /// A stack with a white 10x10 square on a black 40x40 picture, as a
    /// separate layer that has the given styles.
    fn square_stack(styles: Vec<LayerStyle>) -> Stack {
        let mut st = Stack::new(Image::new(40, 40, [0, 0, 0]));
        let mut sq = Image::new(40, 40, [255, 255, 255]);
        let mut cover = crate::core::Mask::empty(40, 40);
        for y in 15..25 {
            for x in 15..25 {
                cover.data[y * 40 + x] = 255;
            }
        }
        sq.px.iter_mut().for_each(|p| *p = [255, 255, 255]);
        st.paste_layer(sq, cover);
        st.active_layer_mut().styles = styles;
        st
    }

    fn red_shadow() -> LayerStyle {
        let mut s = LayerStyle::new(StyleKind::DropShadow);
        s.params.insert("color".into(), json!("#ff0000"));
        s.params.insert("blend".into(), json!("normal"));
        s.params.insert("opacity".into(), json!(100));
        s.params.insert("angle".into(), json!(135));
        s.params.insert("distance".into(), json!(6));
        s.params.insert("size".into(), json!(0));
        s
    }

    /// L-140: a shadow shows in the picture where the layer is not; the
    /// layer's own pixels are as they were.
    #[test]
    fn a_style_shows_in_the_composite() {
        let plain = square_stack(vec![]).flattened();
        let styled = square_stack(vec![red_shadow()]).flattened();
        assert_eq!(plain.get(27, 27), [0, 0, 0]);
        assert_eq!(styled.get(27, 27), [255, 0, 0], "the shadow, lower right");
        assert_eq!(styled.get(20, 20), [255, 255, 255], "the layer on top");
        assert_eq!(styled.get(5, 5), [0, 0, 0], "untouched elsewhere");
    }

    /// L-140: a style blends with what is below the layer in its own mode,
    /// as Photoshop draws it: a gray shadow in Screen lightens a gray
    /// background instead of painting gray over it.
    #[test]
    fn a_style_blends_with_what_is_below() {
        let mut st = Stack::new(Image::new(40, 40, [128, 128, 128]));
        let mut sq = Image::new(40, 40, [255, 255, 255]);
        let mut cover = crate::core::Mask::empty(40, 40);
        for y in 15..25 {
            for x in 15..25 {
                cover.data[y * 40 + x] = 255;
            }
        }
        sq.px.iter_mut().for_each(|p| *p = [255, 255, 255]);
        st.paste_layer(sq, cover);
        let mut s = red_shadow();
        s.params.insert("color".into(), json!("#808080"));
        s.params.insert("blend".into(), json!("screen"));
        st.active_layer_mut().styles = vec![s];
        let p = st.flattened().get(27, 27);
        // Screen of 0.5 over 0.5: 0.75.
        assert!((185..=197).contains(&p[0]), "{p:?}");
    }

    /// L-140: a clipped layer clips its styles too: a shadow of a layer
    /// clipped to a base shows only where the base is.
    #[test]
    fn a_clipped_layer_clips_its_styles() {
        let mut st = Stack::new(Image::new(40, 40, [0, 0, 0]));
        // The base: the left half, white.
        let mut base = crate::core::Mask::empty(40, 40);
        for y in 0..40 {
            for x in 0..20 {
                base.data[y * 40 + x] = 255;
            }
        }
        st.paste_layer(Image::new(40, 40, [255, 255, 255]), base);
        // Clipped to it: a square with a red shadow 8 to its right, across
        // the base's edge.
        let mut cover = crate::core::Mask::empty(40, 40);
        for y in 10..20 {
            for x in 8..16 {
                cover.data[y * 40 + x] = 255;
            }
        }
        st.paste_layer(Image::new(40, 40, [0, 0, 255]), cover);
        st.active_layer_mut().clipped = true;
        let mut s = red_shadow();
        s.params.insert("angle".into(), json!(180));
        s.params.insert("distance".into(), json!(8));
        st.active_layer_mut().styles = vec![s];
        let out = st.flattened();
        // The shadow lies at x 16..24: on the base up to 20, red.
        assert_eq!(out.get(18, 15), [255, 0, 0], "on the base");
        // Past the base's edge it does not show (the background is black).
        assert_eq!(out.get(22, 15), [0, 0, 0], "clipped off the base");
    }

    /// L-140: a base's interior effects go over the layers clipped to it:
    /// its color overlay tints what is painted inside it, and its shadow
    /// stays under.
    #[test]
    fn a_bases_overlay_tints_its_clipped_layers() {
        let mut st = Stack::new(Image::new(40, 40, [0, 0, 0]));
        // The base: the left half, white, with a red overlay.
        let mut base = crate::core::Mask::empty(40, 40);
        for y in 0..40 {
            for x in 0..20 {
                base.data[y * 40 + x] = 255;
            }
        }
        st.paste_layer(Image::new(40, 40, [255, 255, 255]), base);
        let mut shadow = red_shadow();
        shadow.params.insert("color".into(), json!("#00ff00"));
        shadow.params.insert("angle".into(), json!(180));
        shadow.params.insert("distance".into(), json!(8));
        st.active_layer_mut().styles = vec![LayerStyle::new(StyleKind::ColorOverlay), shadow];
        // Clipped to it: a blue square across the base's edge.
        let mut cover = crate::core::Mask::empty(40, 40);
        for y in 10..20 {
            for x in 12..28 {
                cover.data[y * 40 + x] = 255;
            }
        }
        st.paste_layer(Image::new(40, 40, [0, 0, 255]), cover);
        st.active_layer_mut().clipped = true;
        let out = st.flattened();
        assert_eq!(
            out.get(15, 15),
            [255, 0, 0],
            "the overlay over the clipped layer"
        );
        assert_eq!(out.get(5, 5), [255, 0, 0], "the overlay on the base");
        assert_eq!(
            out.get(24, 15),
            [0, 255, 0],
            "the shadow, under, off the base"
        );
        assert_eq!(out.get(35, 15), [0, 0, 0], "nothing past the shadow");
        // Without the overlay the clipped layer shows.
        st.layers[1].styles[0].enabled = false;
        assert_eq!(st.flattened().get(15, 15), [0, 0, 255]);
    }

    /// L-142: an off style draws nothing but keeps its place.
    #[test]
    fn an_off_style_is_not_drawn() {
        let mut s = red_shadow();
        s.enabled = false;
        let st = square_stack(vec![s]);
        assert_eq!(st.flattened().get(27, 27), [0, 0, 0]);
        assert_eq!(st.active_layer().styles.len(), 1);
    }

    /// L-143: the layer's opacity fades its styles with it, and a hidden
    /// layer draws none.
    #[test]
    fn opacity_and_visibility_apply_to_the_styles() {
        let mut st = square_stack(vec![red_shadow()]);
        st.active_layer_mut().opacity = 50;
        let p = st.flattened().get(27, 27);
        assert!((120..=135).contains(&p[0]) && p[1] == 0, "half red: {p:?}");
        st.active_layer_mut().opacity = 100;
        st.active_layer_mut().visible = false;
        assert_eq!(st.flattened().get(27, 27), [0, 0, 0]);
    }

    /// Merge down bakes the styles into the pixels (L-136).
    #[test]
    fn merging_down_keeps_how_it_looks() {
        let mut st = square_stack(vec![red_shadow()]);
        let before = st.flattened();
        st.merge_down();
        assert!(st.layers[0].styles.is_empty());
        assert_eq!(st.flattened(), before);
    }
}
