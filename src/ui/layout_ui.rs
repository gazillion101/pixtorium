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
    /// UX-393: the name a brand is kept or deleted under.
    save_name: String,
    problem: Option<String>,
}

impl App {
    /// File › New from a layout…
    pub(super) fn open_layout(&mut self) {
        self.dialog = Some(Dialog::Layout(Box::new(State {
            which: 0,
            brand: self.tools.brand.clone(),
            save_name: String::new(),
            problem: None,
        })));
    }

    pub(super) fn layout_dialog(&mut self, ctx: &egui::Context, mut st: Box<State>) {
        let mut result = None;
        // UX-393: what the saved-brands row asks for, done after the window.
        let saved = self.tools.brands.clone();
        let (mut pick, mut keep, mut forget): (Option<usize>, bool, bool) = (None, false, false);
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
            // UX-393: brands kept under a name.
            ui.horizontal_wrapped(|ui| {
                let combo = egui::ComboBox::from_id_salt("brand-saved")
                    .selected_text(tr("Saved brands"))
                    .show_ui(ui, |ui| {
                        if saved.is_empty() {
                            ui.label(RichText::new(tr("none yet")).weak());
                        }
                        for (i, (n, _)) in saved.iter().enumerate() {
                            if ui.selectable_label(false, n).clicked() {
                                pick = Some(i);
                            }
                        }
                    });
                super::widgets::named_combo(combo.response, tr("Saved brands"));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut st.save_name)
                        .desired_width(110.0)
                        .hint_text(tr("a name")),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, tr("Brand name"))
                });
                let name = st.save_name.trim();
                if ui.add_enabled(!name.is_empty(), egui::Button::new(tr("Save brand"))).clicked() {
                    keep = true;
                }
                let exists = saved.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
                if ui.add_enabled(exists, egui::Button::new(tr("Delete"))).clicked() {
                    forget = true;
                }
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
        if let Some(i) = pick
            && let Some((n, b)) = saved.get(i)
        {
            st.brand = b.clone();
            st.save_name = n.clone();
        }
        let name = st.save_name.trim().to_string();
        if keep {
            let b = st.brand.clone();
            match self
                .tools
                .brands
                .iter_mut()
                .find(|(n, _)| n.eq_ignore_ascii_case(&name))
            {
                Some(e) => *e = (name.clone(), b),
                None => self.tools.brands.push((name.clone(), b)),
            }
        }
        if forget {
            self.tools
                .brands
                .retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
            st.save_name.clear();
        }
        match result {
            Some(true) => {
                let logo = st.brand.logo.trim();
                let loaded = if logo.is_empty() {
                    Ok(None)
                } else {
                    // With its clear areas, if it has any (a PNG, an SVG).
                    crate::formats::read_file(std::path::Path::new(logo))
                        .map_err(crate::formats::Error::from)
                        .and_then(|b| crate::formats::load_bytes_rgba(&b, None))
                        .map(Some)
                };
                match loaded {
                    Ok(logo) => {
                        let stack = crate::i18n::as_person(|| {
                            crate::engine::layouts::compose_logo(
                                st.which,
                                &st.brand,
                                logo.as_ref().map(|(i, m)| (i, m.as_ref())),
                            )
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
