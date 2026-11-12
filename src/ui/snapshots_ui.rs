//! #637: Edit › Take snapshot… and Go back to snapshot: the picture's layers
//! kept under a name, and returned to as one step that Undo takes back.

use eframe::egui;

use crate::i18n::{n_, tr, tr_args};

/// The most snapshots a picture keeps (each is a copy of the layers).
pub const MOST: usize = 8;

/// The most memory the snapshots of one picture hold, in bytes: the oldest go
/// first when a new one would take them past it (a 100-megapixel picture's
/// layers are hundreds of megabytes each).
pub const MOST_BYTES: usize = 1_500_000_000;

/// Drops the oldest snapshots while there are more than [`MOST`] or they hold
/// more than `limit` bytes (the newest is always kept).
pub fn trim(list: &mut Vec<(String, crate::engine::layers::Stack)>, limit: usize) {
    while list.len() > MOST
        || (list.len() > 1 && list.iter().map(|(_, s)| s.bytes()).sum::<usize>() > limit)
    {
        list.remove(0);
    }
}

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
        // W-23, W-35: a copy of the layers needs room, in the browser and on
        // the desktop; says why when there is none.
        let need = self
            .docs
            .get(self.active)
            .map_or(0, |d| d.stack.bytes() as u64);
        if !self.room_for(need) {
            return;
        }
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let stack = d.current_stack();
        d.snapshots.retain(|(n, _)| n != name);
        d.snapshots.push((name.to_string(), stack));
        trim(&mut d.snapshots, MOST_BYTES);
        self.message = Some(tr_args(
            "Kept the snapshot \"{name}\" (Edit › Snapshots › Go back to snapshot).",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Image;
    use crate::engine::layers::Stack;

    /// QA 2026-11-11: snapshots of big pictures do not pile up: past the
    /// memory limit the oldest go, the newest stays, and there are never more
    /// than the most.
    #[test]
    fn old_snapshots_go_when_they_hold_too_much() {
        let one = Stack::new(Image::new(100, 100, [1, 2, 3]));
        let each = one.bytes();
        let mut list: Vec<(String, Stack)> =
            (0..5).map(|i| (format!("s{i}"), one.clone())).collect();
        trim(&mut list, each * 2 + 1);
        assert_eq!(list.len(), 2);
        assert_eq!(list.last().unwrap().0, "s4", "the newest stays");
        let mut few: Vec<(String, Stack)> = vec![("only".into(), one.clone())];
        trim(&mut few, 0);
        assert_eq!(few.len(), 1, "one is always kept");
        let mut many: Vec<(String, Stack)> =
            (0..12).map(|i| (format!("m{i}"), one.clone())).collect();
        trim(&mut many, usize::MAX);
        assert_eq!(many.len(), MOST);
        assert_eq!(many[0].0, "m4");
    }
}
