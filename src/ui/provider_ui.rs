//! Choosing the assistant's provider, key and model (UX-43, UX-45):
//! shared by the desktop's Assistant tab and the browser's. The model is
//! picked from the list the provider returns for the key, never typed.

use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;

use crate::assistant::ModelSettings;
use crate::assistant::discover::{self, List, Shared};
use crate::assistant::presets::{self, PRESETS, Protocol, api_root, pick};
use crate::i18n::{tr, tr_args};

/// The model list of the provider shown, and what it was fetched for.
#[derive(Default)]
pub struct Discovery {
    shared: Shared,
    /// (provider, key, server) of the last fetch.
    fetched_for: Option<(String, String, String)>,
    /// The list's first arrival has chosen the model.
    applied: bool,
    filter: String,
}

impl Discovery {
    /// Forgets the list (the provider or the key changed).
    pub fn reset(&mut self) {
        self.fetched_for = None;
        self.applied = false;
        *self.shared.lock().unwrap() = List::Idle;
    }

    pub fn list(&self) -> List {
        self.shared.lock().unwrap().clone()
    }

    /// The provider choice. `desktop` adds what only the desktop has.
    pub fn provider_combo(&mut self, ui: &mut egui::Ui, s: &mut ModelSettings, desktop: bool) {
        // In the browser only the presets can be called (the page's
        // security policy names the hosts).
        if !desktop && presets::preset(&s.provider).is_none() && s.provider != presets::LOCAL {
            s.switch("anthropic");
        }
        let name = |id: &str| -> String {
            match id {
                "auto" => tr("Automatic").into(),
                "local" => tr("Built in (Qwen3-VL)").into(),
                "ollama" => tr("Ollama (on this computer)").into(),
                "custom" => tr("Custom endpoint").into(),
                presets::LOCAL => tr("Local server (this computer)").into(),
                id => presets::preset(id).map_or(id.into(), |p| p.name.into()),
            }
        };
        let mut chosen = s.provider.clone();
        ui.horizontal(|ui| {
            ui.label(tr("Provider"));
            egui::ComboBox::from_id_salt("provider")
                .selected_text(name(&s.provider))
                .width(200.0)
                .show_ui(ui, |ui| {
                    if desktop {
                        for id in ["auto", "local", "ollama"] {
                            ui.selectable_value(&mut chosen, id.into(), name(id));
                        }
                        ui.separator();
                    }
                    for p in PRESETS {
                        ui.selectable_value(&mut chosen, p.id.into(), p.name);
                    }
                    ui.separator();
                    if desktop {
                        ui.selectable_value(&mut chosen, "custom".into(), name("custom"));
                    } else {
                        ui.selectable_value(
                            &mut chosen,
                            presets::LOCAL.into(),
                            name(presets::LOCAL),
                        );
                    }
                });
        });
        if chosen != s.provider {
            s.switch(&chosen);
            self.reset();
        }
    }

