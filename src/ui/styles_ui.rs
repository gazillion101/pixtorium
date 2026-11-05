//! The Style section of the Layers panel (docs/requirements/layer-styles.md,
//! L-150 to L-154): which styles the active layer has, and each one's
//! settings.

use eframe::egui::{self, RichText};
use serde_json::{Value, json};

use super::widgets;
use crate::engine::layers::LayerCmd;
use crate::engine::styles::{LayerStyle, StyleKind};
use crate::i18n::{n_, tr};

/// A setting's label.
fn setting_label(key: &str) -> &'static str {
    match key {
        "color" => n_("Color"),
        "blend" => n_("Blend mode"),
        "opacity" => n_("Opacity"),
        "angle" => n_("Angle"),
        "distance" => n_("Distance"),
        "spread" => n_("Spread"),
        "size" => n_("Size"),
        "source" => n_("Source"),
        "style" => n_("Style"),
        "depth" => n_("Depth"),
        "direction" => n_("Direction"),
        "soften" => n_("Soften"),
        "altitude" => n_("Altitude"),
        "highlight_color" => n_("Highlight color"),
        "highlight_opacity" => n_("Highlight opacity"),
        "shadow_color" => n_("Shadow color"),
        "shadow_opacity" => n_("Shadow opacity"),
        "start" => n_("Start color"),
        "end" => n_("End color"),
        "scale" => n_("Scale"),
        "position" => n_("Position"),
        "invert" => n_("Invert"),
        _ => n_("Setting"),
    }
}

/// The choices of a text setting of a style, with their names.
fn choices(kind: StyleKind, key: &str) -> Vec<(&'static str, &'static str)> {
    match (kind, key) {
        (_, "blend") => vec![
            ("normal", n_("Normal")),
            ("multiply", n_("Multiply")),
            ("screen", n_("Screen")),
            ("overlay", n_("Overlay")),
            ("soft_light", n_("Soft light")),
            ("hard_light", n_("Hard light")),
            ("color_dodge", n_("Color dodge")),
            ("color_burn", n_("Color burn")),
            ("darken", n_("Darken")),
            ("lighten", n_("Lighten")),
            ("difference", n_("Difference")),
            ("exclusion", n_("Exclusion")),
        ],
        (_, "source") => vec![("edge", n_("Edge")), ("center", n_("Center"))],
        (_, "direction") => vec![("up", n_("Up")), ("down", n_("Down"))],
        (_, "position") => vec![
            ("outside", n_("Outside")),
            ("inside", n_("Inside")),
            ("center", n_("Center")),
        ],
        (StyleKind::Bevel, "style") => vec![
            ("inner_bevel", n_("Inner bevel")),
            ("outer_bevel", n_("Outer bevel")),
            ("emboss", n_("Emboss")),
            ("pillow_emboss", n_("Pillow emboss")),
        ],
        (_, "style") => vec![("linear", n_("Linear")), ("radial", n_("Radial"))],
        _ => Vec::new(),
    }
}

/// The range of a number setting.
fn range(key: &str) -> std::ops::RangeInclusive<i64> {
    match key {
        "angle" => -180..=180,
        "invert" => 0..=1,
        "altitude" => 0..=90,
        "scale" => 10..=150,
        "opacity" | "highlight_opacity" | "shadow_opacity" | "spread" | "soften" => 0..=100,
        "depth" => 1..=1000,
        _ => 0..=250,
    }
}

fn rgb_of(s: &str) -> [u8; 3] {
    crate::engine::style_draw::parse_color(s, [0, 0, 0])
}

