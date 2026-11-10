//! #640: File › Suggest alt text…: a short description of the open picture
//! for the web, written on this computer by the picture reader (Florence-2),
//! to edit and copy (desktop).

use std::sync::mpsc::Receiver;

use eframe::egui;

use crate::i18n::tr;

/// The window's state: the text, and the run that makes it.
pub struct State {
    text: String,
    run: Option<Receiver<Result<String, String>>>,
    error: Option<String>,
}

impl super::App {
    /// File › Suggest alt text…: the window, after the picture reader is here.
    pub(super) fn open_alt_text(&mut self) {
        if self.docs.is_empty() {
            return;
        }
        if !self.model_ready(&crate::ai::VISION) {
            self.have_model(
                &crate::ai::VISION,
                Some(super::ai_ui::AfterDownload::Run(Box::new(
                    |app: &mut super::App| app.open_alt_text(),
                ))),
            );
            return;
        }
        let img = self.docs[self.active].composite();
        self.alt_text = Some(State {
            text: String::new(),
            run: Some(super::platform::spawn(move || {
                crate::ai::florence::ask(&img, crate::ai::florence::Task::Caption).map(|a| a.text)
            })),
            error: None,
        });
    }

    /// The window, while open.
    pub(super) fn alt_text_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut st) = self.alt_text.take() else {
            return;
        };
        if let Some(rx) = &st.run {
            match rx.try_recv() {
                Ok(Ok(t)) => {
                    st.text = t.trim().trim_end_matches('.').to_string();
                    st.run = None;
                }
                Ok(Err(e)) => {
                    st.error = Some(e);
                    st.run = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => st.run = None,
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let mut close = false;
        egui::Modal::new(egui::Id::new("alt-text")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(tr("Alt text"));
            ui.label(
                egui::RichText::new(tr(
                    "A short description of the picture for people who cannot see it, written on this computer. Check it and correct it: the reader can be wrong.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            if st.run.is_some() {
                ui.label(egui::RichText::new(tr("reading the picture…")).weak());
            } else {
                let l = ui.label(tr("Description"));
                ui.add(
                    egui::TextEdit::multiline(&mut st.text)
                        .desired_rows(3)
                        .desired_width(380.0),
                )
                .labelled_by(l.id);
            }
            if let Some(e) = &st.error {
                ui.label(
                    egui::RichText::new(crate::i18n::shown(e)).color(ui.visuals().warn_fg_color),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!st.text.is_empty(), egui::Button::new(tr("Copy")))
                    .clicked()
                {
                    ui.ctx().copy_text(st.text.clone());
                }
                if ui.button(tr("Close")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    close = true;
                }
            });
        });
        if !close {
            self.alt_text = Some(st);
        }
    }
}
