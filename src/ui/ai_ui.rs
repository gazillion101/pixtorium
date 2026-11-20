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
use crate::i18n::{tr, tr_args};

/// A download under way: its progress and its outcome.
type Running = (Arc<Progress>, Receiver<Result<(), String>>);

/// What to do once the model is downloaded (UX-259): the command that
/// needed it runs.
pub enum AfterDownload {
    /// Apply from the operation's panel: pressed again if the panel is
    /// still open with these settings, else run.
    Panel(
        &'static crate::engine::catalog::Operation,
        serde_json::Map<String, serde_json::Value>,
    ),
    /// Anything else (a menu command, a tool).
    Run(Box<dyn FnOnce(&mut App)>),
}

/// A model being downloaded (from the dialog).
pub struct ModelDownload {
    pub spec: &'static ModelSpec,
    progress: Option<Running>,
    error: Option<String>,
    /// The command waiting for it; None when an agent asked (it is told
    /// to ask again).
    pub then: Option<AfterDownload>,
}

impl ModelDownload {
    /// The offer to download `spec`, before anything is fetched.
    pub fn offer(spec: &'static ModelSpec) -> ModelDownload {
        ModelDownload {
            spec,
            progress: None,
            error: None,
            then: None,
        }
    }
}

/// The macro steps that replay Select subject (and, with `mask`, Remove
/// background: the same selection, then a mask from it) on other pictures.
pub fn subject_steps(
    how: crate::engine::Combine,
    mask: bool,
    fine: bool,
) -> Vec<crate::engine::macros::Step> {
    use crate::engine::{Combine, macros::Step};
    let mode = match how {
        Combine::Replace => "replace",
        Combine::Add => "add",
        Combine::Subtract => "subtract",
        Combine::Intersect => "intersect",
    };
    let mut steps = vec![Step::tool(
        "select",
        if fine {
            serde_json::json!({"shape": "subject", "mode": mode, "fine_edges": true})
        } else {
            serde_json::json!({"shape": "subject", "mode": mode})
        },
    )];
    if mask {
        steps.push(Step::tool(
            "layer",
            serde_json::json!({"action": "add_mask"}),
        ));
    }
    steps
}

/// UX-259: what an agent is told when a model it needs is missing and the
/// window now offers the download.
pub fn offered_to_agent(reply: &str, spec: &ModelSpec) -> String {
    reply.replace(
        ai::DOWNLOAD_HOW,
        &format!(
            "Pixtorium is now offering the {} download in its window; once the person has downloaded it, ask again.",
            spec.title
        ),
    )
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
        // G-4: Straighten fills the corners with Remove object's model.
        "straighten" if params.get("corners").and_then(|v| v.as_str()) == Some("fill_in") => {
            Some(&ai::LAMA)
        }
        // OM-5: the text model first; the filling model is asked for next.
        "remove_text" => Some(&ai::TEXT),
        // OM-7: 2 times has its own model; 3 and 4 times use the compact one.
        "upscale" if params.get("factor").and_then(|v| v.as_i64()).unwrap_or(2) == 2 => {
            Some(&ai::UPSCALE_2X)
        }
        "upscale" => Some(&ai::UPSCALE),
        "lens_blur" => Some(&ai::DEPTH),
        // UX-367: Relight needs the depth model only for its model source.
        "relight" if params.get("source").and_then(|v| v.as_str()) != Some("depth_map") => {
            Some(&ai::DEPTH)
        }
        // UX-361: Depth blur needs the depth model only for its model source.
        "depth_blur" if params.get("depth").and_then(|v| v.as_str()) == Some("model") => {
            Some(&ai::DEPTH)
        }
        "denoise" => Some(&ai::DENOISE),
        "jpeg_ai" => Some(&ai::JPEG),
        "colorize_ai" => Some(&ai::COLORIZE),
        "line_drawing" => Some(&ai::LINEART),
        "outline_ai" => Some(&ai::OUTLINE),
        // OM-23: one model for each style.
        "cartoon_portrait" => Some(
            ai::cartoon::style(
                params
                    .get("style")
                    .and_then(|v| v.as_str())
                    .unwrap_or("anime"),
            )
            .map_or(&ai::CARTOON_ANIME, |s| s.spec),
        ),
        "styles_ai" => {
            let id = params
                .get("style")
                .and_then(|v| v.as_str())
                .unwrap_or("van_gogh");
            ai::styles::find(id).map(|s| s.spec)
        }
        "scan_document" => Some(&ai::UVDOC),
        "beauty" | "reshape_face" => Some(&ai::FACES),
        _ => None,
    }
}