/// One style's settings; returns the style as the person changed it.
fn settings(ui: &mut egui::Ui, style: &LayerStyle) -> Option<LayerStyle> {
    let mut out: Option<LayerStyle> = None;
    let mut keys: Vec<&String> = style.params.keys().collect();
    keys.sort_by_key(|k| style.kind.defaults().keys().position(|d| d == *k));
    egui::Grid::new(("style_settings", style.kind.name()))
        .num_columns(2)
        .show(ui, |ui| {
            for key in keys {
                let value = &style.params[key];
                let label = tr(setting_label(key));
                let name = ui.label(label);
                let id = ui.id().with((style.kind.name(), key.as_str()));
                match value {
                    Value::String(s) if s.starts_with('#') => {
                        let mut c = rgb_of(s);
                        let r = ui.color_edit_button_srgb(&mut c).on_hover_text(label);
                        if r.changed() {
                            let mut n = style.clone();
                            n.params.insert(
                                key.clone(),
                                json!(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])),
                            );
                            out = Some(n);
                        }
                    }
                    Value::String(s) => {
                        let options = choices(style.kind, key);
                        let shown = options
                            .iter()
                            .find(|(v, _)| v == s)
                            .map_or(s.as_str(), |(_, n)| tr(n));
                        let combo = egui::ComboBox::from_id_salt(id)
                            .selected_text(shown)
                            .show_ui(ui, |ui| {
                                for (v, n) in &options {
                                    if ui.selectable_label(v == s, tr(n)).clicked() && v != s {
                                        let mut n = style.clone();
                                        n.params.insert(key.clone(), json!(v));
                                        out = Some(n);
                                    }
                                }
                            })
                            .response;
                        widgets::named_combo(combo, label);
                    }
                    other => {
                        let current = other.as_i64().unwrap_or(0);
                        // The value while it is being dragged: a style
                        // command is one step, made when it is let go.
                        let mut v = ui.data(|d| d.get_temp::<i64>(id)).unwrap_or(current);
                        let r = ui.add(egui::Slider::new(&mut v, range(key)));
                        let r = widgets::named_slider(r, label, v as f64);
                        let _ = name;
                        if r.dragged() {
                            ui.data_mut(|d| d.insert_temp(id, v));
                        } else if r.drag_stopped() || r.changed() {
                            ui.data_mut(|d| d.remove_temp::<i64>(id));
                            if v != current {
                                let mut n = style.clone();
                                n.params.insert(key.clone(), json!(v));
                                out = Some(n);
                            }
                        }
                    }
                }
                ui.end_row();
            }
        });
    out
}

/// The Style menu and the settings of the layer's styles; the layer
/// command the person made.
pub fn section(
    ui: &mut egui::Ui,
    styles: &[LayerStyle],
    can_paste: bool,
) -> (Option<LayerCmd>, bool) {
    let mut cmd = None;
    let mut copy = false;
    ui.menu_button(
        format!("{} {}", egui_phosphor::regular::SPARKLE, tr("Style")),
        |ui| {
            for kind in StyleKind::ALL {
                let has = styles.iter().any(|s| s.kind == kind);
                if ui.checkbox(&mut { has }, tr(kind.title())).clicked() {
                    cmd = Some(if has {
                        LayerCmd::RemoveStyle(kind)
                    } else {
                        LayerCmd::AddStyle(kind)
                    });
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    !styles.is_empty(),
                    egui::Button::new(tr("Clear layer style")),
                )
                .clicked()
            {
                cmd = Some(LayerCmd::ClearStyles);
                ui.close();
            }
            if ui
                .add_enabled(
                    !styles.is_empty(),
                    egui::Button::new(tr("Copy layer style")),
                )
                .clicked()
            {
                copy = true;
                ui.close();
            }
            if ui
                .add_enabled(can_paste, egui::Button::new(tr("Paste layer style")))
                .clicked()
            {
                // The caller puts what was copied in.
                cmd = Some(LayerCmd::PasteStyles(Vec::new()));
                ui.close();
            }
        },
    )
    .response
    .on_hover_text(tr(
        "Shadows, glows, overlays, bevel and stroke that follow the layer's shape",
    ));
    for style in styles {
        let kind = style.kind;
        egui::CollapsingHeader::new(RichText::new(tr(kind.title())).strong())
            .id_salt(("style_header", kind.name()))
            .default_open(false)
            .show(ui, |ui| {
                let mut on = style.enabled;
                if ui.checkbox(&mut on, tr("Show")).changed() {
                    let mut n = style.clone();
                    n.enabled = on;
                    cmd = Some(LayerCmd::EditStyle(n));
                }
                if let Some(n) = settings(ui, style) {
                    cmd = Some(LayerCmd::EditStyle(n));
                }
            });
    }
    (cmd, copy)
}
