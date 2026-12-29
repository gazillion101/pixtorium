//! The assistant in the browser: the prompt bar and its panel, using the
//! person's own Anthropic or OpenAI key (docs/requirements/usability.md,
//! UX-40). The key stays in this browser's storage and goes only to the
//! provider chosen.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc;

use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;

use super::App;
use crate::assistant::provider::Turn;
use crate::assistant::web::{self, WebModel, WebPictures};
use crate::assistant::{ModelSettings, Step};
use crate::i18n::{shown, tr, tr_args};

/// A line of the transcript.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    You(String),
    Step(Step),
    Answer(String),
    Problem(String),
}

enum Event {
    Step(Step),
    Finished(Result<String, String>, Vec<Turn>),
}

type Requests = Rc<RefCell<VecDeque<(String, mpsc::Sender<Option<String>>)>>>;

pub struct WebAssist {
    pub lines: Vec<Line>,
    pub input: String,
    pub guided: bool,
    pub show_settings: bool,
    /// Whether the settings were opened at first sight (when no key is saved).
    settings_seen: bool,
    history: Vec<Turn>,
    events: Rc<RefCell<VecDeque<Event>>>,
    requests: Requests,
    running: Rc<Cell<bool>>,
    cancel: Rc<Cell<bool>>,
    /// AS-85: the request went to a server on this computer.
    local: bool,
}

/// The provider and model of the saved settings (a preset with a key).
pub fn model_of(s: &ModelSettings) -> Option<WebModel> {
    use crate::assistant::presets::{LOCAL, Protocol, local_port, local_root, preset};
    if s.provider == LOCAL {
        return Some(WebModel {
            protocol: Protocol::OpenAi,
            root: local_root(local_port(&s.url).unwrap_or(11434)),
            name: crate::assistant::web::LOCAL_SERVER.into(),
            model: s.model.clone(),
            key: s.key.clone(),
        });
    }
    let p = preset(&s.provider)?;
    Some(WebModel {
        protocol: p.protocol,
        root: p.root.to_string(),
        name: p.name.to_string(),
        model: s.model.clone(),
        key: s.key.clone(),
    })
}

impl WebAssist {
    pub fn new() -> WebAssist {
        WebAssist {
            lines: Vec::new(),
            input: String::new(),
            guided: false,
            show_settings: false,
            settings_seen: false,
            history: Vec::new(),
            events: Rc::default(),
            requests: Rc::default(),
            running: Rc::default(),
            cancel: Rc::default(),
            local: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.running.get()
    }

    /// Starts answering `prompt`.
    pub fn ask(
        &mut self,
        prompt: String,
        model: WebModel,
        pictures: Option<WebPictures>,
        ctx: &egui::Context,
    ) {
        if self.busy() || prompt.trim().is_empty() {
            return;
        }
        self.lines.push(Line::You(prompt.clone()));
        self.local = crate::assistant::presets::is_local_root(&model.root);
        self.running.set(true);
        self.cancel.set(false);
        let (events, requests, running, cancel) = (
            self.events.clone(),
            self.requests.clone(),
            self.running.clone(),
            self.cancel.clone(),
        );
        let mut history = std::mem::take(&mut self.history);
        let guided = self.guided;
        let ctx = ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let send = |body: String| {
                let (tx, rx) = mpsc::channel();
                requests.borrow_mut().push_back((body, tx));
                ctx.request_repaint();
                rx
            };
            let report = |s: Step| {
                events.borrow_mut().push_back(Event::Step(s));
                ctx.request_repaint();
            };
            let r = web::run(
                &model,
                &mut history,
                &prompt,
                &send,
                &report,
                &cancel,
                guided,
                pictures.as_ref(),
            )
            .await;
            events.borrow_mut().push_back(Event::Finished(r, history));
            running.set(false);
            ctx.request_repaint();
        });
    }

    pub fn stop(&self) {
        self.cancel.set(true);
        // AS-84: the request in flight ends now, not when it answers.
        crate::assistant::web::abort();
    }

    pub fn clear(&mut self) {
        if !self.busy() {
            self.lines.clear();
            self.history.clear();
        }
    }

    /// Requests the assistant's tools made of the editor, waiting to be
    /// answered on the UI thread.
    pub fn take_requests(&self) -> Vec<(String, mpsc::Sender<Option<String>>)> {
        self.requests.borrow_mut().drain(..).collect()
    }

    /// Takes in what the answer reported.
    pub fn poll(&mut self) {
        let events: Vec<Event> = self.events.borrow_mut().drain(..).collect();
        for e in events {
            match e {
                Event::Step(s) => self.lines.push(Line::Step(s)),
                Event::Finished(res, history) => {
                    self.history = history;
                    self.lines.push(match res {
                        Ok(t) if t.is_empty() => Line::Answer("Done.".into()),
                        Ok(t) => Line::Answer(t),
                        Err(e) => {
                            Line::Problem(crate::assistant::presets::explain_web(&e, self.local))
                        }
                    });
                }
            }
        }
    }
}

