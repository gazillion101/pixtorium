//! File › Resize design for…: the open design on a canvas of another target's
//! size, as a new picture (UX-391, #618).

use eframe::egui::{self, RichText};

use super::{App, Dialog};
use crate::i18n::{tr, tr_args};

impl App {
    /// File › Resize design for…
    pub(super) fn open_reflow(&mut self) {
        if !self.docs.is_empty() {
            self.dialog = Some(Dialog::Reflow(0));
        }
    }

    pub(super) fn reflow_dialog(&mut self, ctx: &egui::Context, mut which: usize) {
        let mut result = None;
        egui::Modal::new(egui::Id::new("reflow")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(tr("Resize design"));
            ui.label(
                RichText::new(tr(
                    "The same design on a canvas of another size, as a new picture: the background covers it, the other layers keep their shape and place, and the words stay text.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            for (i, (name, w, h, why)) in super::crop::FITS.iter().enumerate() {
                ui.selectable_value(&mut which, i, format!("{} ({w} × {h})", tr(name)))
                    .on_hover_text(tr(why));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Create")).clicked() {
                    result = Some(true);
                }
                if ui.button(tr("Cancel")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    result = Some(false);
                }
            });
        });
        match result {
            Some(true) => {
                let Some(d) = self.docs.get(self.active) else {
                    return;
                };
                let (target, w, h) = {
                    let f = super::crop::FITS[which];
                    (tr(f.0).to_string(), f.1, f.2)
                };
                let stack = crate::engine::reflow::reflow(&d.current_stack(), (w, h));
                let name = tr_args(
                    "{name} ({target})",
                    &[("name", &d.name), ("target", &target)],
                );
                self.add_layered_doc(name, None, stack);
            }
            Some(false) => {}
            None => self.dialog = Some(Dialog::Reflow(which)),
        }
    }
}
