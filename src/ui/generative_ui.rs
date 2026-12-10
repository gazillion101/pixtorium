//! The generative commands' window (docs/requirements/assistant.md, AS-88
//! to AS-91; usability.md, UX-250, UX-251): the fields and Generate; the
//! picture model is called away from the window's thread on the desktop
//! and by the page in the browser, and its picture placed when it comes.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui::{self, Color32, RichText};

use super::App;
use super::marquee::Selection;
use crate::assistant::generative::{self, Job, Kind, Sides};
use crate::assistant::{Material, picture};
use crate::core::Image;
use crate::i18n::{shown, tr, tr_args};

/// What the picture model sends back: the picture's bytes, or why not.
type Answer = Result<Vec<u8>, String>;

/// The window's state.
pub struct Form {
    kind: Kind,
    words: String,
    /// RE-3: Fill gives a large area the photo's grain.
    grain: bool,
    /// AS-90: pixels to add, and on which sides.
    amount: usize,
    sides: Sides,
    /// AS-91: an index into `generative::SIZES`, or its length for Custom.
    size: usize,
    custom: (usize, usize),
    error: Option<String>,
    running: Option<Running>,
    /// The words field has had the focus.
    focused: bool,
}

/// A command waiting for the picture model.
struct Running {
    job: Job,
    doc: u64,
    material: Material,
    rx: Receiver<Answer>,
    undo: Undo,
}

/// What Cancel or a failure takes back (AS-88).
enum Undo {
    /// Undo back to this many steps.
    To(usize),
    /// Close the image the command made.
    Close,
}

impl Form {
    fn new(kind: Kind, (w, h): (usize, usize)) -> Form {
        Form {
            kind,
            words: String::new(),
            grain: false,
            amount: generative::default_amount(w.max(1), h.max(1)),
            sides: Sides::ALL,
            size: 0,
            custom: (generative::SIZES[0].1, generative::SIZES[0].2),
            error: None,
            running: None,
            focused: false,
        }
    }

    /// The picture model is working.
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// AS-91: the new picture's size.
    fn new_size(&self) -> (usize, usize) {
        generative::SIZES
            .get(self.size)
            .map_or(self.custom, |(_, w, h)| (*w, *h))
    }

    /// Whether Generate can start.
    fn ready(&self) -> bool {
        match self.kind {
            Kind::Fill => true,
            Kind::Expand => self.sides.any() && self.amount > 0,
            Kind::Text => {
                let (w, h) = self.new_size();
                !self.words.trim().is_empty() && generative::valid_size(w, h)
            }
        }
    }

    /// The fields (UX-251).
    fn fields(&mut self, ui: &mut egui::Ui) {
        let (label, hint) = match self.kind {
            Kind::Fill => (
                tr("What should be there?"),
                tr("Empty: fill in naturally, matching the surroundings"),
            ),
            Kind::Expand => (
                tr("What should the new area show? (optional)"),
                tr("Empty: continue the picture"),
            ),
            Kind::Text => (
                tr("Describe the picture"),
                tr("A red fox in fresh snow at dawn"),
            ),
        };
        if self.kind == Kind::Expand {
            ui.horizontal(|ui| {
                let l = ui.label(tr("Pixels to add"));
                ui.add(
                    egui::DragValue::new(&mut self.amount)
                        .range(1..=generative::MAX_AMOUNT)
                        .suffix(" px"),
                )
                .labelled_by(l.id);
            });
            ui.horizontal(|ui| {
                ui.label(tr("On"));
                ui.checkbox(&mut self.sides.left, tr("Left"));
                ui.checkbox(&mut self.sides.top, tr("Top"));
                ui.checkbox(&mut self.sides.right, tr("Right"));
                ui.checkbox(&mut self.sides.bottom, tr("Bottom"));
            });
        }
        if self.kind == Kind::Text {
            ui.label(tr("Size"));
            for (i, (name, w, h)) in generative::SIZES.iter().enumerate() {
                ui.radio_value(
                    &mut self.size,
                    i,
                    tr_args(
                        "{name} {w} × {h}",
                        &[("name", &tr(name)), ("w", w), ("h", h)],
                    ),
                );
            }
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.size, generative::SIZES.len(), tr("Custom"));
                ui.add_enabled_ui(self.size == generative::SIZES.len(), |ui| {
                    let l = ui.label(tr("Width"));
                    ui.add(
                        egui::DragValue::new(&mut self.custom.0).range(1..=generative::MAX_SIDE),
                    )
                    .labelled_by(l.id);
                    let l = ui.label(tr("Height"));
                    ui.add(
                        egui::DragValue::new(&mut self.custom.1).range(1..=generative::MAX_SIDE),
                    )
                    .labelled_by(l.id);
                });
            });
        }
        let l = ui.label(label);
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.words)
                .hint_text(hint)
                .desired_width(360.0),
        );
        r.clone().labelled_by(l.id);
        if !self.focused {
            r.request_focus();
            self.focused = true;
        }
        if self.kind == Kind::Fill {
            // RE-3: for an area the model sees smaller than it is.
            ui.checkbox(&mut self.grain, tr("Match the photo's grain in a large area"))
                .on_hover_text(tr("The picture model works at about 1024 pixels. In a larger area, this adds the fine texture of the photo around it, so the result is not softer than the rest."));
        }
    }
}