impl App {
    /// Answers the assistant's requests against the open pictures.
    pub(super) fn poll_web_assist(&mut self, ctx: &egui::Context) {
        self.web_assist.poll();
        let incoming = self.web_assist.take_requests();
        self.web_queue.extend(incoming);
        // W-24: an operation runs in the Web Worker on a copy, as an
        // outside agent's does on the desktop; the calls after it wait.
        while self.job.is_none()
            && self.agent_waiting.is_none()
            && let Some((body, tx)) = self.web_queue.pop_front()
        {
            if let Some(work) =
                super::agent::offload(&body, &self.docs, self.active, super::edge(self.tools.edge))
            {
                self.start_offload(work, tx, body, ctx);
                break;
            }
            let reply = self.serve(&body, ctx);
            let _ = tx.send(reply);
        }
    }

    fn web_ask(&mut self, ctx: &egui::Context) {
        let prompt = std::mem::take(&mut self.web_assist.input);
        match web_model(&self.tools.model) {
            Some(m)
                if !m.key.trim().is_empty()
                    || self.tools.model.provider == crate::assistant::presets::LOCAL =>
            {
                self.message = None;
                let pictures = WebPictures::of(&self.tools.model);
                self.web_assist.ask(prompt, m, pictures, ctx)
            }
            _ => {
                self.web_assist.input = prompt;
                self.web_assist.show_settings = true;
                self.panel.visible = true;
                self.panel.tab = super::shell::DockTab::Assistant;
                self.message = Some(tr("Choose a provider and paste your API key first.").into());
            }
        }
    }

