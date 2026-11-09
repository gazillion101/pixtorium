//! File › New from a layout…: a starting layout (UX-389, #618) in the
//! person's Brand: accent and text colors, a font and a logo, kept in the
//! settings so the next layout starts from them.

use eframe::egui::{self, RichText};

use super::{App, Dialog};
use crate::engine::layouts::{Brand, LAYOUTS};
use crate::i18n::{tr, tr_args};

/// The window's state: the layout and the brand being set.
#[derive(Clone)]
pub struct State {
    pub which: usize,
    pub brand: Brand,
    problem: Option<String>,
}

impl App {
    /// File › New from a layout…
    pub(super) fn open_layout(&mut self) {
        self.dialog = Some(Dialog::Layout(Box::new(State {
            which: 0,
            brand: self.tools.brand.clone(),
            problem: None,
        })));
    }

    pub(super) fn layout_dialog(&mut self, ctx: &egui::Context, mut st: Box<State>) {
        let mut result = None;
        egui::Modal::new(egui::Id::new("layout")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(tr("New from a layout"));
            ui.label(
                RichText::new(tr(
                    "A new picture of ordinary layers in your colors, font and logo: the words are text layers you can edit.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            for (i, (name, w, h)) in LAYOUTS.iter().enumerate() {
                ui.selectable_value(&mut st.which, i, format!("{} ({w} × {h})", tr(name)));
            }
            ui.add_space(6.0);
            ui.label(RichText::new(tr("Your brand")).strong());
            egui::Grid::new("brand").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                let l = ui.label(tr("Main color"));
                ui.color_edit_button_srgb(&mut st.brand.accent).labelled_by(l.id);
                ui.end_row();
                let l = ui.label(tr("Text color"));
                ui.color_edit_button_srgb(&mut st.brand.text).labelled_by(l.id);
                ui.end_row();
                ui.label(tr("Font"));
                let fonts = crate::text::some_font_names(40);
                let shown = if st.brand.font.is_empty() {
                    tr("Default").to_string()
                } else {
                    st.brand.font.clone()
                };
                let combo = egui::ComboBox::from_id_salt("brand-font")
                    .selected_text(shown)
                    .height(240.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.brand.font, String::new(), tr("Default"));
                        for f in fonts {
                            ui.selectable_value(&mut st.brand.font, f.clone(), f);
                        }
                    });
                super::widgets::named_combo(combo.response, tr("Brand font"));
                ui.end_row();
                let l = ui.label(tr("Logo file"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut st.brand.logo)
                            .desired_width(200.0)
                            .hint_text(tr("a picture, or none")),
                    )
                    .labelled_by(l.id);
                    #[cfg(not(target_arch = "wasm32"))]
                    if ui.button(tr("Choose…")).clicked()
                        && std::env::var_os("PIXTORIUM_NO_DIALOGS").is_none()
                        && let Some(p) = rfd::FileDialog::new()
                            .set_title(tr("Logo file"))
                            .add_filter("Pictures", super::platform::IMAGE_EXTS)
                            .pick_file()
                    {
                        st.brand.logo = p.display().to_string();
                    }
                });
                ui.end_row();
            });
            if let Some(p) = &st.problem {
                ui.label(RichText::new(p.as_str()).color(ui.visuals().warn_fg_color));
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
                let logo = st.brand.logo.trim();
                let loaded = if logo.is_empty() {
                    Ok(None)
                } else {
                    crate::formats::load(std::path::Path::new(logo)).map(Some)
                };
                match loaded {
                    Ok(logo) => {
                        let stack = crate::i18n::as_person(|| {
                            crate::engine::layouts::compose(st.which, &st.brand, logo.as_ref())
                        });
                        let name = tr_args(
                            "{layout} {n}",
                            &[("layout", &tr(LAYOUTS[st.which].0)), ("n", &self.next_id)],
                        );
                        self.tools.brand = st.brand.clone();
                        self.add_layered_doc(name, None, stack);
                    }
                    Err(e) => {
                        st.problem = Some(tr_args("Can't open the logo: {err}", &[("err", &e)]));
                        self.dialog = Some(Dialog::Layout(st));
                    }
                }
            }
            Some(false) => {}
            None => self.dialog = Some(Dialog::Layout(st)),
        }
    }
}