    /// Key, server (custom) and model of a provider that takes a key.
    pub fn hosted(&mut self, ui: &mut egui::Ui, s: &mut ModelSettings) {
        let preset = presets::preset(&s.provider);
        if let Some(p) = preset {
            ui.label(RichText::new(tr(p.note)).weak().small());
        } else if s.provider == presets::LOCAL {
            ui.label(
                RichText::new(tr("A model server running on this computer (Ollama, LM Studio, llama.cpp). Nothing leaves your machine. The server must allow requests from this page."))
                    .weak()
                    .small(),
            );
        } else {
            ui.label(
                RichText::new(tr("Any server that speaks the OpenAI protocol: a cheap hosted model, or your own."))
                    .weak()
                    .small(),
            );
        }
        let mut changed_server = false;
        let local = s.provider == presets::LOCAL;
        if local {
            let mut port = presets::local_port(&s.url).unwrap_or(11434);
            ui.horizontal(|ui| {
                ui.label(tr("Port"));
                let r = ui.add(egui::DragValue::new(&mut port).range(1..=65535));
                changed_server = r.changed() && !r.dragged();
                for (name, p) in presets::LOCAL_SERVERS {
                    if ui.selectable_label(port == *p, *name).clicked() {
                        port = *p;
                        changed_server = true;
                    }
                }
            });
            s.url = format!("http://127.0.0.1:{port}");
        } else if preset.is_none() {
            ui.horizontal(|ui| {
                ui.label(tr("Server"));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut s.url)
                        .hint_text("https://api.example.com/v1")
                        .desired_width(220.0),
                );
                changed_server = r.lost_focus();
            });
        }
        let mut key_done = false;
        ui.horizontal(|ui| {
            let label = ui.label(tr("API key"));
            // UX-132: named by its label (its value is never told).
            let r = ui
                .add(
                    egui::TextEdit::singleline(&mut s.key)
                        .password(true)
                        .desired_width(200.0),
                )
                .labelled_by(label.id);
            key_done = r.lost_focus();
            if ui
                .add_enabled(!s.key.is_empty(), egui::Button::new(tr("Forget key")))
                .on_hover_text(tr("Remove the key from this browser or computer"))
                .clicked()
            {
                s.key.clear();
                self.reset();
            }
        });
        if let Some(p) = preset {
            ui.hyperlink_to(tr("Get an API key"), p.key_page);
        }
        if !local {
            ui.label(
            RichText::new(tr(
                "The key stays on this device and is sent only to this provider. Requests are billed to your account there.",
            ))
            .weak()
            .small(),
        );
        }

        let (protocol, root) = match preset {
            Some(p) => (p.protocol, p.root.to_string()),
            None if local => (
                Protocol::OpenAi,
                presets::local_root(presets::local_port(&s.url).unwrap_or(11434)),
            ),
            None => (Protocol::OpenAi, api_root(&s.url)),
        };
        let want = (s.provider.clone(), s.key.clone(), root.clone());
        let can = !s.key.is_empty() || preset.is_none();
        let stale = self.fetched_for.as_ref() != Some(&want);
        // Fetch when a key was just entered, or a saved one is first shown.
        if can && stale && (key_done || changed_server || !ui.memory(|m| m.focused().is_some())) {
            self.fetched_for = Some(want);
            self.applied = false;
            let ctx = ui.ctx().clone();
            discover::fetch(
                protocol,
                root,
                s.key.clone(),
                self.shared.clone(),
                move || ctx.request_repaint(),
            );
        }
        self.model_row(ui, s, preset.map_or("", |p| p.default_model), can);
    }

    fn model_row(&mut self, ui: &mut egui::Ui, s: &mut ModelSettings, default: &str, can: bool) {
        let mut failed = None;
        ui.horizontal(|ui| {
            ui.label(tr("Model"));
            match self.list() {
                List::Idle => {
                    ui.label(
                        RichText::new(if can {
                            s.model.clone()
                        } else {
                            tr("Enter your key to list the models").into()
                        })
                        .weak(),
                    );
                }
                List::Loading => {
                    ui.spinner();
                    ui.label(RichText::new(tr("Loading the models…")).weak());
                }
                List::Ready(list) => {
                    if !self.applied {
                        s.model = pick(&s.model, default, &list);
                        self.applied = true;
                    }
                    let filter = &mut self.filter;
                    egui::ComboBox::from_id_salt("model")
                        .selected_text(s.model.clone())
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            if list.len() > 12 {
                                ui.add(egui::TextEdit::singleline(filter).hint_text(tr_args(
                                    "{icon} {n} models…",
                                    &[("icon", &icon::MAGNIFYING_GLASS), ("n", &list.len())],
                                )));
                            }
                            let f = filter.to_ascii_lowercase();
                            egui::ScrollArea::vertical()
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    for m in list
                                        .iter()
                                        .filter(|m| {
                                            f.is_empty() || m.id.to_ascii_lowercase().contains(&f)
                                        })
                                        .take(300)
                                    {
                                        ui.selectable_value(&mut s.model, m.id.clone(), &m.id);
                                    }
                                });
                        });
                }
                List::Failed(why) => {
                    ui.label(RichText::new(s.model.clone()).weak());
                    failed = Some(why);
                }
            }
            if can
                && ui
                    .button(icon::ARROWS_CLOCKWISE)
                    .on_hover_text(tr("Fetch the model list again"))
                    .clicked()
            {
                self.fetched_for = None;
            }
        });
        // The list failed: typing is the way out.
        if let Some(why) = failed {
            let why = if s.provider == presets::LOCAL {
                tr_args(
                    "{why} Is the server running, and does it allow requests from this page? (Ollama: set OLLAMA_ORIGINS to this site's address.) {network}",
                    &[
                        ("why", &crate::i18n::shown(&why)),
                        ("network", &tr(presets::LOCAL_NETWORK)),
                    ],
                )
            } else {
                crate::i18n::shown(&why)
            };
            ui.add(
                egui::Label::new(
                    RichText::new(why)
                        .color(Color32::from_rgb(220, 120, 60))
                        .small(),
                )
                .wrap(),
            );
            ui.horizontal(|ui| {
                ui.label(tr("Type one"));
                ui.add(egui::TextEdit::singleline(&mut s.model).desired_width(200.0));
            });
        }
    }
}