    /// The prompt bar under the picture.
    pub(super) fn web_prompt_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            let sparkle = super::widgets::named_label(
                ui.label(RichText::new(icon::SPARKLE).color(ui.visuals().hyperlink_color)),
                tr("Ask the assistant"),
            );
            let busy = self.web_assist.busy();
            let guide = format!(
                "{} {}",
                icon::GRADUATION_CAP,
                tr(crate::assistant::guide_label(self.web_assist.guided))
            );
            let ask = format!("{} {}", icon::PAPER_PLANE_RIGHT, tr("Ask"));
            let stop = format!("{} {}", icon::STOP, tr("Stop"));
            let guide_en = format!(
                "{} {}",
                icon::GRADUATION_CAP,
                crate::assistant::guide_label(self.web_assist.guided)
            );
            let (ask_en, stop_en) = (
                format!("{} Ask", icon::PAPER_PLANE_RIGHT),
                format!("{} Stop", icon::STOP),
            );
            let reserve = super::widgets::prompt_buttons_width(
                ui,
                (&guide, &guide_en),
                (&ask, &ask_en),
                (&stop, &stop_en),
                190.0,
            );
            let w = (ui.available_width() - reserve).max(120.0);
            let hint = if self.web_assist.guided {
                tr(crate::assistant::GUIDE_HINT)
            } else {
                tr("Ask Pixtorium: \"make it warmer\", \"crop to a square\"…")
            };
            let input = &mut self.web_assist.input;
            let edit = super::widgets::with_placeholder(ui, |ui| {
                ui.add_enabled(
                    !busy,
                    egui::TextEdit::singleline(input)
                        .hint_text(RichText::new(hint).size(super::widgets::PROMPT_TEXT))
                        .desired_width(w)
                        .font(egui::FontId::proportional(super::widgets::PROMPT_TEXT))
                        .id(egui::Id::new("prompt")),
                )
            });
            let edit = edit.labelled_by(sparkle.id);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            // UX-87: says when it is on.
            let label = tr(crate::assistant::guide_label(self.web_assist.guided));
            ui.toggle_value(
                &mut self.web_assist.guided,
                format!("{} {label}", icon::GRADUATION_CAP),
            )
            .on_hover_text(tr(crate::assistant::GUIDE_TIP));
            if busy {
                ui.spinner();
                if ui
                    .button(format!("{} {}", icon::STOP, tr("Stop")))
                    .clicked()
                {
                    self.web_assist.stop();
                }
            } else if (ui
                .button(format!("{} {}", icon::PAPER_PLANE_RIGHT, tr("Ask")))
                .on_hover_text(tr(crate::assistant::ASK_TIP))
                .clicked()
                || enter)
                && !self.web_assist.input.trim().is_empty()
            {
                self.web_ask(&ctx);
                self.panel.tab = super::shell::DockTab::Assistant;
                self.panel.visible = true;
            }
        });
    }

    /// The Assistant tab: the provider, model and key, and the transcript.
    pub(super) fn web_assistant_panel(&mut self, ui: &mut egui::Ui) {
        let m = &self.tools.model;
        let label = web_model(m).map_or(tr("Choose a provider").to_string(), |w| {
            shown(&w.describe())
        });
        let runs = web_model(m)
            .is_some()
            .then(|| crate::assistant::where_it_runs_shown(&m.provider, !m.key.trim().is_empty()));
        // UX-279: the two buttons take their room first; the words wrap in
        // what is left, so they never run under the buttons.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let bin = ui.add_enabled(!self.web_assist.busy(), egui::Button::new(icon::TRASH));
            if super::widgets::named(bin, tr("New conversation"))
                .on_hover_text(tr("New conversation"))
                .clicked()
            {
                self.web_assist.clear();
            }
            let gear = ui.selectable_label(self.web_assist.show_settings, icon::GEAR);
            if super::widgets::named(gear, tr("Model settings"))
                .on_hover_text(tr("Provider and key"))
                .clicked()
            {
                self.web_assist.show_settings = !self.web_assist.show_settings;
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                // UX-85: where it runs first; the engine's name after.
                if let Some(runs) = runs {
                    ui.label(runs);
                }
                ui.label(RichText::new(label).weak().small());
            });
        });
        // AS-148: with no key, the way that needs none.
        if crate::assistant::no_key_in_browser(
            &self.tools.model.provider,
            !self.tools.model.key.trim().is_empty(),
        ) {
            ui.add_space(4.0);
            ui.label(tr(crate::assistant::NO_KEY_IN_BROWSER));
            ui.hyperlink_to(tr("Get the desktop app"), super::teaser::DOWNLOAD_URL);
            ui.add_space(4.0);
        }
        if !self.web_assist.settings_seen {
            self.web_assist.settings_seen = true;
            self.web_assist.show_settings = self.tools.model.key.is_empty();
        }
        if self.web_assist.show_settings {
            ui.add_space(4.0);
            let m = &mut self.tools.model;
            self.discovery.provider_combo(ui, m, false);
            self.discovery.hosted(ui, m);
            super::provider_ui::pictures_row(ui, m);
            // AS-104: where finding things by name runs.
            ui.label(
                RichText::new(tr(super::onboarding::FIND_IN_BROWSER))
                    .weak()
                    .small(),
            );
            ui.separator();
        }
        let mut lesson = None;
        egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
            if self.web_assist.lines.is_empty() {
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(tr("Ask in your own words")).strong());
                    ui.label(
                        RichText::new(tr(
                            "Type below the picture. The assistant edits with the same tools you have; every step is in History and can be undone.",
                        ))
                        .weak(),
                    );
                });
                // AS-87: a lesson, taught in Guide me.
                if let Some(l) = super::widgets::lessons_list(ui, !self.web_assist.busy()) {
                    lesson = Some(l);
                }
            }
            for l in &self.web_assist.lines {
                match l {
                    Line::You(t) => {
                        ui.label(RichText::new(tr_args("You: {text}", &[("text", t)])).strong());
                    }
                    Line::Step(Step::Calling(n, a)) => {
                        ui.label(RichText::new(format!("{} {}", icon::WRENCH, crate::assistant::step_words_shown(n, a))).weak().small())
                            .on_hover_text(format!("{n} {a}"));
                    }
                    Line::Step(Step::Result(n, t, err)) => {
                        // UX-108, UX-111: as on the desktop.
                        if let Some(words) = crate::assistant::result_line(*err) {
                            ui.label(RichText::new(format!("   {}", tr(words))).color(Color32::from_rgb(220, 90, 60)).small())
                                .on_hover_text(format!("{n}: {t}"));
                        }
                    }
                    Line::Step(Step::Said(t)) => {
                        ui.label(shown(t));
                    }
                    Line::Answer(t) => {
                        ui.label(if t == "Done." { tr("Done.").to_string() } else { t.clone() });
                    }
                    Line::Problem(t) => {
                        ui.label(RichText::new(shown(t)).color(Color32::from_rgb(220, 90, 60)));
                    }
                }
            }
        });
        if let Some(l) = lesson {
            self.web_assist.guided = true;
            self.web_assist.input = format!("Teach me: {}", l.title);
            let ctx = ui.ctx().clone();
            self.web_ask(&ctx);
        }
    }
}

fn web_model(s: &ModelSettings) -> Option<WebModel> {
    model_of(s)
}
