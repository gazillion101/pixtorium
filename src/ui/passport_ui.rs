//! File › Passport photo…: a passport photo of the open picture in one step
//! (UX-392, #614): the face found, the head sized and placed for the
//! standard, its exact pixel size, white behind the person, then Export
//! opens with the file size to fit.

use std::sync::mpsc::Receiver;

use eframe::egui::{self, RichText};

use super::{App, Dialog};
use crate::ai::passport::STANDARDS;
use crate::core::Image;
use crate::i18n::{tr, tr_args};

/// The window's state: the standard, the options and the run.
pub struct State {
    which: usize,
    white: bool,
    kb: u32,
    /// A print sheet of copies as well: 0 none, else a place in `SHEETS` + 1.
    sheet: usize,
    /// Press Create again, once a model asked for has arrived.
    auto: bool,
    run: Option<Receiver<Result<Image, String>>>,
    error: Option<String>,
}

impl App {
    /// File › Passport photo…
    pub(super) fn open_passport(&mut self) {
        if self.docs.is_empty() {
            return;
        }
        self.dialog = Some(Dialog::Passport(Box::new(State {
            which: 1,
            white: true,
            kb: 200,
            sheet: 0,
            auto: false,
            run: None,
            error: None,
        })));
    }

    /// The target of standard `i` in `crop::FITS`: its name and size.
    fn standard(i: usize) -> (&'static str, usize, usize) {
        let name = STANDARDS[i].0;
        let f = super::crop::FITS
            .iter()
            .find(|f| f.0 == name)
            .expect("a passport standard is a Fit for target");
        (f.0, f.1, f.2)
    }

    pub(super) fn passport_dialog(&mut self, ctx: &egui::Context, mut st: Box<State>) {
        // The run's result.
        if let Some(rx) = &st.run {
            match rx.try_recv() {
                Ok(Ok(img)) => {
                    let name = self
                        .docs
                        .get(self.active)
                        .map_or(String::new(), |d| d.name.clone());
                    let shown = tr_args("{name} (passport photo)", &[("name", &name)]);
                    // A sheet of copies, as its own picture, before the photo
                    // (the photo stays the one Export opens for).
                    if let Some(k) = st.sheet.checked_sub(1) {
                        let (sname, pw, ph) = crate::ai::passport::SHEETS[k];
                        if let Some((sheet, n)) = crate::ai::passport::sheet(
                            &img,
                            crate::ai::passport::PRINT_MM[st.which],
                            (pw, ph),
                        ) {
                            let shown = tr_args(
                                "{name} (sheet, {sheet})",
                                &[("name", &name), ("sheet", &tr(sname))],
                            );
                            self.add_doc(shown, None, sheet);
                            self.message = Some(tr_args(
                                "A sheet of {n} copies. Print it at 100% (300 dpi) and cut along the lines.",
                                &[("n", &n.to_string())],
                            ));
                        }
                    }
                    self.add_doc(shown, None, img);
                    // Export opens to fit the file's size.
                    self.export_fit.kb = st.kb;
                    let mut e = crate::formats::Export::PRESETS[0].1;
                    e.format = crate::formats::Format::Jpeg;
                    e.quality = 90;
                    e.long_side = 0;
                    e.strip_metadata = true;
                    self.dialog = Some(Dialog::Export(e));
                    return;
                }
                Ok(Err(e)) => {
                    st.error = Some(e);
                    st.run = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => st.run = None,
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        // After a model asked for has arrived: Create again, with the same choices.
        let mut result = if std::mem::take(&mut st.auto) {
            Some(true)
        } else {
            None
        };
        egui::Modal::new(egui::Id::new("passport")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(tr("Passport photo"));
            ui.label(
                RichText::new(tr(
                    "Finds the face, sizes and places the head for the standard, makes the exact size, and puts the person on white. Then Export fits the file's size. Check the result against your country's rules: the head size is estimated.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            let idle = st.run.is_none();
            for (i, _) in STANDARDS.iter().enumerate() {
                let (name, w, h) = Self::standard(i);
                ui.add_enabled_ui(idle, |ui| {
                    ui.selectable_value(&mut st.which, i, format!("{} ({w} × {h})", tr(name)));
                });
            }
            ui.add_space(4.0);
            ui.add_enabled(idle, egui::Checkbox::new(&mut st.white, tr("White background")));
            ui.horizontal(|ui| {
                let l = ui.label(tr("Print sheet"));
                let combo = egui::ComboBox::from_id_salt("passport-sheet")
                    .selected_text(match st.sheet.checked_sub(1) {
                        None => tr("None"),
                        Some(k) => tr(crate::ai::passport::SHEETS[k].0),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.sheet, 0, tr("None"));
                        for (k, (name, _, _)) in crate::ai::passport::SHEETS.iter().enumerate() {
                            ui.selectable_value(&mut st.sheet, k + 1, tr(name));
                        }
                    });
                super::widgets::named_combo(combo.response, tr("Print sheet"));
                let _ = l;
            });
            ui.horizontal(|ui| {
                let l = ui.label(tr("File size up to"));
                ui.add_enabled(
                    idle,
                    egui::DragValue::new(&mut st.kb).range(5..=5000).suffix(" KB"),
                )
                .labelled_by(l.id);
            });
            if let Some(e) = &st.error {
                ui.label(RichText::new(crate::i18n::shown(e)).color(ui.visuals().warn_fg_color));
            }
            if !idle {
                ui.label(RichText::new(tr("working it out…")).weak());
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(idle, egui::Button::new(tr("Create"))).clicked() {
                    result = Some(true);
                }
                if ui.add_enabled(idle, egui::Button::new(tr("Cancel"))).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    result = Some(false);
                }
            });
        });
        match result {
            Some(true) => {
                let white = st.white;
                // The window stays open under the offer (declining leaves it as
                // it was); once the model is here, Create is pressed again.
                let again = |app: &mut App| {
                    if let Some(Dialog::Passport(st)) = &mut app.dialog {
                        st.auto = true;
                    }
                };
                let mut need: Vec<&'static crate::ai::ModelSpec> = vec![&crate::ai::FACES];
                if white {
                    need.push(&crate::ai::SUBJECT);
                }
                for spec in need {
                    if !self.model_ready(spec) {
                        self.dialog = Some(Dialog::Passport(st));
                        self.have_model(
                            spec,
                            Some(super::ai_ui::AfterDownload::Run(Box::new(again))),
                        );
                        return;
                    }
                }
                let Some(d) = self.docs.get(self.active) else {
                    return;
                };
                let img = d.composite();
                let (_, w, h) = Self::standard(st.which);
                let which = st.which;
                st.error = None;
                st.run = Some(super::platform::spawn(move || {
                    crate::ai::passport::make(&img, which, (w, h), white)
                }));
                self.dialog = Some(Dialog::Passport(st));
            }
            Some(false) => {}
            None => self.dialog = Some(Dialog::Passport(st)),
        }
    }
}