/// G-4: Straighten applied with Fill corners while a picture model is set
/// up: once its step is done, the empty corners are selected and filled by
/// Generative fill; Cancel or a failure takes back Straighten too.
pub(super) struct CornersAfter {
    pub doc: u64,
    /// The steps before Straighten.
    pub before: usize,
    /// The picture's size before, and the turn.
    pub size: (usize, usize),
    pub angle: f32,
}

impl App {
    /// Opens a generative command's window, or says in the status bar why
    /// it cannot run (AS-88, AS-89).
    pub(super) fn open_generative(&mut self, kind: Kind) {
        if !self.tools.model.can_generate() && !self.picture_model_to_download() {
            self.message = Some(tr(picture::NO_KEY).into());
            return;
        }
        let size = self.docs.get(self.active).map(|d| (d.img.w, d.img.h));
        if kind != Kind::Text && size.is_none() {
            return;
        }
        if kind == Kind::Fill && self.selection().is_none() {
            self.message = Some(tr(generative::SELECT_FIRST).into());
            return;
        }
        self.message = None;
        self.generative = Some(Form::new(kind, size.unwrap_or((1024, 1024))));
    }

    /// AS-144: the built-in picture model is chosen and can run here, but
    /// is not downloaded: the window offers its download.
    pub(super) fn picture_model_to_download(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::assistant::generator;
            self.tools.model.picture_provider == "builtin"
                && !generator::models_ready()
                && generator::available()
        }
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// G-4: after Straighten's step, its empty corners selected and filled
    /// by the picture model, with Generative fill's window (its spinner and
    /// Cancel). If Straighten did not change the picture, nothing more.
    pub(super) fn fill_corners_after(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        let Some(c) = self.corners_after.take() else {
            return;
        };
        let want = crate::ops::develop::geometry::turned_size(c.size.0, c.size.1, c.angle);
        let Some(d) = self.docs.iter_mut().find(|d| d.id == c.doc) else {
            return;
        };
        if (d.img.w, d.img.h) != want {
            return;
        }
        let mut m = crate::core::Mask {
            w: want.0,
            h: want.1,
            data: vec![0; want.0 * want.1],
        };
        for k in crate::ops::develop::geometry::empty_corners(c.size.0, c.size.1, c.angle) {
            for (a, b) in m.data.iter_mut().zip(&k.data) {
                *a = (*a).max(*b);
            }
        }
        d.change_selection(
            crate::i18n::n_("Select the empty corners"),
            Selection::from_soft(m),
        );
        d.merge_last_step_into_previous();
        let f = Form::new(Kind::Fill, want);
        match self.start_generation(&f, ctx) {
            Ok(mut run) => {
                run.undo = Undo::To(c.before);
                let mut f = f;
                f.running = Some(run);
                self.generative = Some(f);
            }
            Err(e) => {
                let mut f = f;
                f.error = Some(e);
                self.generative = Some(f);
            }
        }
    }

