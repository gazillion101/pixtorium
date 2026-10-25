//! First-run welcome and assistant setup (UX-44): what Pixtorium is, a few
//! tips, and how to give the assistant a model. Skippable at every step and
//! reopened from Help › Welcome and setup.

use eframe::egui::{self, Color32, RichText};

use super::App;
use crate::assistant::ModelSettings;
use crate::assistant::discover::List;
use crate::i18n::{n_, tr, tr_args};

#[derive(Default)]
pub struct Onboarding {
    pub open: bool,
    step: usize,
}

const STEPS: usize = 3;

impl Onboarding {
    /// The step shown, if the welcome is open.
    pub fn step(&self) -> Option<usize> {
        self.open.then_some(self.step)
    }

    pub fn show(&mut self) {
        self.open = true;
        self.step = 0;
    }
}

impl App {
    /// Opens the welcome when this is the first run (not in tests, which
    /// build the app directly).
    pub fn welcome_if_new(mut self) -> Self {
        if !self.tools.onboarded {
            self.onboarding.show();
        }
        self
    }

    pub(super) fn onboarding_window(&mut self, ctx: &egui::Context) {
        if !self.onboarding.open {
            return;
        }
        let desktop = cfg!(not(target_arch = "wasm32"));
        let mut finish = false;
        // Enter steps on, unless a text field (an API key) has the keyboard.
        let enter =
            !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut sample = false;
        let step = self.onboarding.step;
        let (ob, disc, model, language) = (
            &mut self.onboarding,
            &mut self.discovery,
            &mut self.tools.model,
            &mut self.tools.language,
        );
        // Modal (UX-50): the rest is dimmed and takes no clicks; a click
        // outside does not close it.
        egui::Modal::new(egui::Id::new("welcome")).show(ctx, |ui| {
            ui.heading(tr("Welcome to Pixtorium"));
            // As wide as it asks, or the screen allows.
            let w = 460.0_f32.min(ctx.content_rect().width() - 24.0);
            ui.set_width(w);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr_args(
                        "Step {n} of {total}",
                        &[("n", &(step + 1)), ("total", &STEPS)],
                    ))
                    .weak()
                    .small(),
                );
                // LC-5: the language is chosen first, in its own name, so
                // it can be found without reading the current one.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    language_choice(ui, language);
                });
            });
            ui.add_space(4.0);
            // The page scrolls if the window is short; Skip and Next stay put.
            super::widgets::tall(ui, |ui| match step {
                0 => welcome_page(ui),
                1 => assistant_page(ui, disc, model, desktop),
                _ => ready_page(ui, model, &mut sample),
            });
            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                // On the last step there is nothing left to skip.
                if step + 1 < STEPS && ui.button(tr("Skip setup")).clicked() {
                    finish = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // The way forward is the accent button, like Apply.
                    let primary = |text: &str| {
                        egui::Button::new(RichText::new(text).strong().color(Color32::WHITE))
                            .fill(super::widgets::ACCENT)
                    };
                    if step + 1 < STEPS {
                        if ui.add(primary(tr("Next"))).clicked() || enter {
                            ob.step += 1;
                        }
                    } else if ui.add(primary(tr("Start editing"))).clicked() || enter {
                        finish = true;
                    }
                    if step > 0 && ui.button(tr("Back")).clicked() {
                        ob.step -= 1;
                    }
                });
            });
        });
        if sample {
            self.open_sample();
            finish = true;
        }
        if finish || esc {
            self.onboarding.open = false;
            self.tools.onboarded = true;
        }
    }
}

/// A drop-down of the languages, each in its own name, with a globe in
/// front (the same choice as View › Language). A choice shows at once.
fn language_choice(ui: &mut egui::Ui, language: &mut Option<crate::i18n::Lang>) {
    use crate::i18n::{self, Lang};
    let now = i18n::current();
    let system = i18n::system();
    egui::ComboBox::from_id_salt("welcome_language")
        .selected_text(format!(
            "{} {}",
            egui_phosphor::regular::GLOBE,
            now.display_name()
        ))
        .show_ui(ui, |ui| {
            for l in Lang::listed() {
                if ui.selectable_label(now == l, l.list_text(system)).clicked() {
                    i18n::set(l);
                    crate::fonts::retry_failed();
                    *language = Some(l);
                    ui.ctx().request_repaint();
                }
            }
        })
        .response
        .on_hover_text(tr("Language"));
}

