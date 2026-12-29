//! UX-327: what only the desktop app does, said in the browser as a
//! teaser: a window listing each such feature with a line on what it does
//! and a way to get the app. The menus and the search list the commands
//! marked "Desktop"; choosing one opens this window at that feature.

use eframe::egui::{self, RichText, vec2};

use super::{App, catalog_ui, widgets};
use crate::engine::catalog;
use crate::i18n::{n_, tr};

/// Where the app is downloaded from.
pub(super) const DOWNLOAD_URL: &str = "https://pixtorium.com/download/";

/// A thing the desktop app does that the browser does not.
pub struct Feature {
    /// The operation's name, or the id of a feature that is no operation.
    pub id: &'static str,
    pub title: String,
    pub blurb: String,
}

/// What the desktop app adds, in the order it is told: the commands that
/// run a model on the computer, then the other things.
pub fn features() -> Vec<Feature> {
    let mut v: Vec<Feature> = Vec::new();
    for name in catalog::NEEDS_DESKTOP {
        if let Some(op) = catalog::find(name) {
            v.push(Feature {
                id: op.name,
                title: catalog_ui::ui_title(op),
                blurb: catalog_ui::first_sentence(&catalog_ui::ui_description(op)),
            });
        }
    }
    let extra = |id: &'static str, title: &'static str, blurb: &'static str| Feature {
        id,
        title: tr(title).to_string(),
        blurb: tr(blurb).to_string(),
    };
    v.push(extra(
        "object_selection",
        n_("Object selection tool"),
        n_("Click or draw around what you want and get its outline."),
    ));
    v.push(extra(
        "remove_background",
        n_("Layer › Remove background"),
        n_("Cuts out the main subject onto a transparent layer."),
    ));
    v.push(extra(
        "select_words",
        n_("Select › Find › By words"),
        n_("Type what to select (\"the dog\", \"the blue car\") and get its outline."),
    ));
    v.push(extra(
        "select_person",
        n_("Select › Find › Person, and All text"),
        n_("Selects a person, their hair, skin or clothes, or every piece of text in the picture."),
    ));
    v.push(extra(
        "batch",
        n_("File › Batch convert"),
        n_("Converts or resizes a whole folder of pictures in one go."),
    ));
    v
}

impl App {
    /// Opens the window, at the feature `id` if there is one.
    pub(super) fn show_desktop_teaser(&mut self, id: Option<&'static str>) {
        self.desktop_teaser = Some(id);
    }

    /// The window itself (while it is open).
    pub(super) fn desktop_teaser_window(&mut self, ctx: &egui::Context) {
        let Some(focus) = self.desktop_teaser else {
            return;
        };
        let mut open = true;
        egui::Window::new(tr("Only in the desktop app"))
            .title_bar(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .default_size(vec2(520.0, 520.0))
            .show(ctx, |ui| {
                if widgets::window_header(ui, tr("Only in the desktop app")) {
                    open = false;
                }
                ui.label(tr(
                    "The browser has the whole editor. The desktop app adds what needs your computer's own power, and your pictures never leave it:",
                ));
                ui.add_space(4.0);
                for line in [
                    n_("AI that runs on your computer: no upload, no account, no per-picture cost."),
                    n_("Much faster: the heavy effects run 5 to 25 times faster than in the browser."),
                    n_("Larger pictures: no browser memory limit."),
                ] {
                    ui.label(format!("• {}", tr(line)));
                }
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 260.0).max(120.0))
                    .show(ui, |ui| {
                        for f in features() {
                            let here = focus == Some(f.id);
                            let frame = egui::Frame::group(ui.style()).stroke(if here {
                                egui::Stroke::new(2.0, widgets::ACCENT)
                            } else {
                                ui.visuals().widgets.noninteractive.bg_stroke
                            });
                            let r = frame.show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(&f.title).strong());
                                ui.label(RichText::new(&f.blurb).weak());
                            });
                            if here {
                                r.response.scroll_to_me(Some(egui::Align::Center));
                            }
                        }
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tr("Get the desktop app"))
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(widgets::ACCENT),
                        )
                        .clicked()
                    {
                        ctx.open_url(egui::OpenUrl::new_tab(DOWNLOAD_URL));
                    }
                    if ui.button(tr("Close")).clicked() {
                        open = false;
                    }
                });
            });
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.desktop_teaser = None;
        }
    }
}
