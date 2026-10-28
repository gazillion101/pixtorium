//! File › New collage…: several of the open pictures laid out in a template
//! on a new canvas, each on a layer of its own (UX-299).

use eframe::egui::{self, RichText, vec2};

use super::{App, Dialog, widgets};
use crate::core::Image;
use crate::engine::collage::{self, LAYOUTS, SIZES, Spec};
use crate::i18n::{tr, tr_args};

/// The window's state: what to make, and which open pictures go in.
#[derive(Clone)]
pub struct State {
    pub spec: Spec,
    /// The open pictures, in tab order: the document's id, its name, and
    /// whether it is in.
    pub pictures: Vec<(u64, String, bool)>,
}

impl App {
    /// File › New collage…
    pub(super) fn open_collage(&mut self) {
        if self.docs.is_empty() {
            return;
        }
        let pictures = self
            .docs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                (
                    d.id,
                    d.name.clone(),
                    i == self.active || self.docs.len() <= 9,
                )
            })
            .collect();
        // The active picture first, so "a collage of this" has it.
        let mut st = State {
            spec: Spec::default(),
            pictures,
        };
        st.spec.layout = match self.docs.len() {
            1 => 0,
            2 => 0,
            3 => 2,
            4 => 4,
            _ => 5,
        };
        self.dialog = Some(Dialog::Collage(Box::new(st)));
    }

    pub(super) fn collage_dialog(&mut self, ctx: &egui::Context, mut st: Box<State>) {
        let mut result = None;
        egui::Modal::new(egui::Id::new("collage")).show(ctx, |ui| {
            super::widgets::fit_narrow(ui, ctx);
            widgets::tall(ui, |ui| {
                ui.heading(tr("New collage"));
                ui.label(
                    RichText::new(tr(
                        "Open pictures laid out in a template, each on its own layer. The pictures stay as they are.",
                    ))
                    .weak(),
                );
                ui.add_space(6.0);
                // The templates, drawn.
                ui.label(tr("Layout"));
                ui.horizontal_wrapped(|ui| {
                    for (k, l) in LAYOUTS.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(vec2(52.0, 40.0), egui::Sense::click());
                        let on = st.spec.layout == k;
                        let vis = ui.visuals();
                        ui.painter().rect_filled(rect, 4.0, vis.faint_bg_color);
                        if on {
                            ui.painter().rect_stroke(
                                rect,
                                4.0,
                                egui::Stroke::new(2.0, widgets::ACCENT),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let inner = rect.shrink(5.0);
                        for c in l.cells {
                            let cell = egui::Rect::from_min_size(
                                inner.min + vec2(c[0] * inner.width(), c[1] * inner.height()),
                                vec2(c[2] * inner.width(), c[3] * inner.height()),
                            )
                            .shrink(1.0);
                            ui.painter().rect_filled(
                                cell,
                                1.0,
                                if on { widgets::ACCENT } else { vis.weak_text_color() },
                            );
                        }
                        let resp = resp.on_hover_text(tr(l.name));
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr(l.name))
                        });
                        if resp.clicked() {
                            st.spec.layout = k;
                        }
                    }
                });
                ui.add_space(6.0);
                egui::Grid::new("collage-grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(tr("Canvas"));
                        ui.horizontal(|ui| {
                            let current = SIZES
                                .iter()
                                .find(|(_, w, h)| (*w, *h) == (st.spec.w, st.spec.h))
                                .map_or(tr("Custom"), |(n, ..)| tr(n));
                            let combo = egui::ComboBox::from_id_salt("collage-size")
                                .selected_text(current)
                                .show_ui(ui, |ui| {
                                    for (name, w, h) in SIZES {
                                        let same = (st.spec.w, st.spec.h) == (w, h);
                                        if ui.selectable_label(same, format!("{} {w} × {h}", tr(name))).clicked() {
                                            st.spec.w = w;
                                            st.spec.h = h;
                                        }
                                    }
                                });
                            widgets::named_combo(combo.response, tr("Collage size"));
                            ui.add(egui::DragValue::new(&mut st.spec.w).range(200..=6000).suffix(" px"));
                            ui.label("×");
                            ui.add(egui::DragValue::new(&mut st.spec.h).range(200..=6000).suffix(" px"));
                        });
                        ui.end_row();
                        for (name, value, max) in [
                            (tr("Gap"), &mut st.spec.gap, 120usize),
                            (tr("Margin"), &mut st.spec.margin, 240),
                            (tr("Corners"), &mut st.spec.radius, 240),
                        ] {
                            let l = ui.label(name);
                            ui.add(egui::Slider::new(value, 0..=max).suffix(" px"))
                                .labelled_by(l.id);
                            ui.end_row();
                        }
                        ui.label(tr("Background"));
                        ui.color_edit_button_srgb(&mut st.spec.background)
                            .on_hover_text(tr("Color"));
                        ui.end_row();
                    });
                ui.add_space(6.0);
                let cells = LAYOUTS[st.spec.layout].cells.len();
                let chosen = st.pictures.iter().filter(|p| p.2).count();
                ui.label(RichText::new(tr_args(
                    "Pictures: {chosen} chosen, {cells} places",
                    &[("chosen", &chosen), ("cells", &cells)],
                )).strong());
                for (_, name, on) in st.pictures.iter_mut() {
                    ui.checkbox(on, name.as_str());
                }
                if chosen > cells {
                    ui.label(
                        RichText::new(tr("More pictures than places: the last ones are left out."))
                            .color(ui.visuals().warn_fg_color),
                    );
                }
            });
            ui.horizontal(|ui| {
                let any = st.pictures.iter().any(|p| p.2);
                if ui.add_enabled(any, egui::Button::new(tr("Create"))).clicked() {
                    result = Some(true);
                }
                if ui.button(tr("Cancel")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    result = Some(false);
                }
            });
        });
        match result {
            Some(true) => self.make_collage(&st),
            Some(false) => {}
            None => self.dialog = Some(Dialog::Collage(st)),
        }
    }

    /// Makes the collage as a new picture.
    fn make_collage(&mut self, st: &State) {
        // Each picture as its visible result with its own coverage (a
        // transparent PNG stays transparent).
        let pics: Vec<(String, Image, Option<crate::core::Mask>)> = st
            .pictures
            .iter()
            .filter(|p| p.2)
            .filter_map(|(id, name, _)| {
                self.docs.iter().find(|d| d.id == *id).map(|d| {
                    let (img, alpha) = d.current_stack().composite_rgba(None);
                    let opaque = alpha.data.iter().all(|&a| a == 255);
                    (name.clone(), img, (!opaque).then_some(alpha))
                })
            })
            .collect();
        let refs: Vec<(&str, &Image, Option<&crate::core::Mask>)> = pics
            .iter()
            .map(|(n, i, a)| (n.as_str(), i, a.as_ref()))
            .collect();
        let stack = crate::i18n::as_person(|| collage::compose(&refs, &st.spec));
        let name = tr_args("Collage {n}", &[("n", &self.next_id)]);
        self.add_layered_doc(name, None, stack);
    }
}