    /// The window, and the picture placed when it comes (AS-88).
    pub(super) fn generative_window(&mut self, ctx: &egui::Context) {
        let Some(mut f) = self.generative.take() else {
            return;
        };
        if let Some(run) = &f.running {
            let answer = match run.rx.try_recv() {
                Ok(a) => Some(a),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err(crate::i18n::en_args(
                    "The picture model stopped without a picture.",
                    &[],
                ))),
            };
            if let Some(answer) = answer {
                let run = f.running.take().expect("running");
                match answer
                    .map_err(|e| picture::plain_error(&e))
                    .and_then(|png| self.place_generated(&run, &png))
                {
                    Ok(()) => {
                        self.notify_applied(run.job.kind.title());
                        // RE-3: a large area is softer than the photo; say so.
                        if run.job.kind == Kind::Fill
                            && generative::says_softer(&run.material.rect, run.job.grain)
                        {
                            let until = self.egui.input(|i| i.time) + 8.0;
                            self.notice = Some((
                                tr("The picture model works at about 1024 pixels, so this large area is softer than the rest of the photo.")
                                    .into(),
                                until,
                            ));
                        }
                        return;
                    }
                    Err(e) => {
                        self.take_back(run.doc, &run.undo);
                        // AS-85: in the browser, a picture server on this
                        // computer that cannot be reached says why it may be.
                        #[cfg(target_arch = "wasm32")]
                        let e = crate::assistant::presets::explain_web(
                            &e,
                            self.tools.model.picture_provider == "local",
                        );
                        f.error = Some(e);
                    }
                }
            }
        }
        let busy = f.busy();
        let model = generative::model_name(&self.tools.model);
        let mut action = None;
        let missing = self.picture_model_to_download();
        let assist = &mut self.assist;
        egui::Modal::new(egui::Id::new("generative")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(f.kind.ui_title());
            // AS-144: the model's download, here.
            #[cfg(not(target_arch = "wasm32"))]
            if missing {
                assist.generator_download_row(ui);
                ui.separator();
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
            }
            #[cfg(target_arch = "wasm32")]
            let _ = &assist;
            ui.add_enabled_ui(!busy, |ui| f.fields(ui));
            if let Some(e) = &f.error {
                ui.label(RichText::new(shown(e)).color(Color32::from_rgb(220, 80, 60)));
            }
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr_args("Generating with {model}…", &[("model", &model)]));
                });
            }
            ui.horizontal(|ui| {
                let ready = !busy && !missing && f.ready();
                if ui
                    .add_enabled(ready, egui::Button::new(tr("Generate")))
                    .clicked()
                    || (ready && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    action = Some(true);
                }
                if ui.button(tr("Cancel")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    action = Some(false);
                }
            });
        });
        match action {
            Some(true) => {
                f.error = None;
                match self.start_generation(&f, ctx) {
                    Ok(run) => f.running = Some(run),
                    Err(e) => f.error = Some(e),
                }
            }
            // AS-88: Cancel stops waiting at once and takes the command's
            // steps back; the window stays for another try.
            Some(false) if busy => {
                if let Some(run) = f.running.take() {
                    self.take_back(run.doc, &run.undo);
                }
            }
            Some(false) => return,
            None => {}
        }
        self.generative = Some(f);
    }

    /// The command's own steps (a larger canvas, a new image), the
    /// material from the editor, and the picture model started.
    fn start_generation(&mut self, f: &Form, ctx: &egui::Context) -> Result<Running, String> {
        if !self.tools.model.can_generate() {
            return Err(tr(picture::NO_KEY).into());
        }
        let job = Job {
            kind: f.kind,
            words: f.words.clone(),
            grain: f.grain,
        };
        let undo = match f.kind {
            Kind::Fill => {
                if self.selection().is_none() {
                    return Err(tr(generative::SELECT_FIRST).into());
                }
                Undo::To(self.docs.get(self.active).map_or(0, |d| d.undo_steps()))
            }
            Kind::Expand => {
                let d = self
                    .docs
                    .get(self.active)
                    .ok_or(tr("No picture is open."))?;
                let (size, before) = ((d.img.w, d.img.h), d.undo_steps());
                let mut mcp = |b: &str| self.serve_editor(b);
                let at = generative::grow(&mut mcp, size, f.amount, f.sides)?;
                // AS-90: the new area selected, as part of the Canvas
                // size step.
                if let Some(d) = self.docs.get_mut(self.active) {
                    let m = generative::border_mask(d.img.w, d.img.h, at, f.sides);
                    d.change_selection(
                        crate::i18n::n_("Select the new area"),
                        Selection::from_soft(m),
                    );
                    d.merge_last_step_into_previous();
                }
                Undo::To(before)
            }
            Kind::Text => {
                let (w, h) = f.new_size();
                if !generative::valid_size(w, h) {
                    return Err(tr_args(
                        "Choose a size of 1 to {max} pixels on each side.",
                        &[("max", &generative::MAX_SIDE)],
                    ));
                }
                let n = self.docs.len();
                self.add_doc(
                    tr_args("Untitled {n}", &[("n", &self.next_id)]),
                    None,
                    Image::new(w, h, [255; 3]),
                );
                if self.docs.len() == n {
                    return Err(self.message.take().unwrap_or_else(|| {
                        tr("There is no room for a picture that size.").into()
                    }));
                }
                // AS-91: a new image has no History; selecting it all is
                // not a step.
                if let Some(d) = self.doc() {
                    d.selection = Selection::all(w, h);
                }
                Undo::Close
            }
        };
        let doc = self.docs.get(self.active).map_or(0, |d| d.id);
        let mut mcp = |b: &str| self.serve_editor(b);
        let material = job.material(&mut mcp);
        let started = material.and_then(|m| {
            let rx = self.ask_picture_model(&m, ctx)?;
            Ok((m, rx))
        });
        match started {
            Ok((material, rx)) => Ok(Running {
                job,
                doc,
                material,
                rx,
                undo,
            }),
            Err(e) => {
                self.take_back(doc, &undo);
                Err(e)
            }
        }
    }

    /// The picture model, away from the window's thread (AS-88).
    #[cfg(not(target_arch = "wasm32"))]
    fn ask_picture_model(
        &self,
        m: &Material,
        ctx: &egui::Context,
    ) -> Result<Receiver<Answer>, String> {
        let g =
            crate::assistant::provider::make_generator(&self.tools.model).ok_or(picture::NO_KEY)?;
        let (tx, rx) = mpsc::channel();
        let (prompt, area, mask) = (m.prompt.clone(), m.area.clone(), m.mask.clone());
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("picture model".into())
            .spawn(move || {
                let _ = tx.send(g.generate(&prompt, &area, &mask));
                ctx.request_repaint();
            })
            .map_err(|e| e.to_string())?;
        Ok(rx)
    }

    /// The picture model, from the page (AS-32, AS-88).
    #[cfg(target_arch = "wasm32")]
    fn ask_picture_model(
        &self,
        m: &Material,
        ctx: &egui::Context,
    ) -> Result<Receiver<Answer>, String> {
        let g = crate::assistant::web::WebPictures::of(&self.tools.model).ok_or(picture::NO_KEY)?;
        let (tx, rx) = mpsc::channel();
        let (prompt, area, mask) = (m.prompt.clone(), m.area.clone(), m.mask.clone());
        let ctx = ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let _ = tx.send(g.generate(&prompt, &area, &mask).await);
            ctx.request_repaint();
        });
        Ok(rx)
    }

    /// The model's picture as the generated layer on the command's image.
    fn place_generated(&mut self, run: &Running, png: &[u8]) -> Result<(), String> {
        let i = self
            .docs
            .iter()
            .position(|d| d.id == run.doc)
            .ok_or(tr("The picture was closed."))?;
        if i != self.active {
            self.switch_to(i);
        }
        let mut mcp = |b: &str| self.serve_editor(b);
        run.job.place(&mut mcp, &run.material, png).map(|_| ())
    }

    /// AS-88: the picture as it was before the command.
    fn take_back(&mut self, doc: u64, undo: &Undo) {
        let Some(i) = self.docs.iter().position(|d| d.id == doc) else {
            return;
        };
        match undo {
            Undo::To(n) => {
                let d = &mut self.docs[i];
                if d.undo_steps() > *n {
                    while d.undo_steps() > *n && d.undo().is_some() {}
                    d.forget_redo();
                }
            }
            Undo::Close => self.close_doc(i),
        }
    }
}