fn welcome_page(ui: &mut egui::Ui) {
    heading(ui, tr("An image editor you can talk to"));
    ui.add_space(4.0);
    ui.label(tr(
        "Layers, real photo adjustments and retouching, with every step undoable. A few things worth knowing:",
    ));
    ui.add_space(6.0);
    for (what, how) in [
        (
            n_("Find anything"),
            n_("Ctrl+K searches every command and operation."),
        ),
        (
            n_("One-click looks"),
            n_(
                "The Gallery tab has styles for your photo: film, moody, pastel and more, each with a strength.",
            ),
        ),
        (
            n_("Ask in words"),
            n_(
                "Type under the picture, for example \"make it warmer\". The assistant uses the same tools you have.",
            ),
        ),
        (
            n_("Nothing is final"),
            n_("Ctrl+Z undoes; the History tab goes back to any step."),
        ),
        (
            n_("Bring pictures in"),
            n_("Drop a file on the window, or paste with Ctrl+V."),
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr(what)).strong());
            ui.label(tr(how));
        });
    }
}

fn assistant_page(
    ui: &mut egui::Ui,
    disc: &mut super::provider_ui::Discovery,
    model: &mut ModelSettings,
    desktop: bool,
) {
    heading(ui, tr("Set up the assistant (optional)"));
    ui.add_space(4.0);
    ui.label(tr(
        "The assistant needs a language model. Everything else in Pixtorium works without one, and you can do this later from the Assistant tab.",
    ));
    ui.add_space(6.0);
    if desktop {
        ui.label(
            RichText::new(tr("Automatic is on: it uses Ollama's Gemma if that runs on this computer, otherwise a built-in model (a one-time download, then it runs offline). To use a provider with your own key instead, choose it here."))
                .weak(),
        );
    } else {
        ui.label(
            RichText::new(tr("In the browser, pick a provider and paste your own key, or use a model server on this computer."))
                .weak(),
        );
    }
    ui.add_space(6.0);
    disc.provider_combo(ui, model, desktop);
    if ModelSettings::is_hosted(&model.provider) {
        disc.hosted(ui, model);
        ui.add_space(4.0);
        let keyless =
            model.provider == crate::assistant::presets::LOCAL || model.provider == "custom";
        match disc.list() {
            List::Ready(l) => {
                ui.label(
                    RichText::new(tr_args(
                        "{icon} Connected: {n} models available.",
                        &[
                            ("icon", &egui_phosphor::regular::CHECK_CIRCLE),
                            ("n", &l.len()),
                        ],
                    ))
                    .color(Color32::from_rgb(90, 190, 120)),
                );
            }
            List::Loading => {
                ui.label(RichText::new(tr("Checking the connection…")).weak());
            }
            List::Idle if !keyless && model.key.is_empty() => {
                ui.label(
                    RichText::new(tr(
                        "Paste your key, then click away: it is checked at once.",
                    ))
                    .weak(),
                );
            }
            _ => {}
        }
    }
}

fn ready_page(ui: &mut egui::Ui, model: &ModelSettings, sample: &mut bool) {
    heading(ui, tr("You're set"));
    ui.add_space(4.0);
    ui.label(tr(
        "Open a picture with File › Open, drop one on the window, or try the sample photo.",
    ));
    let how = match model.provider.as_str() {
        "auto" => tr("The assistant will use Ollama or the built-in model.").to_string(),
        "local" => tr("The assistant will use the built-in model.").to_string(),
        p if ModelSettings::is_hosted(p)
            && model.key.is_empty()
            && p != crate::assistant::presets::LOCAL
            && p != "custom" =>
        {
            tr("The assistant is waiting for a key (Assistant tab).").to_string()
        }
        _ => tr_args(
            "The assistant will use {model}.",
            &[("model", &model.model)],
        ),
    };
    ui.label(RichText::new(how).weak());
    ui.add_space(6.0);
    if ui.button(tr("Open the sample photo")).clicked() {
        *sample = true;
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new(tr("Welcome and setup is always in the Help menu."))
            .weak()
            .small(),
    );
}

fn heading(ui: &mut egui::Ui, text: &str) {
    let c = ui.visuals().strong_text_color();
    ui.label(RichText::new(text).heading().color(c));
}
