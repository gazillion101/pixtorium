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
    /// OM-26: the parts ticked on the setup step (None until the computer
    /// is read: then the tier's offer), and whether the person changed them.
    #[cfg(not(target_arch = "wasm32"))]
    parts: Option<crate::hardware::Offer>,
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
        // AS-104: what of the finding models is still to download, in GB
        // (None: all there, or the browser).
        #[cfg(not(target_arch = "wasm32"))]
        let left = {
            let mb = crate::assistant::eyes::missing_megabytes();
            (mb > 0).then_some(mb as f32 / 1000.0)
        };
        #[cfg(target_arch = "wasm32")]
        let left: Option<f32> = None;
        #[cfg(not(target_arch = "wasm32"))]
        let downloading = self.assist.downloading_eyes();
        #[cfg(target_arch = "wasm32")]
        let downloading = false;
        let mut download = false;
        #[cfg(not(target_arch = "wasm32"))]
        let (assistant_here, assistant_downloading) = (
            crate::assistant::local::model_ready(),
            self.assist.downloading_model(),
        );
        #[cfg(target_arch = "wasm32")]
        let (assistant_here, assistant_downloading) = (false, false);
        #[cfg(not(target_arch = "wasm32"))]
        let (generator_shipped, generator_here, generator_downloading) = (
            crate::assistant::generator::available(),
            crate::assistant::generator::models_ready(),
            self.assist.downloading_generator(),
        );
        #[cfg(target_arch = "wasm32")]
        let (generator_shipped, generator_here, generator_downloading) = (false, false, false);
        #[cfg(not(target_arch = "wasm32"))]
        let mut parts = {
            // What is ticked to begin with follows the computer: decided
            // when its devices have been read, and the least until then.
            let hw = crate::hardware::detect();
            match self.onboarding.parts {
                Some(p) => p,
                None if hw.devices_known => hw.tier().default_offer(),
                None => crate::hardware::Tier::D.default_offer(),
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        let parts_decided =
            self.onboarding.parts.is_some() || crate::hardware::detect().devices_known;
        #[cfg(not(target_arch = "wasm32"))]
        let parts_at_first = parts;
        // AS-138: the download of the built-in model chosen.
        #[cfg(not(target_arch = "wasm32"))]
        let assistant_gb =
            crate::assistant::local::wanted_for(self.tools.model.builtin).download_gb;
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
                1 => assistant_page(
                    ui,
                    disc,
                    model,
                    desktop,
                    Local {
                        left,
                        downloading,
                        download: &mut download,
                        assistant_here,
                        assistant_downloading,
                        generator_shipped,
                        generator_here,
                        generator_downloading,
                        #[cfg(not(target_arch = "wasm32"))]
                        parts: &mut parts,
                        #[cfg(not(target_arch = "wasm32"))]
                        assistant_gb,
                    },
                ),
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
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Kept once it follows the computer, or the person changed it.
            if parts_decided || download || parts != parts_at_first {
                self.onboarding.parts = Some(parts);
            }
            if download {
                // OM-26: what is ticked, in one go.
                if parts.finding {
                    self.assist.download_eyes();
                }
                if parts.assistant && !assistant_here {
                    self.assist.download_model(self.tools.model.builtin);
                }
                if parts.pictures && generator_shipped && !generator_here {
                    self.assist.download_generator();
                    // No hosted picture key chosen: the built-in model is it.
                    let m = &mut self.tools.model;
                    if m.picture_provider == "gemini" && m.picture_key().is_empty() {
                        m.switch_pictures("builtin");
                    }
                }
            }
        }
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

/// AS-104: the finding models, for the welcome.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct Local<'a> {
    /// What is left to download, GB (None: nothing).
    left: Option<f32>,
    downloading: bool,
    /// Set when the Download button is pressed.
    download: &'a mut bool,
    /// OM-26: the built-in assistant is on this computer / downloading.
    assistant_here: bool,
    assistant_downloading: bool,
    /// OM-29: the picture model: shipped with this build / here / downloading.
    generator_shipped: bool,
    generator_here: bool,
    generator_downloading: bool,
    /// The parts ticked.
    #[cfg(not(target_arch = "wasm32"))]
    parts: &'a mut crate::hardware::Offer,
    /// AS-138: the download of the built-in model chosen, GB.
    #[cfg(not(target_arch = "wasm32"))]
    assistant_gb: f32,
}