impl App {
    /// Is `spec` here (and not hidden by a test)?
    pub(super) fn model_ready(&self, spec: &ModelSpec) -> bool {
        !self.models_hidden_for_test && ai::ready(spec)
    }

    /// Is `spec` here? If not, offers to download it, with `then` to run
    /// once it is, and says no.
    pub(super) fn have_model(
        &mut self,
        spec: &'static ModelSpec,
        then: Option<AfterDownload>,
    ) -> bool {
        if self.model_ready(spec) {
            return true;
        }
        let mut offer = ModelDownload::offer(spec);
        offer.then = then;
        self.model_download = Some(offer);
        false
    }

    /// UX-259: an agent's call failed because a model is missing: the
    /// window offers the download, and the agent is told so.
    pub(super) fn offer_for_agent(&mut self, reply: Option<String>) -> Option<String> {
        let r = reply?;
        let Some(spec) = ai::missing_in(&r) else {
            return Some(r);
        };
        if self.model_download.is_none() {
            self.model_download = Some(ModelDownload::offer(spec));
        }
        Some(offered_to_agent(&r, spec))
    }

    /// Runs a model on the visible picture on a worker thread.
    pub(super) fn run_model_job(
        &mut self,
        title: &'static str,
        spec: &'static ModelSpec,
        f: impl FnOnce(Image) -> Result<Output, String> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        if !self.model_ready(spec) {
            let again = AfterDownload::Run(Box::new(move |app: &mut App| {
                app.run_model_job(title, spec, f)
            }));
            self.have_model(spec, Some(again));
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
                .unwrap_or_else(|_| Err(crate::i18n::en_args("Unknown error.", &[])))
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
                crate::i18n::tr(
                    "Make a selection first (Select > Subject works well), then refine its edge.",
                )
                .into(),
            );
            return;
        };
        self.run_picture_job(crate::i18n::n_("Refine edge"), move |img| {
            Ok(Output::Selection(
                crate::ops::develop::guided::refine_mask(&img, &sel, 8),
                crate::engine::Combine::Replace,
            ))
        });
    }

    pub(super) fn select_subject(&mut self, how: crate::engine::Combine) {
        let fine = self.tools.fine_edges;
        self.run_model_job(
            crate::i18n::n_("Select subject"),
            if fine { &ai::MATTING } else { &ai::SUBJECT },
            move |img| Ok(Output::Selection(ai::subject_mask_choice(&img, fine)?, how)),
        );
        if self.job.is_some() {
            for step in subject_steps(how, false, fine) {
                self.record_step(Some(step));
            }
        }
    }

    /// OM-2: what the words name, found by Florence-2 and outlined by
    /// SAM 2.1 (each downloaded first if missing).
    pub(super) fn select_words(&mut self, words: String, how: crate::engine::Combine) {
        if self.job.is_some() {
            return;
        }
        for spec in [&ai::VISION, &ai::OBJECTS] {
            if !self.model_ready(spec) {
                let again =
                    AfterDownload::Run(Box::new(move |app: &mut App| app.select_words(words, how)));
                self.have_model(spec, Some(again));
                return;
            }
        }
        self.run_picture_job(crate::i18n::n_("Select by words"), move |img| {
            Ok(Output::Selection(
                ai::florence::words_mask(&img, &words)?,
                how,
            ))
        });
    }

    /// OM-3: a part of every person in the picture.
    pub(super) fn select_part(&mut self, part: ai::parts::Part, how: crate::engine::Combine) {
        let title = match part {
            ai::parts::Part::Person => crate::i18n::n_("Select person"),
            ai::parts::Part::Hair => crate::i18n::n_("Select hair"),
            ai::parts::Part::Skin => crate::i18n::n_("Select skin"),
            ai::parts::Part::FaceSkin => crate::i18n::n_("Select face skin"),
            ai::parts::Part::BodySkin => crate::i18n::n_("Select body skin"),
            ai::parts::Part::Clothes => crate::i18n::n_("Select clothes"),
            ai::parts::Part::Accessories => crate::i18n::n_("Select accessories"),
        };
        self.run_model_job(title, &ai::PARTS, move |img| {
            Ok(Output::Selection(ai::parts::part_mask(&img, part)?, how))
        });
    }

    /// OM-5: every line of text in the picture.
    pub(super) fn select_text(&mut self, how: crate::engine::Combine) {
        self.run_model_job(crate::i18n::n_("Select all text"), &ai::TEXT, move |img| {
            Ok(Output::Selection(ai::ocr::text_mask(&img)?, how))
        });
    }

    /// #617: the face of every person in the picture.
    pub(super) fn select_faces(&mut self, how: crate::engine::Combine) {
        self.run_model_job(
            crate::i18n::n_("Select all faces"),
            &ai::FACES,
            move |img| Ok(Output::Selection(ai::faces::faces_mask(&img)?, how)),
        );
    }

    /// UX-135: the open sky, found without a model.
    pub(super) fn select_sky(&mut self, how: crate::engine::Combine) {
        self.run_picture_job(crate::i18n::n_("Select sky"), move |img| {
            Ok(Output::Selection(
                crate::ops::develop::sky::sky_mask(&img)?,
                how,
            ))
        });
    }

    pub(super) fn select_object_at(&mut self, p: egui::Pos2, how: crate::engine::Combine) {
        self.run_model_job(crate::i18n::n_("Select object"), &ai::OBJECTS, move |img| {
            Ok(Output::Selection(
                ai::object_mask(&img, &[(p.x, p.y, true)], None)?,
                how,
            ))
        });
    }

    /// The subject stays, the rest is hidden by a layer mask (nothing is
    /// deleted; the mask can be edited or removed).
    pub(super) fn remove_background(&mut self) {
        let fine = self.tools.fine_edges;
        self.run_model_job(
            crate::i18n::n_("Remove background"),
            if fine { &ai::MATTING } else { &ai::SUBJECT },
            move |img| Ok(Output::LayerMask(ai::subject_mask_choice(&img, fine)?)),
        );
        if self.job.is_some() {
            for step in subject_steps(crate::engine::Combine::Replace, true, fine) {
                self.record_step(Some(step));
            }
        }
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
                ui.heading(tr_args("Download {title}", &[("title", &dl.spec.title)]));
                ui.label(tr_args(
                    "This needs {title}. {purpose} It runs on this computer: your pictures stay here. One-time download: about {mb} MB.",
                    &[
                        ("title", &dl.spec.title),
                        ("purpose", &tr(dl.spec.purpose)),
                        ("mb", &dl.spec.megabytes),
                    ],
                ));
                ui.add_space(8.0);
                match &dl.progress {
                    Some((p, rx)) => {
                        let (done, total) = (p.done.load(Ordering::Relaxed), p.total.load(Ordering::Relaxed));
                        let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                        ui.add(egui::ProgressBar::new(frac).text(tr_args(
                            "{done} of {total} MB",
                            &[("done", &(done / 1_000_000)), ("total", &(total / 1_000_000))],
                        )));
                        if ui.button(tr("Cancel")).clicked() {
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
                            if ui.button(RichText::new(tr("Download")).strong()).clicked() {
                                let p = Arc::new(Progress::default());
                                let (tx, rx) = mpsc::channel();
                                let (q, spec) = (p.clone(), dl.spec);
                                std::thread::spawn(move || {
                                    let _ = tx.send(ai::download(spec, &q));
                                });
                                dl.progress = Some((p, rx));
                                dl.error = None;
                            }
                            // UX-259: named for assistive tools like
                            // Download (a modal's buttons are otherwise
                            // easy to miss).
                            let later = ui.button(tr("Not now"));
                            later.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("Not now"))
                            });
                            if later.clicked() {
                                close = true;
                            }
                        });
                    }
                }
                if let Some(e) = &dl.error {
                    ui.colored_label(egui::Color32::from_rgb(220, 90, 60), crate::i18n::shown(e));
                }
            });
        if close || !open {
            if let Some((p, _)) = &dl.progress {
                p.cancel.store(true, Ordering::Relaxed);
            }
            let spec = dl.spec;
            let then = dl.then.take();
            self.model_download = None;
            if self.model_ready(spec) {
                self.after_download(spec, then);
            }
        }
    }

    /// UX-259: the model is here: the command that needed it runs.
    pub(super) fn after_download(&mut self, spec: &ModelSpec, then: Option<AfterDownload>) {
        match then {
            Some(AfterDownload::Panel(op, params)) => {
                let open_here = matches!(&self.dialog,
                    Some(super::Dialog::Catalog(o, p)) if o.name == op.name && *p == params);
                if open_here {
                    self.apply_now = true;
                } else {
                    self.run_catalog(op, params);
                    self.notify_applied(op.title);
                }
            }
            Some(AfterDownload::Run(f)) => f(self),
            None => self.message = Some(tr_args("{title} is ready.", &[("title", &spec.title)])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// OM-7: 2 times (the default) needs the x2plus model; 3 and 4 times the
    /// compact one.
    #[test]
    fn enlarging_picks_its_model_by_factor() {
        let with = |f: Option<i64>| {
            let mut m = serde_json::Map::new();
            if let Some(f) = f {
                m.insert("factor".into(), f.into());
            }
            model_for("upscale", &m).map(|s| s.id)
        };
        assert_eq!(with(None), Some("realesrgan-x2"));
        assert_eq!(with(Some(2)), Some("realesrgan-x2"));
        assert_eq!(with(Some(3)), Some("realesrgan"));
        assert_eq!(with(Some(4)), Some("realesrgan"));
    }

    /// OM-22: each cartoon style has its own model; the default is anime.
    #[test]
    fn a_cartoon_style_picks_its_model() {
        let with = |s: Option<&str>| {
            let mut m = serde_json::Map::new();
            if let Some(s) = s {
                m.insert("style".into(), s.into());
            }
            model_for("cartoon_portrait", &m).map(|s| s.id)
        };
        assert_eq!(with(None), Some("cartoon-anime"));
        assert_eq!(with(Some("3d")), Some("cartoon-3d"));
        assert_eq!(with(Some("hand_drawn")), Some("cartoon-handdrawn"));
        assert_eq!(with(Some("sketch")), Some("cartoon-sketch"));
    }
}

#[cfg(test)]
mod subject_step_tests {
    use super::*;
    use crate::engine::Combine;

    /// #616: a cutout done in the app is kept in a macro as the tools that
    /// repeat it on other pictures.
    #[test]
    fn a_cutout_is_recorded_as_the_tools_that_repeat_it() {
        let v: Vec<_> = subject_steps(Combine::Add, false, false)
            .iter()
            .map(|s| s.describe_shown())
            .collect();
        assert_eq!(v.len(), 1);
        let steps = subject_steps(Combine::Replace, true, false);
        let fine = subject_steps(Combine::Replace, true, true);
        assert!(format!("{:?}", fine).contains("fine_edges"));
        assert_eq!(steps.len(), 2);
        let text = format!(
            "{:?}",
            steps.iter().map(|s| s.describe_shown()).collect::<Vec<_>>()
        );
        assert!(
            text.contains("select subject") && text.contains("add mask"),
            "{text}"
        );
    }
}
