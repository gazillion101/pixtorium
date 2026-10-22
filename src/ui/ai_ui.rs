//! The on-device vision models in the editor: Select subject, the Object
//! selection tool, Remove background, Remove object; and the dialog that
//! downloads a model the first time it is needed.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui::{self, RichText};

use super::{App, Job, Output, platform};
use crate::ai::{self, ModelSpec};
use crate::assistant::local::Progress;
use crate::core::Image;

/// A download under way: its progress and its outcome.
type Running = (Arc<Progress>, Receiver<Result<(), String>>);

/// A model being downloaded (from the dialog).
pub struct ModelDownload {
    pub spec: &'static ModelSpec,
    progress: Option<Running>,
    error: Option<String>,
}

impl ModelDownload {
    /// The offer to download `spec`, before anything is fetched.
    pub fn offer(spec: &'static ModelSpec) -> ModelDownload {
        ModelDownload {
            spec,
            progress: None,
            error: None,
        }
    }
}

/// The model an operation needs, if any.
pub fn model_for(
    op: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Option<&'static ModelSpec> {
    match op {
        "remove_object" if params.get("model").and_then(|v| v.as_str()) == Some("fast") => {
            Some(&ai::INPAINT)
        }
        "remove_object" => Some(&ai::LAMA),
        "upscale" => Some(&ai::UPSCALE),
        "lens_blur" => Some(&ai::DEPTH),
        _ => None,
    }
}

impl App {
    /// Is `spec` here? If not, offers to download it and says no.
    pub(super) fn have_model(&mut self, spec: &'static ModelSpec) -> bool {
        if ai::ready(spec) {
            return true;
        }
        self.model_download = Some(ModelDownload {
            spec,
            progress: None,
            error: None,
        });
        false
    }

    /// Runs a model on the visible picture on a worker thread.
    pub(super) fn run_model_job(
        &mut self,
        title: &'static str,
        spec: &'static ModelSpec,
        f: impl FnOnce(Image) -> Result<Output, String> + Send + 'static,
    ) {
        if self.job.is_some() || !self.have_model(spec) {
            return;
        }
        self.run_picture_job(title, f);
    }

    /// Works on the visible picture on a worker thread (selections, masks).
    pub(super) fn run_picture_job(
        &mut self,
        title: &'static str,
        f: impl FnOnce(Image) -> Result<Output, String> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let img = d.composite();
        let rng = self.rng.clone();
        let rx = platform::spawn(move || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(img)))
                .unwrap_or_else(|_| Err("Unknown error.".to_string()))
                .map(|o| (o, rng))
        });
        self.job = Some(Job {
            clear: None,
            reopen: None,
            doc: d.id,
            title,
            // Selections and masks record their own history steps.
            recorded: false,
            fill: None,
            stack_undo: None,
            rx,
        });
    }

    /// Select > Refine edge: the selection's edges follow the picture.
    pub(super) fn refine_selection(&mut self) {
        let Some(sel) = self
            .selection()
            .map(|s| s.coverage(crate::selection::Edge::Sharp))
        else {
            self.message = Some(
                "Make a selection first (Select > Subject works well), then refine its edge."
                    .into(),
            );
            return;
        };
        self.run_picture_job("Refine edge", move |img| {
            Ok(Output::Selection(
                crate::ops::develop::guided::refine_mask(&img, &sel, 8),
                crate::engine::Combine::Replace,
            ))
        });
    }

    pub(super) fn select_subject(&mut self, how: crate::engine::Combine) {
        self.run_model_job("Select subject", &ai::SUBJECT, move |img| {
            Ok(Output::Selection(ai::subject_mask(&img)?, how))
        });
    }

    /// UX-135: the open sky, found without a model.
    pub(super) fn select_sky(&mut self, how: crate::engine::Combine) {
        self.run_picture_job("Select sky", move |img| {
            Ok(Output::Selection(
                crate::ops::develop::sky::sky_mask(&img)?,
                how,
            ))
        });
    }

    pub(super) fn select_object_at(&mut self, p: egui::Pos2, how: crate::engine::Combine) {
        self.run_model_job("Select object", &ai::OBJECTS, move |img| {
            Ok(Output::Selection(
                ai::object_mask(&img, &[(p.x, p.y, true)], None)?,
                how,
            ))
        });
    }

    /// The subject stays, the rest is hidden by a layer mask (nothing is
    /// deleted; the mask can be edited or removed).
    pub(super) fn remove_background(&mut self) {
        self.run_model_job("Remove background", &ai::SUBJECT, |img| {
            Ok(Output::LayerMask(ai::subject_mask(&img)?))
        });
    }

    /// The download dialog, while one is wanted.
    pub(super) fn model_download_dialog(&mut self, ctx: &egui::Context) {
        let Some(dl) = &mut self.model_download else {
            return;
        };
        // UX-73: modal, as the welcome and Export are; Esc closes it
        // (and stops a download under way).
        let open = !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut close = false;
        egui::Modal::new(egui::Id::new("model-download"))
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.heading(format!("Download {}", dl.spec.title));
                ui.label(format!(
                    "This needs {}, a model that {}. It runs on this computer: your pictures stay here. One-time download: about {} MB.",
                    dl.spec.title, dl.spec.purpose, dl.spec.megabytes
                ));
                ui.add_space(8.0);
                match &dl.progress {
                    Some((p, rx)) => {
                        let (done, total) = (p.done.load(Ordering::Relaxed), p.total.load(Ordering::Relaxed));
                        let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                        ui.add(egui::ProgressBar::new(frac).text(format!("{} of {} MB", done / 1_000_000, total / 1_000_000)));
                        if ui.button("Cancel").clicked() {
                            p.cancel.store(true, Ordering::Relaxed);
                        }
                        ctx.request_repaint_after(Duration::from_millis(200));
                        if let Ok(r) = rx.try_recv() {
                            match r {
                                Ok(()) => close = true,
                                Err(e) => dl.error = Some(e),
                            }
                            dl.progress = None;
                        }
                    }
                    None => {
                        ui.horizontal(|ui| {
                            if ui.button(RichText::new("Download").strong()).clicked() {
                                let p = Arc::new(Progress::default());
                                let (tx, rx) = mpsc::channel();
                                let (q, spec) = (p.clone(), dl.spec);
                                std::thread::spawn(move || {
                                    let _ = tx.send(ai::download(spec, &q));
                                });
                                dl.progress = Some((p, rx));
                                dl.error = None;
                            }
                            if ui.button("Not now").clicked() {
                                close = true;
                            }
                        });
                    }
                }
                if let Some(e) = &dl.error {
                    ui.colored_label(egui::Color32::from_rgb(220, 90, 60), e);
                }
            });
        if close || !open {
            if let Some((p, _)) = &dl.progress {
                p.cancel.store(true, Ordering::Relaxed);
            }
            let done = ai::ready(dl.spec);
            let title = dl.spec.title;
            self.model_download = None;
            if done {
                self.message = Some(format!("{title} is ready; try again."));
            }
        }
    }
}
