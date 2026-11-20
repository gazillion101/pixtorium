//! Text layers in the window: the Text tool places a new one where you
//! click (or edits the active one when you click on it); double-clicking a
//! text layer in the Layers panel edits it. The old text-shaped selection
//! is still there, as an option of the dialog.

use eframe::egui;

use crate::i18n::{n_, tr, tr_args};

/// UX-84: the text-shaped selection, in words.
pub const AS_SELECTION_HELP: &str = n_(
    "Selects the letters' shape instead of adding text: then fill it, paint inside it, or copy the photo through it.",
);

use super::marquee::Combine;
use super::{App, Dialog};
use crate::engine::layers::LayerCmd;
use crate::text::{Align, TextSpec};

/// The Text dialog's state.
pub struct TextEdit {
    pub spec: TextSpec,
    /// Changing the active text layer (else a new one).
    pub editing: bool,
    /// Make a text-shaped selection instead of a layer.
    pub as_selection: bool,
    pub combine: Combine,
    /// The size the dialog opened with, and whether the field has had the
    /// keyboard yet (UX-14, UX-15).
    pub size0: f32,
    pub focused: bool,
}

/// Black or white, whichever contrasts with the picture around (x, y).
pub fn contrasting(img: &crate::core::Image, x: usize, y: usize, around: usize) -> [u8; 3] {
    let m = super::canvas::sample(
        img,
        None,
        x.min(img.w.saturating_sub(1)),
        y.min(img.h.saturating_sub(1)),
        around.clamp(3, 61),
    )
    .unwrap_or([255; 3]);
    let lum = 0.2126 * m[0] as f32 + 0.7152 * m[1] as f32 + 0.0722 * m[2] as f32;
    if lum > 140.0 {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    }
}

/// A size for new text that suits the image: about a twentieth of its
/// shorter side.
pub fn suggested_text_px(w: usize, h: usize) -> f32 {
    ((w.min(h) as f32 / 20.0).round()).clamp(12.0, 400.0)
}

impl App {
    /// The Text tool clicked at `p` (image pixels).
    pub(super) fn text_at(&mut self, p: egui::Pos2, combine: Combine) {
        if self.fonts.is_none() {
            self.fonts = Some(crate::text::available_fonts());
        }
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        // On the active text layer: edit it.
        if let Some(t) = &d.stack.active_layer().text {
            let (x, y, w, h) = crate::text::bounds(t);
            let m = 8.0;
            if p.x >= x as f32 - m
                && p.y >= y as f32 - m
                && p.x <= (x + w) as f32 + m
                && p.y <= (y + h) as f32 + m
            {
                self.dialog = Some(Dialog::TextLayer(TextEdit {
                    size0: t.size,
                    focused: false,
                    spec: t.clone(),
                    editing: true,
                    as_selection: false,
                    combine,
                }));
                return;
            }
        }
        let font = self
            .fonts
            .as_ref()
            .and_then(|f| f.get(self.params.font))
            .filter(|_| self.params.font > 0)
            .map_or(String::new(), |f| f.name.clone());
        let size = if self.params.font_user {
            self.params.font_px
        } else {
            suggested_text_px(d.img.w, d.img.h)
        };
        self.dialog = Some(Dialog::TextLayer(TextEdit {
            size0: size,
            focused: false,
            spec: TextSpec {
                text: self.params.text.clone(),
                font,
                size,
                color: if self.tools.color == super::tools::Tools::default().color {
                    // No color chosen yet: black or white, whichever shows on
                    // the picture around the click (UX-36).
                    contrasting(&d.img, p.x as usize, p.y as usize, size as usize)
                } else {
                    self.tools.color
                },
                x: p.x.round() as i32,
                y: p.y.round() as i32,
                align: Align::Left,
                style: crate::text::Style::default(),
            },
            editing: false,
            as_selection: false,
            combine,
        }));
    }

