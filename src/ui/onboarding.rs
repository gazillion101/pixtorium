//! First-run welcome and assistant setup (UX-44): what Pixtorium is, a few
//! tips, and how to give the assistant a model. Skippable at every step and
//! reopened from Help › Welcome and setup.

use eframe::egui::{self, Color32, RichText};

use super::App;
use crate::assistant::ModelSettings;
use crate::assistant::discover::List;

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
        let (ob, disc, model) = (
            &mut self.onboarding,
            &mut self.discovery,
            &mut self.tools.model,
        );
        // Modal (UX-50): the rest is dimmed and takes no clicks; a click
        // outside does not close it.
        egui::Modal::new(egui::Id::new("welcome")).show(ctx, |ui| {
            ui.heading("Welcome to Pixtorium");
            // As wide as it asks, or the screen allows.
            let w = 460.0_f32.min(ctx.content_rect().width() - 24.0);
            ui.set_width(w);
            ui.label(
                RichText::new(format!("Step {} of {STEPS}", step + 1))
                    .weak()
                    .small(),
            );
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
                if step + 1 < STEPS && ui.button("Skip setup").clicked() {
                    finish = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // The way forward is the accent button, like Apply.
                    let primary = |text: &str| {
                        egui::Button::new(RichText::new(text).strong().color(Color32::WHITE))
                            .fill(super::widgets::ACCENT)
                    };
                    if step + 1 < STEPS {
                        if ui.add(primary("Next")).clicked() || enter {
                            ob.step += 1;
                        }
                    } else if ui.add(primary("Start editing")).clicked() || enter {
                        finish = true;
                    }
                    if step > 0 && ui.button("Back").clicked() {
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

fn welcome_page(ui: &mut egui::Ui) {
    heading(ui, "An image editor you can talk to");
    ui.add_space(4.0);
    ui.label("Layers, real photo adjustments and retouching, with every step undoable. A few things worth knowing:");
    ui.add_space(6.0);
    for (what, how) in [
        (
            "Find anything",
            "Ctrl+K searches every command and operation.",
        ),
        (
            "One-click looks",
            "The Gallery tab has styles for your photo: film, moody, pastel and more, each with a strength.",
        ),
        (
            "Ask in words",
            "Type under the picture, for example \"make it warmer\". The assistant uses the same tools you have.",
        ),
        (
            "Nothing is final",
            "Ctrl+Z undoes; the History tab goes back to any step.",
        ),
        (
            "Bring pictures in",
            "Drop a file on the window, or paste with Ctrl+V.",
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(what).strong());
            ui.label(how);
        });
    }
}

fn assistant_page(
    ui: &mut egui::Ui,
    disc: &mut super::provider_ui::Discovery,
    model: &mut ModelSettings,
    desktop: bool,
) {
    heading(ui, "Set up the assistant (optional)");
    ui.add_space(4.0);
    ui.label("The assistant needs a language model. Everything else in Pixtorium works without one, and you can do this later from the Assistant tab.");
    ui.add_space(6.0);
    if desktop {
        ui.label(
            RichText::new("Automatic is on: it uses Ollama's Gemma if that runs on this computer, otherwise a built-in model (a one-time download, then it runs offline). To use a provider with your own key instead, choose it here.")
                .weak(),
        );
    } else {
        ui.label(
            RichText::new("In the browser, pick a provider and paste your own key, or use a model server on this computer.")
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
                    RichText::new(format!(
                        "{} Connected: {} models available.",
                        egui_phosphor::regular::CHECK_CIRCLE,
                        l.len()
                    ))
                    .color(Color32::from_rgb(90, 190, 120)),
                );
            }
            List::Loading => {
                ui.label(RichText::new("Checking the connection…").weak());
            }
            List::Idle if !keyless && model.key.is_empty() => {
                ui.label(
                    RichText::new("Paste your key, then click away: it is checked at once.").weak(),
                );
            }
            _ => {}
        }
    }
}

fn ready_page(ui: &mut egui::Ui, model: &ModelSettings, sample: &mut bool) {
    heading(ui, "You're set");
    ui.add_space(4.0);
    ui.label("Open a picture with File › Open, drop one on the window, or try the sample photo.");
    let how = match model.provider.as_str() {
        "auto" => "The assistant will use Ollama or the built-in model.".to_string(),
        "local" => "The assistant will use the built-in model.".to_string(),
        p if ModelSettings::is_hosted(p)
            && model.key.is_empty()
            && p != crate::assistant::presets::LOCAL
            && p != "custom" =>
        {
            "The assistant is waiting for a key (Assistant tab).".to_string()
        }
        _ => format!("The assistant will use {}.", model.model),
    };
    ui.label(RichText::new(how).weak());
    ui.add_space(6.0);
    if ui.button("Open the sample photo").clicked() {
        *sample = true;
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("Welcome and setup is always in the Help menu.")
            .weak()
            .small(),
    );
}

fn heading(ui: &mut egui::Ui, text: &str) {
    let c = ui.visuals().strong_text_color();
    ui.label(RichText::new(text).heading().color(c));
}
