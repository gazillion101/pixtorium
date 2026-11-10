//! #631: File › Check for a store…: the open picture measured against a
//! store's main-image rules, and a fixed copy made on request.

use eframe::egui;

use crate::engine::marketplace::{self, STORES};
use crate::i18n::{tr, tr_args};

/// The dialog's state: which store.
#[derive(Default)]
pub struct Dialog {
    store: usize,
}

impl super::App {
    /// File › Check for a store…, while open.
    pub(super) fn marketplace_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.marketplace.take() else {
            return;
        };
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let stack = doc.current_stack();
        let rules = &STORES[d.store.min(STORES.len() - 1)];
        let findings = marketplace::check(&stack, rules);
        let (mut open, mut make) = (true, false);
        egui::Modal::new(egui::Id::new("marketplace")).show(ctx, |ui| {
            ui.heading(tr("Check for a store"));
            ui.label(
                egui::RichText::new(tr(
                    "The picture measured against a store's main-image rules. The rules are each store's published guidance and change: check yours.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let l = ui.label(tr("Store"));
                let combo = egui::ComboBox::from_id_salt("marketplace-store")
                    .selected_text(tr(rules.name))
                    .show_ui(ui, |ui| {
                        for (i, s) in STORES.iter().enumerate() {
                            ui.selectable_value(&mut d.store, i, tr(s.name));
                        }
                    });
                super::widgets::named_combo(combo.response, tr("Store"));
                let _ = l;
            });
            ui.add_space(6.0);
            for f in &findings {
                let mark = if f.ok { tr("Pass") } else { tr("Fails") };
                ui.label(format!("{mark}: {}: {}", tr(f.what), f.said));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Make a fixed copy")).clicked() {
                    make = true;
                }
                if ui.button(tr("Close")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    open = false;
                }
            });
        });
        if make {
            match marketplace::fix(&stack, rules) {
                Some(fixed) => {
                    let name = self
                        .docs
                        .get(self.active)
                        .map_or(String::new(), |x| x.name.clone());
                    let shown = tr_args(
                        "{name} ({store})",
                        &[("name", &name), ("store", &tr(rules.name))],
                    );
                    self.add_doc(shown, None, fixed.flattened());
                    return;
                }
                None => {
                    self.message = Some(
                        tr("There is no product to fit: the picture is all white or clear.").into(),
                    )
                }
            }
        }
        if open {
            self.marketplace = Some(d);
        }
    }
}