    /// Edits the text layer at `k` (from the bottom).
    pub(super) fn edit_text_layer(&mut self, k: usize) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let Some(t) = d.stack.layers.get(k).and_then(|l| l.text.clone()) else {
            return;
        };
        if d.stack.active != k {
            self.layer_cmd(LayerCmd::Select(k));
        }
        if self.fonts.is_none() {
            self.fonts = Some(crate::text::available_fonts());
        }
        self.dialog = Some(Dialog::TextLayer(TextEdit {
            size0: t.size,
            focused: false,
            spec: t,
            editing: true,
            as_selection: false,
            combine: Combine::Replace,
        }));
    }

    /// The picture with the text on it, kept up to date as it is typed.
    fn update_text_preview(&mut self, ctx: &egui::Context, spec: &TextSpec) {
        use std::hash::{Hash, Hasher};
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            &spec.text,
            &spec.font,
            spec.size.to_bits(),
            spec.color,
            spec.x,
            spec.y,
            d.id,
            d.version,
        )
            .hash(&mut h);
        (spec.align as u8).hash(&mut h);
        let key = h.finish();
        if self.text_preview.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let mut out = d.composite();
        let cover = crate::text::coverage(spec, out.w, out.h);
        for (p, a) in out.px.iter_mut().zip(&cover.data) {
            if *a > 0 {
                let a = *a as u32;
                for c in 0..3 {
                    p[c] = ((spec.color[c] as u32 * a + p[c] as u32 * (255 - a)) / 255) as u8;
                }
            }
        }
        let out = d.image_for_screen(&out);
        self.text_preview = Some((key, super::image_texture(ctx, "text-preview", &out)));
    }

    pub(super) fn text_layer_dialog(&mut self, ctx: &egui::Context, mut e: TextEdit) {
        if !e.as_selection {
            self.update_text_preview(ctx, &e.spec);
        }
        let fonts = self.fonts.get_or_insert_with(crate::text::available_fonts);
        let mut result = None;
        egui::Modal::new(egui::Id::new("text-layer"))
            .backdrop_color(egui::Color32::from_black_alpha(40))
            .show(ctx, |ui| {
                super::widgets::tall(ui, |ui| {
                    ui.heading(if e.editing { tr("Edit text") } else { tr("Text") });
                    egui::Grid::new("text-layer-grid")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(tr("Font"));
                            let shown = if e.spec.font.is_empty() {
                                fonts.first().map_or(tr("Sans"), |f| f.name.as_str())
                            } else {
                                e.spec.font.as_str()
                            };
                            egui::ComboBox::from_id_salt("text-font")
                                .selected_text(shown)
                                .width(240.0)
                                .show_ui(ui, |ui| {
                                    for (i, f) in fonts.iter().enumerate() {
                                        let name = if i == 0 {
                                            String::new()
                                        } else {
                                            f.name.clone()
                                        };
                                        ui.selectable_value(&mut e.spec.font, name, &f.name);
                                    }
                                });
                            ui.end_row();
                            ui.label(tr("Size"));
                            ui.add(
                                egui::Slider::new(&mut e.spec.size, 8.0..=400.0)
                                    .logarithmic(true)
                                    .suffix(" px")
                                    .fixed_decimals(0),
                            );
                            ui.end_row();
                            if !e.as_selection {
                                ui.label(tr("Color"));
                                ui.color_edit_button_srgb(&mut e.spec.color);
                                ui.end_row();
                                ui.label(tr("Align"));
                                ui.horizontal(|ui| {
                                    for a in Align::ALL {
                                        let label = match a {
                                            Align::Left => tr("Left"),
                                            Align::Center => tr("Center"),
                                            Align::Right => tr("Right"),
                                        };
                                        ui.radio_value(&mut e.spec.align, a, label);
                                    }
                                });
                                ui.end_row();
                                // UX-298: outline, shadow and a plate behind.
                                ui.label(tr("Style"));
                                // (each in the colors that show against the text)
                                let ready = |k: usize| crate::text::Style::ready_for(k, e.spec.color);
                                let current = crate::text::Style::READY
                                    .iter()
                                    .enumerate()
                                    .find(|(k, _)| ready(*k) == e.spec.style)
                                    .map_or(tr("Custom"), |(_, (n, _))| tr(n));
                                let combo = egui::ComboBox::from_id_salt("text-style")
                                    .selected_text(current)
                                    .show_ui(ui, |ui| {
                                        for (k, (name, _)) in crate::text::Style::READY.iter().enumerate() {
                                            let st = crate::text::Style::ready_for(k, e.spec.color);
                                            if ui.selectable_label(e.spec.style == st, tr(name)).clicked() {
                                                e.spec.style = st;
                                            }
                                        }
                                    });
                                super::widgets::named_combo(combo.response, tr("Text style"));
                                ui.end_row();
                                ui.label(tr("Position"));
                                ui.horizontal(|ui| {
                                    ui.add(egui::DragValue::new(&mut e.spec.x).prefix("x "));
                                    ui.add(egui::DragValue::new(&mut e.spec.y).prefix("y "));
                                });
                                ui.end_row();
                            }
                        });
                    // UX-298: the parts of a style, out of the way until wanted
                    // (the dialog must fit a short window with its OK in sight).
                    if !e.as_selection {
                        egui::CollapsingHeader::new(tr("Style details"))
                            .id_salt("text-style-details")
                            .default_open(false)
                            .show(ui, |ui| {
                                egui::Grid::new("text-style-grid")
                                    .num_columns(2)
                                    .spacing([12.0, 6.0])
                                    .show(ui, |ui| {
                                    let st = &mut e.spec.style;
                                    for (name, value, max, color) in [
                                        (tr("Outline"), &mut st.outline, 30u8, Some(&mut st.outline_color)),
                                        (tr("Shadow"), &mut st.shadow, 100, None),
                                        (tr("Background"), &mut st.plate, 100, Some(&mut st.plate_color)),
                                    ] {
                                        let l = ui.label(name);
                                        ui.horizontal(|ui| {
                                            ui.add(egui::Slider::new(value, 0..=max).suffix("%"))
                                                .labelled_by(l.id);
                                            if let Some(c) = color {
                                                ui.color_edit_button_srgb(c)
                                                    .on_hover_text(tr("Color"));
                                            }
                                        });
                                        ui.end_row();
                                    }
                                    });
                            });
                    }
                    // #676: on the web a script's font is fetched once the
                    // text has its letters (the desktop has them all).
                    crate::fonts::want_for(&e.spec.text, ui.ctx());
                    // UX-90: say so before the letters come out as boxes.
                    let missing = crate::text::missing_letters(&e.spec.text, &e.spec.font);
                    if !missing.is_empty() {
                        let some: String = missing.iter().take(8).collect();
                        ui.scope(|ui| {
                            ui.set_max_width(340.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(tr_args(
                                        "This font has no letters for {some}: they would show as empty boxes. Choose another font for them.",
                                        &[("some", &some)],
                                    ))
                                    .color(egui::Color32::from_rgb(220, 120, 60)),
                                )
                                .wrap(),
                            );
                        });
                    }
                    let mut field = egui::TextEdit::multiline(&mut e.spec.text)
                        .desired_rows(3)
                        .desired_width(340.0)
                        .hint_text(tr("Text"))
                        .show(ui);
                    // The words are ready to be typed over (UX-15).
                    if !e.focused {
                        e.focused = true;
                        field.response.request_focus();
                        let end = e.spec.text.chars().count();
                        field
                            .state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(end),
                            )));
                        field.state.store(ui.ctx(), field.response.id);
                    }
                    if !e.editing {
                        ui.checkbox(&mut e.as_selection, tr("Make a text-shaped selection instead"));
                        // UX-84: what it changes.
                        // As wide as the field, so the window keeps its size.
                        ui.scope(|ui| {
                            ui.set_max_width(340.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(tr(AS_SELECTION_HELP)).small().weak(),
                                )
                                .wrap(),
                            );
                        });
                    }
                });
                // UX-298: OK and Cancel stay in sight, below what scrolls.
                ui.horizontal(|ui| {
                    let ok = !e.spec.text.trim().is_empty();
                    if ui.add_enabled(ok, egui::Button::new(tr("OK"))).clicked() {
                        result = Some(true);
                    }
                    if ui.button(tr("Cancel")).clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        result = Some(false);
                    }
                });
            });
        if result.is_some() || e.as_selection {
            self.text_preview = None;
        }
        match result {
            Some(true) => {
                // Remembered for the next text.
                self.params.text = e.spec.text.clone();
                self.params.font_px = e.spec.size;
                self.params.font_user |= (e.spec.size - e.size0).abs() > 0.5;
                if let Some(i) = fonts.iter().position(|f| f.name == e.spec.font) {
                    self.params.font = i;
                } else if e.spec.font.is_empty() {
                    self.params.font = 0;
                }
                if e.as_selection {
                    let at = egui::pos2(e.spec.x as f32, e.spec.y as f32 + e.spec.size);
                    self.text_selection(at, e.combine, &e.spec);
                } else if e.editing {
                    self.layer_cmd(LayerCmd::SetText(e.spec));
                } else {
                    self.layer_cmd(LayerCmd::NewText(e.spec));
                    self.panel.tab = super::shell::DockTab::Layers;
                }
            }
            Some(false) => {}
            None => self.dialog = Some(Dialog::TextLayer(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{contrasting, suggested_text_px};

    #[test]
    fn text_is_black_on_light_and_white_on_dark() {
        let light = crate::core::Image::new(50, 50, [230, 230, 220]);
        let dark = crate::core::Image::new(50, 50, [20, 30, 60]);
        assert_eq!(contrasting(&light, 25, 25, 30), [0, 0, 0]);
        assert_eq!(contrasting(&dark, 25, 25, 30), [255, 255, 255]);
    }

    #[test]
    fn new_text_suits_the_image() {
        assert_eq!(suggested_text_px(3840, 2560), 128.0);
        assert_eq!(suggested_text_px(640, 480), 24.0);
        assert_eq!(suggested_text_px(100, 100), 12.0);
        assert_eq!(suggested_text_px(20000, 20000), 400.0);
    }
}
