//! #637: Edit › Take snapshot… and Go back to snapshot: the picture's layers
//! kept under a name, and returned to as one step that Undo takes back.

use eframe::egui;

use crate::i18n::{n_, tr, tr_args};

/// The most snapshots a picture keeps (each is a copy of the layers).
pub const MOST: usize = 8;

impl super::App {
    /// The Edit menu's snapshot entries.
    pub(super) fn snapshots_menu(&mut self, ui: &mut egui::Ui) {
        let has_doc = self.docs.get(self.active).is_some();
        let kept: Vec<String> = self
            .docs
            .get(self.active)
            .map(|d| d.snapshots.iter().map(|(n, _)| n.clone()).collect())
            .unwrap_or_default();
        if ui
            .add_enabled(has_doc, egui::Button::new(tr("Take snapshot…")))
            .on_hover_text(tr(
                "Keeps the layers as they are now under a name, to come back to",
            ))
            .clicked()
        {
            self.snapshot_name = Some(format!("Snapshot {}", kept.len() + 1));
            ui.close();
        }
        let (mut back, mut delete) = (None, None);
        ui.add_enabled_ui(!kept.is_empty(), |ui| {
            ui.menu_button(tr("Go back to snapshot"), |ui| {
                for n in &kept {
                    if ui.button(n).clicked() {
                        back = Some(n.clone());
                        ui.close();
                    }
                }
            });
            ui.menu_button(tr("Delete snapshot"), |ui| {
                for n in &kept {
                    if ui.button(n).clicked() {
                        delete = Some(n.clone());
                        ui.close();
                    }
                }
            });
        });
        if let Some(n) = back {
            self.go_back_to_snapshot(&n);
        }
        if let Some(n) = delete
            && let Some(d) = self.docs.get_mut(self.active)
        {
            d.snapshots.retain(|(x, _)| *x != n);
        }
    }

    /// Takes the snapshot `name` of the open picture (one already under the
    /// name is replaced; the oldest goes when there are too many).
    pub(super) fn take_snapshot(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let stack = d.current_stack();
        d.snapshots.retain(|(n, _)| n != name);
        d.snapshots.push((name.to_string(), stack));
        while d.snapshots.len() > MOST {
            d.snapshots.remove(0);
        }
        self.message = Some(tr_args(
            "Kept the snapshot \"{name}\" (Edit › Go back to snapshot).",
            &[("name", &name)],
        ));
    }

    /// The layers as they were in snapshot `name`, as one history step.
    pub(super) fn go_back_to_snapshot(&mut self, name: &str) {
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let Some(stack) = d
            .snapshots
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| s.clone())
        else {
            return;
        };
        d.set_stack_recorded(&format!("{} {name}", n_("Go back to snapshot")), stack);
    }

    /// The name window of Take snapshot…, while open.
    pub(super) fn snapshot_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut name) = self.snapshot_name.take() else {
            return;
        };
        let mut result = None;
        egui::Modal::new(egui::Id::new("snapshot")).show(ctx, |ui| {
            ui.heading(tr("Take snapshot"));
            let l = ui.label(tr("Name (one already kept under it is replaced)"));
            ui.text_edit_singleline(&mut name).labelled_by(l.id);
            ui.horizontal(|ui| {
                if ui.button(tr("OK")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    result = Some(true);
                }
                if ui.button(tr("Cancel")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    result = Some(false);
                }
            });
        });
        match result {
            Some(true) => self.take_snapshot(&name),
            Some(false) => {}
            None => self.snapshot_name = Some(name),
        }
    }
}