/// AS-31, AS-36: the picture model, below the chat model's settings: a
/// hosted one with the person's key, or a server on this computer.
pub fn pictures_row(ui: &mut egui::Ui, s: &mut ModelSettings) {
    use crate::assistant::picture;
    ui.separator();
    ui.label(RichText::new(tr("Pictures")).strong());
    ui.label(
        RichText::new(tr(
            "To add, replace or change things in a picture, the assistant needs a picture model: a hosted one with your key (pay as you go, no subscription), or one running on this computer.",
        ))
        .weak()
        .small(),
    );
    ui.horizontal(|ui| {
        ui.label(tr("Picture model"));
        let name = picture::PROVIDERS
            .iter()
            .find(|(id, _)| *id == s.picture_provider)
            .map_or("Google Gemini", |(_, n)| tr(n));
        let mut chosen = s.picture_provider.clone();
        egui::ComboBox::from_id_salt("picture-provider")
            .selected_text(name)
            .show_ui(ui, |ui| {
                for (id, n) in picture::PROVIDERS {
                    // The built-in picture model is the desktop app's.
                    if id == "builtin" && cfg!(target_arch = "wasm32") {
                        continue;
                    }
                    ui.selectable_value(&mut chosen, id.to_string(), tr(n));
                }
            });
        if chosen != s.picture_provider {
            s.switch_pictures(&chosen);
        }
    });
    if s.picture_provider == "local" {
        ui.horizontal(|ui| {
            ui.label(tr("Server"));
            let r = ui.add(
                egui::TextEdit::singleline(&mut s.picture_url)
                    .hint_text(picture::LOCAL_URL)
                    .desired_width(220.0),
            );
            super::widgets::named(r, tr("Picture server address"));
        });
        ui.label(
            RichText::new(tr(
                "stable-diffusion.cpp's sd-server with an editing model such as FLUX.2 klein (free, Apache-2.0), on this computer or your network. Nothing leaves your machine.",
            ))
            .weak()
            .small(),
        );
        return;
    }
    let (who, page) = if s.picture_provider == "openai" {
        ("OpenAI", picture::OPENAI_KEY_PAGE)
    } else {
        ("Google", picture::KEY_PAGE)
    };
    ui.horizontal(|ui| {
        ui.label(tr_args("{who} key", &[("who", &who)]));
        let inherited = s.picture_key.is_empty() && !s.picture_key().is_empty();
        let r = ui.add(
            egui::TextEdit::singleline(&mut s.picture_key)
                .password(true)
                .hint_text(if inherited {
                    tr("using your chat key")
                } else {
                    ""
                })
                .desired_width(200.0),
        );
        super::widgets::named(r, tr("Key for pictures"));
        if ui
            .add_enabled(
                !s.picture_key.is_empty(),
                egui::Button::new(tr("Forget key")),
            )
            .on_hover_text(tr("Remove the pictures key from this browser or computer"))
            .clicked()
        {
            s.picture_key.clear();
        }
    });
    ui.hyperlink_to(tr("Get an API key"), page);
    ui.label(
        RichText::new(tr_args(
            "The key stays on this device and is sent only to {who}. Pictures are billed to your account there, a few cents each.",
            &[("who", &who)],
        ))
        .weak()
        .small(),
    );
}