/// OM-26: "Your computer": what was found, what it means, and the parts to
/// download with their sizes, what each is for, and the disk they need.
#[cfg(not(target_arch = "wasm32"))]
fn computer_block(ui: &mut egui::Ui, local: &mut Local) {
    use crate::assistant::local as model;
    use crate::hardware::{self, Tier};
    let hw = hardware::detect();
    heading(ui, tr("Your computer"));
    ui.add_space(2.0);
    let ram = hw
        .ram_total_mib
        .map(|m| format!("{:.0}", m as f32 / 1024.0));
    let found = match (hw.best(), &ram) {
        // The model server has not listed the devices yet: said as it is,
        // and looked at again shortly.
        _ if !hw.devices_known => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
            match &ram {
                Some(ram) => tr_args(
                    "The graphics device could not be read yet; {ram} GB of memory.",
                    &[("ram", ram)],
                ),
                None => tr("The graphics device could not be read yet.").to_string(),
            }
        }
        (Some(d), Some(ram)) => tr_args(
            "{name}, with {gb} GB of graphics memory; {ram} GB of memory in all.",
            &[
                ("name", &d.name),
                ("gb", &format!("{:.0}", d.total_mib as f32 / 1024.0)),
                ("ram", ram),
            ],
        ),
        (Some(d), None) => tr_args(
            "{name}, with {gb} GB of graphics memory.",
            &[
                ("name", &d.name),
                ("gb", &format!("{:.0}", d.total_mib as f32 / 1024.0)),
            ],
        ),
        (None, Some(ram)) => tr_args(
            "No graphics card was found; {ram} GB of memory. Everything runs on the processor.",
            &[("ram", ram)],
        ),
        (None, None) => {
            tr("No graphics card was found. Everything runs on the processor.").to_string()
        }
    };
    ui.label(found);
    // What it means is said when the devices are known.
    if hw.devices_known {
        ui.label(
        RichText::new(match hw.tier() {
            Tier::A => tr(
                "This is well suited: the assistant and picture making can both stay ready at once.",
            ),
            Tier::B => tr(
                "This runs the assistant well. Picture making will pause the assistant for a moment while it works.",
            ),
            Tier::C => tr(
                "The graphics memory is limited: the assistant works, but not at the same time as picture making, and more slowly.",
            ),
            Tier::D => tr(
                "With no graphics card the assistant answers slowly, about a minute or more. An online model, or Ollama on a stronger computer, is faster (below).",
            ),
        })
        .weak(),
    );
    }
    ui.add_space(6.0);
    // The parts. A part that is here says so; the others are ticked boxes.
    let mut need_gb = 0.0f32;
    if local.assistant_here {
        ui.label(tr("The built-in assistant is on this computer."));
    } else if local.assistant_downloading {
        ui.label(tr(
            "Downloading the built-in assistant: it goes on after this window closes, and its progress is in the Assistant tab.",
        ));
    } else {
        ui.checkbox(
            &mut local.parts.assistant,
            tr_args(
                "Built-in assistant (about {gb} GB)",
                &[("gb", &format!("{:.0}", local.assistant_gb))],
            ),
        );
        ui.label(
            RichText::new(tr(
                "Understands requests like \u{201c}make it warmer\u{201d} and does them, on this computer. Without it the assistant needs an online provider or Ollama; everything else works.",
            ))
            .weak()
            .small(),
        );
        if local.parts.assistant {
            need_gb += local.assistant_gb;
        }
    }
    match local.left {
        None => {
            ui.label(tr("The finding models are on this computer."));
        }
        Some(_) if local.downloading => {
            ui.label(tr(
                "Downloading the finding models: it goes on after this window closes, and its progress is in the Assistant tab.",
            ));
        }
        Some(gb) => {
            ui.checkbox(
                &mut local.parts.finding,
                tr_args(
                    "Finding models (about {gb} GB)",
                    &[("gb", &format!("{:.0}", gb.max(1.0)))],
                ),
            );
            ui.label(
                RichText::new(tr(
                    "Florence-2 and SAM 2.1 find what you name in a picture, such as the sky or the person on the left (Select › Find › By words), for any assistant. Without them those commands are unavailable.",
                ))
                .weak()
                .small(),
            );
            if local.parts.finding {
                need_gb += gb;
            }
        }
    }
    // OM-29: the picture model, where this build carries its server.
    if local.generator_shipped {
        if local.generator_here {
            ui.label(tr("The picture model is on this computer."));
        } else if local.generator_downloading {
            ui.label(tr(
                "Downloading the picture model: it goes on after this window closes, and its progress is in the Assistant tab.",
            ));
        } else {
            ui.checkbox(
                &mut local.parts.pictures,
                tr_args(
                    "Picture model (about {gb} GB)",
                    &[(
                        "gb",
                        &format!("{:.0}", crate::assistant::generator::DOWNLOAD_GB),
                    )],
                ),
            );
            ui.label(
                RichText::new(tr(
                    "Adds, replaces and changes things in a picture on this computer (FLUX.2 klein): your pictures never leave it. Without it, picture making needs an online service with your own key.",
                ))
                .weak()
                .small(),
            );
            if local.parts.pictures {
                need_gb += crate::assistant::generator::DOWNLOAD_GB;
            }
        }
    }
    // The disk, and the one button.
    let free = model::data_dir().and_then(|d| crate::disk::free_bytes(&d));
    let fits = hardware::fits_on_disk(need_gb, free);
    if need_gb > 0.0 {
        ui.add_space(4.0);
        if let Some(f) = free {
            ui.label(
                RichText::new(tr_args(
                    "Free disk space: {free} GB. These downloads need about {need} GB.",
                    &[
                        ("free", &format!("{:.0}", f as f64 / 1e9)),
                        ("need", &format!("{:.0}", need_gb.ceil())),
                    ],
                ))
                .weak()
                .small(),
            );
        }
        if !fits {
            ui.label(
                RichText::new(tr(
                    "There is not enough free space for what is ticked. Free some space or untick a part.",
                ))
                .color(Color32::from_rgb(220, 120, 60)),
            );
        }
        let text = tr_args(
            "Download selected (about {gb} GB)",
            &[("gb", &format!("{:.0}", need_gb.ceil()))],
        );
        if ui
            .add_enabled(
                fits,
                egui::Button::new(format!(
                    "{} {text}",
                    egui_phosphor::regular::DOWNLOAD_SIMPLE
                )),
            )
            .clicked()
        {
            *local.download = true;
        }
    }
    let place = model::data_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    ui.label(
        RichText::new(tr_args(
            "Kept on this computer, in {place}. Once downloaded, everything works without an internet connection.",
            &[("place", &place)],
        ))
        .weak()
        .small(),
    );
    ui.add_space(6.0);
    ui.separator();
}

/// The browser's line on finding things (AS-104).
pub const FIND_IN_BROWSER: &str = n_(
    "Finding things in a picture by name runs on your computer in the desktop app, for any model; in the browser the model itself has to see the picture.",
);

/// AS-142: which model does the most, said on the welcome's assistant page.
pub const BEST_WITH_A_KEY: &str = crate::i18n::n_(
    "The assistant works best with a frontier model and your own key (Anthropic, OpenAI or Google): it understands the most requests, including adding or changing things in a picture, and makes the fewest mistakes.",
);

/// AS-142: what the built-in model is good for, and where it falls short.
pub const BUILT_IN_LIMITS: &str = crate::i18n::n_(
    "The built-in model is private, free and works offline. It does everyday edits well, but can misunderstand less common requests, such as adding something to a picture.",
);

fn assistant_page(
    ui: &mut egui::Ui,
    disc: &mut super::provider_ui::Discovery,
    model: &mut ModelSettings,
    desktop: bool,
    #[allow(unused_mut)]
    #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
    mut local: Local,
) {
    heading(ui, tr("Set up the assistant (optional)"));
    ui.add_space(4.0);
    ui.label(tr(
        "The assistant needs a language model. Everything else in Pixtorium works without one, and you can do this later from the Assistant tab.",
    ));
    // AS-142: said plainly before anything is chosen.
    ui.add_space(6.0);
    ui.label(tr(BEST_WITH_A_KEY));
    ui.add_space(6.0);
    if desktop {
        ui.label(tr(BUILT_IN_LIMITS));
        ui.add_space(6.0);
        // UX-347: what is true of the provider chosen below.
        let said = if model.provider == "auto" {
            tr(
                "Automatic is on: it uses Ollama's Gemma if that runs on this computer, otherwise a built-in model (a one-time download, then it runs offline). To use a provider with your own key instead, choose it here.",
            )
        } else {
            tr(
                "Automatic is off: the provider chosen below is used. Choose Automatic to use Ollama's Gemma if it runs on this computer, otherwise a built-in model.",
            )
        };
        ui.label(RichText::new(said).weak());
        // OM-26: what this computer is, and what to download for it.
        ui.add_space(6.0);
        #[cfg(not(target_arch = "wasm32"))]
        computer_block(ui, &mut local);
    } else {
        ui.label(
            RichText::new(tr("In the browser, pick a provider and paste your own key, or use a model server on this computer."))
                .weak(),
        );
        ui.label(RichText::new(tr(FIND_IN_BROWSER)).weak());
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
