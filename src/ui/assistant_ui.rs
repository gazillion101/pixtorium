//! The prompt bar and the Assistant panel: ask in words, a language model
//! edits through the editor's tools (in-process MCP), and the transcript
//! shows each step.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;

use super::App;
use super::agent::Request;
use crate::assistant::provider::{Anthropic, OpenAiCompatible, Provider, Turn};
use crate::assistant::{self, ModelSettings, Step};
use crate::i18n::{n_, shown, tr, tr_args};
use crate::ops::develop::suggest::Suggestion;

/// The model the settings name.
pub fn make_provider(s: &ModelSettings) -> Box<dyn Provider> {
    use crate::assistant::presets::{Protocol, api_root, preset};
    match (s.provider.as_str(), preset(&s.provider)) {
        ("local", _) => Box::new(crate::assistant::provider::Builtin),
        ("auto", _) => Box::new(crate::assistant::provider::Auto::new(&s.url)),
        (_, Some(p)) if p.protocol == Protocol::Anthropic => Box::new(Anthropic {
            model: s.model.clone(),
            api_key: s.key.clone(),
        }),
        (id, found) => Box::new(OpenAiCompatible {
            base_url: found.map_or_else(|| api_root(&s.url), |p| p.root.to_string()),
            model: s.model.clone(),
            api_key: (!s.key.is_empty()).then(|| s.key.clone()),
            label: match (id, found) {
                ("ollama", _) => "Ollama".into(),
                (_, Some(p)) => p.name.into(),
                _ => s.url.clone(),
            },
            no_thinking: id == "ollama",
        }),
    }
}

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

struct Running {
    events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
    /// The conversation as it was before this request, and the request:
    /// what Stop leaves (AS-84), since the worker's copy may be held up.
    before: Vec<Turn>,
    prompt: String,
}

/// AS-84: said when Stop ends a request.
pub const STOPPED: &str =
    n_("Stopped. What it already did stays: undo it in the History tab if you do not want it.");

/// What a local Ollama has: (installed, loaded now).
type OllamaModels = (Vec<String>, Vec<String>);

/// A download of the built-in model: its progress and its outcome.
type Download = (
    Arc<crate::assistant::local::Progress>,
    Receiver<Result<(), String>>,
);

/// A download's progress bar and Cancel; its outcome once it ended.
fn progress_row(ui: &mut egui::Ui, (p, rx): &Download) -> Option<Result<(), String>> {
    let (done, total) = (
        p.done.load(Ordering::Relaxed),
        p.total.load(Ordering::Relaxed),
    );
    let frac = if total > 0 {
        done as f32 / total as f32
    } else {
        0.0
    };
    ui.horizontal(|ui| {
        ui.add(
            egui::ProgressBar::new(frac)
                .text(tr_args(
                    "{done} of {total} GB",
                    &[
                        ("done", &format!("{:.1}", done as f64 / 1e9)),
                        ("total", &format!("{:.1}", total as f64 / 1e9)),
                    ],
                ))
                .desired_width(200.0),
        );
        if ui.button(tr("Cancel")).clicked() {
            p.cancel.store(true, Ordering::Relaxed);
        }
    });
    ui.ctx().request_repaint_after(Duration::from_millis(250));
    rx.try_recv().ok()
}

/// The assistant's state in the app.
pub struct Assist {
    pub lines: Vec<Line>,
    pub input: String,
    history: Vec<Turn>,
    running: Option<Running>,
    /// Requests from the assistant to the editor (handled with agents').
    pub tx: Sender<Request>,
    pub rx: Receiver<Request>,
    pub show_settings: bool,
    /// Guide me: the assistant opens operations and explains, the user
    /// applies them.
    pub guided: bool,
    /// Suggestion chips for (image, version, steps).
    chips: Option<(ChipKey, Vec<Suggestion>)>,
    /// AS-139: a question asked while the built-in model is not
    /// downloaded: kept, and asked once the model is here.
    waiting: Option<String>,
    /// AS-141: the built-in model's download has just finished.
    downloaded: bool,
    /// The built-in model's download, while it runs.
    download: Option<Download>,
    download_error: Option<String>,
    /// AS-100: the finding models' download, while it runs.
    eyes_download: Option<Download>,
    /// AS-149: the built-in model's download brings the finding models.
    download_with_eyes: bool,
    /// AS-149: the disk's free bytes and when they were read.
    free_seen: Option<(std::time::Instant, Option<u64>)>,
    /// AS-149: this frame, the built-in model's offer or download covers
    /// the finding models, so their own offer is not shown beside it.
    covers_eyes: bool,
    eyes_error: Option<String>,
    /// OM-29: the built-in picture model's download.
    generator_download: Option<Download>,
    generator_error: Option<String>,
    /// OM-30: a model whose removal is asked to be confirmed.
    remove_ask: Option<&'static str>,
    /// What the last removal freed, in words.
    removed: Option<String>,
    /// AS-81: what this computer can run, looked up once.
    hardware_advice: Option<(Option<u64>, usize)>,
    /// What a local Ollama offers (installed, loaded), looked up in the
    /// background: None until known, Some(None) when no Ollama answered.
    ollama: Option<Option<OllamaModels>>,
    ollama_rx: Option<(String, Receiver<Option<OllamaModels>>)>,
    /// AS-112: speaking into the input box.
    #[cfg(not(target_arch = "wasm32"))]
    pub voice: Voice,
    /// AS-112: the listening was started by holding F8, so letting go of
    /// it stops it.
    #[cfg(not(target_arch = "wasm32"))]
    pub voice_by_key: bool,
}

/// AS-112: what the microphone button is doing.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub enum Voice {
    #[default]
    Idle,
    /// The speech model is offered for download (the person asked to speak
    /// without it).
    Offer,
    Downloading(Download),
    Listening(crate::assistant::voice::Recording),
    /// The words are being worked out.
    Hearing(Receiver<Result<String, String>>),
    Failed(String),
}

/// AS-138: which built-in model runs: Automatic (by this computer's
/// memory), Pixtorium Assistant 4B or Pixtorium Assistant 2B.
fn builtin_combo(ui: &mut egui::Ui, s: &mut ModelSettings) {
    use crate::assistant::{BuiltinChoice as C, local};
    let memory = local::this_memory();
    let name = |c: C| -> String {
        match c {
            C::Automatic => tr_args(
                "Automatic ({model})",
                &[("model", &local::wanted(C::Automatic, memory).name)],
            ),
            C::Assistant4B => local::ASSISTANT_4B.name.into(),
            C::Assistant2B => local::ASSISTANT_2B.name.into(),
        }
    };
    let help = tr_args(
        "Automatic uses {small} on a computer with less than {gb} GB of memory, and {large} on others. A model chosen here is downloaded when you ask; the other one, if it is on this computer, is kept.",
        &[
            ("small", &local::ASSISTANT_2B.name),
            ("large", &local::ASSISTANT_4B.name),
            ("gb", &(local::COMFORTABLE_MEMORY >> 30)),
        ],
    );
    let before = s.builtin;
    ui.horizontal(|ui| {
        ui.label(tr("Built-in model"));
        let r = egui::ComboBox::from_id_salt("builtin-model")
            .selected_text(name(s.builtin))
            .width(200.0)
            .show_ui(ui, |ui| {
                for c in C::ALL {
                    ui.selectable_value(&mut s.builtin, c, name(c));
                }
            })
            .response
            .on_hover_text(help);
        super::widgets::named_combo(r, tr("Built-in model"));
    });
    if s.builtin != before {
        local::set_choice(s.builtin);
    }
}

/// What the chips were worked out for: document, version, history length.
pub type ChipKey = (u64, u64, usize);

/// UX-95: the chips already worked out, when they are still
/// right, or (while the assistant works) whatever there is, so they do not
/// come and go. None: work them out now.
pub fn keep_chips(
    cached: Option<&(ChipKey, Vec<Suggestion>)>,
    key: ChipKey,
    busy: bool,
) -> Option<Vec<Suggestion>> {
    match cached {
        Some((k, s)) if *k == key || busy => Some(s.clone()),
        _ => None,
    }
}

impl Assist {
    pub fn new() -> Assist {
        let (tx, rx) = mpsc::channel();
        Assist {
            lines: Vec::new(),
            input: String::new(),
            history: Vec::new(),
            running: None,
            tx,
            rx,
            show_settings: false,
            guided: false,
            chips: None,
            waiting: None,
            downloaded: false,
            download: None,
            download_error: None,
            eyes_download: None,
            download_with_eyes: false,
            free_seen: None,
            covers_eyes: false,
            eyes_error: None,
            generator_download: None,
            generator_error: None,
            remove_ask: None,
            removed: None,
            hardware_advice: None,
            ollama: None,
            ollama_rx: None,
            #[cfg(not(target_arch = "wasm32"))]
            voice: Voice::Idle,
            #[cfg(not(target_arch = "wasm32"))]
            voice_by_key: false,
        }
    }

    /// The built-in model: downloaded? found? A download button if not.
    fn local_status(&mut self, ui: &mut egui::Ui, choice: assistant::BuiltinChoice) {
        use crate::assistant::local;
        // AS-139: while a question waits for the model, the offer and the
        // download's progress are under the question.
        if self.waiting.is_some() {
            self.covers_eyes = self.download_with_eyes || !local::model_ready();
            return;
        }
        if let Some(d) = &self.download {
            self.covers_eyes = self.download_with_eyes;
            if let Some(r) = progress_row(ui, d) {
                // AS-141: the model reads its prompt now, not when asked.
                self.downloaded = r.is_ok();
                self.download_error = r.err();
                self.download = None;
                self.download_with_eyes = false;
            }
            return;
        }
        let wanted = local::wanted_for(choice);
        if !local::model_ready() {
            // AS-149: one offer for all of the first download.
            self.covers_eyes = true;
            ui.label(RichText::new(local::offer(true, wanted, self.eyes_to_come())).weak());
            // AS-81: a computer the model will crawl on is told so
            // before the download; the choice stays the person's. AS-138:
            // only the 4B is meant, so only where it is chosen.
            let (memory, cores) = *self.hardware_advice.get_or_insert_with(|| {
                (
                    local::this_memory(),
                    std::thread::available_parallelism().map_or(1, |n| n.get()),
                )
            });
            let hw = crate::hardware::detect();
            if hw.devices_known
                && hw.tier() >= crate::hardware::Tier::C
                && local::advice_applies(choice, memory)
                && let Some(a) = local::hardware_advice_shown(memory, cores)
            {
                ui.label(RichText::new(a).color(Color32::from_rgb(220, 120, 60)));
            }
            self.download_button(ui, choice);
        } else {
            // AS-83: always say where the model stands.
            let status = local::status();
            if status == local::Status::NoServer {
                ui.label(
                    RichText::new(tr(local::NO_SERVER)).color(Color32::from_rgb(220, 120, 60)),
                );
            } else if let Some(line) = status.line() {
                ui.label(RichText::new(format!("{} {}", icon::CHECK_CIRCLE, shown(line))).weak());
            }
            if status == local::Status::Starting {
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
            // AS-103, AS-135: an earlier built-in model still runs; the
            // new one is offered in its place. AS-138: so is the chosen
            // built-in model while the other one runs; both are kept.
            match local::runs_instead(choice) {
                // AS-147: an earlier version of the chosen model.
                Some(local::Runs::Earlier(earlier)) if earlier.name == wanted.name => {
                    ui.label(
                        RichText::new(tr_args(
                            "A newer {new} is ready (about {gb} GB): it answers better. Until it is downloaded, the one you have runs; then the earlier one is removed.",
                            &[
                                ("new", &wanted.name),
                                ("gb", &format!("{:.0}", wanted.download_gb)),
                            ],
                        ))
                        .weak(),
                    );
                    self.download_button(ui, choice);
                }
                Some(local::Runs::Earlier(earlier)) => {
                    ui.label(
                        RichText::new(tr_args(
                            "{new} is the built-in model now: it was made for Pixtorium and answers better. Once it is downloaded, {old} is removed.",
                            &[("new", &wanted.name), ("old", &earlier.name)],
                        ))
                        .weak(),
                    );
                    self.download_button(ui, choice);
                }
                Some(local::Runs::Builtin(other)) => {
                    ui.label(
                        RichText::new(tr_args(
                            "{old} runs until {new} is downloaded (about {gb} GB). Both stay on this computer, so you can switch back in the settings.",
                            &[
                                ("new", &wanted.name),
                                ("old", &other.name),
                                ("gb", &format!("{:.0}", wanted.download_gb)),
                            ],
                        ))
                        .weak(),
                    );
                    self.download_button(ui, choice);
                }
                None => {}
            }
        }
        if let Some(e) = &self.download_error {
            ui.label(RichText::new(shown(e)).color(Color32::from_rgb(220, 90, 60)));
        }
    }

    /// AS-139: under a question that waits for the built-in model: the
    /// offer to download it, then the download's progress. True once the
    /// model is here and the question can be asked.
    fn waiting_row(&mut self, ui: &mut egui::Ui, choice: assistant::BuiltinChoice) -> bool {
        use crate::assistant::local;
        if self.waiting.is_none() {
            return false;
        }
        if let Some(d) = &self.download {
            if let Some(r) = progress_row(ui, d) {
                self.download_error = r.err();
                self.download = None;
                self.download_with_eyes = false;
            }
            ui.label(
                RichText::new(tr(
                    "Your question is asked as soon as the download finishes.",
                ))
                .weak(),
            );
            return false;
        }
        if local::model_ready() {
            return true;
        }
        let wanted = local::wanted_for(choice);
        ui.label(local::offer(true, wanted, self.eyes_to_come()));
        if let Some(e) = &self.download_error {
            ui.label(RichText::new(shown(e)).color(Color32::from_rgb(220, 90, 60)));
        }
        ui.horizontal(|ui| {
            self.download_button(ui, choice);
            if ui.button(tr("Not now")).clicked() {
                self.waiting = None;
            }
        });
        false
    }

    /// AS-139: the question that waited for the model, to be asked now;
    /// its line in the conversation goes, as asking writes it again.
    fn take_waiting(&mut self) -> Option<String> {
        let q = self.waiting.take()?;
        if let Some(i) = self
            .lines
            .iter()
            .rposition(|l| matches!(l, Line::You(t) if *t == q))
        {
            self.lines.remove(i);
        }
        Some(q)
    }

    /// The built-in model's Download button.
    fn download_button(&mut self, ui: &mut egui::Ui, choice: assistant::BuiltinChoice) {
        use crate::assistant::local;
        let wanted = local::wanted_for(choice);
        // AS-149: a disk without room is said here, before the download.
        let need = local::download_bytes(wanted, self.eyes_to_come());
        let full = local::no_room(true, need, self.free_space());
        if let Some(full) = &full {
            ui.label(RichText::new(full.as_str()).color(Color32::from_rgb(220, 120, 60)));
        }
        if ui
            .add_enabled(
                full.is_none(),
                egui::Button::new(format!(
                    "{} {}",
                    icon::DOWNLOAD_SIMPLE,
                    tr_args("Download {model}", &[("model", &wanted.name)])
                )),
            )
            .clicked()
        {
            self.download_model(choice);
        }
    }

    /// AS-149: the megabytes of finding models the built-in model's
    /// download brings: those missing, unless their own download runs.
    fn eyes_to_come(&self) -> u32 {
        if self.eyes_download.is_some() {
            0
        } else {
            crate::assistant::eyes::missing_megabytes()
        }
    }

    /// AS-149: the disk's free bytes, looked up again every few seconds
    /// (the person may be freeing space to make room).
    fn free_space(&mut self) -> Option<u64> {
        match self.free_seen {
            Some((at, free)) if at.elapsed() < Duration::from_secs(3) => free,
            _ => {
                let free = crate::assistant::local::free_space();
                self.free_seen = Some((std::time::Instant::now(), free));
                free
            }
        }
    }

    /// Starts the download of the built-in model wanted for `choice`,
    /// unless a download runs.
    pub fn download_model(&mut self, choice: assistant::BuiltinChoice) {
        use crate::assistant::local;
        if self.download.is_some() {
            return;
        }
        // AS-138: the model chosen when the download starts.
        let wanted = local::wanted_for(choice);
        // AS-149: the finding models come in the same download.
        let also = if self.eyes_download.is_some() {
            Vec::new()
        } else {
            crate::assistant::eyes::missing_files()
        };
        self.download_with_eyes = !also.is_empty();
        let p = Arc::new(local::Progress::default());
        let (tx, rx) = mpsc::channel();
        let q = p.clone();
        std::thread::spawn(move || {
            let _ = tx.send(local::download_with(wanted, &also, &q));
        });
        self.download = Some((p, rx));
        self.download_error = None;
    }

    /// AS-100: starts the finding models' download, unless it runs.
    pub fn download_eyes(&mut self) {
        if self.eyes_download.is_some() {
            return;
        }
        let p = Arc::new(crate::assistant::local::Progress::default());
        let (tx, rx) = mpsc::channel();
        let q = p.clone();
        std::thread::spawn(move || {
            let files = crate::assistant::eyes::missing_files();
            let _ = tx.send(crate::assistant::local::download_files(&files, &q));
        });
        self.eyes_download = Some((p, rx));
        self.eyes_error = None;
    }

    /// AS-112: the microphone button beside the input: listen, then put
    /// the words into the box (never send them).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn voice_button(&mut self, ui: &mut egui::Ui, enabled: bool, model_here: bool) {
        use crate::assistant::voice;
        if !voice::AVAILABLE {
            return;
        }
        // What the last step finished with.
        let next = match &mut self.voice {
            Voice::Listening(r) if r.done.load(Ordering::Relaxed) => {
                let err = r.error.lock().unwrap_or_else(|p| p.into_inner()).take();
                match err {
                    Some(e) => Some(Voice::Failed(e)),
                    None => {
                        let samples = r.take();
                        let lang = voice::whisper_language(crate::i18n::current());
                        let (tx, rx) = mpsc::channel();
                        std::thread::spawn(move || {
                            let _ = tx.send(voice::transcribe(&samples, lang));
                        });
                        Some(Voice::Hearing(rx))
                    }
                }
            }
            Voice::Hearing(rx) => match rx.try_recv() {
                Ok(Ok(words)) => {
                    if !words.is_empty() {
                        if !self.input.trim().is_empty() {
                            self.input.push(' ');
                        }
                        self.input.push_str(&words);
                        ui.memory_mut(|m| m.request_focus(egui::Id::new("prompt")));
                    }
                    Some(Voice::Idle)
                }
                Ok(Err(e)) => Some(Voice::Failed(e)),
                Err(_) => None,
            },
            _ => None,
        };
        if let Some(n) = next {
            self.voice = n;
        }
        // AS-112: F8 held to talk: pressed, listening starts (or the
        // model is offered); let go, it stops, as a pause does.
        let (f8_down, f8_up) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::F8) && !i.modifiers.any(),
                i.key_released(egui::Key::F8),
            )
        });
        if f8_down && (enabled || model_here) {
            match &self.voice {
                Voice::Idle | Voice::Failed(_) if !model_here => self.voice = Voice::Offer,
                Voice::Idle | Voice::Failed(_) if enabled => {
                    self.voice = Voice::Listening(voice::Recording::start());
                    self.voice_by_key = true;
                }
                _ => {}
            }
        }
        if f8_up && self.voice_by_key {
            self.voice_by_key = false;
            if let Voice::Listening(r) = &self.voice {
                r.stop.store(true, Ordering::Relaxed);
            }
        }
        let listening = matches!(self.voice, Voice::Listening(_));
        let hearing = matches!(self.voice, Voice::Hearing(_));
        if listening || hearing {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if hearing {
            ui.spinner()
                .on_hover_text(tr("Turning your words into text…"));
            return;
        }
        let mut text = RichText::new(icon::MICROPHONE).size(16.0);
        if listening {
            text = text.color(ui.visuals().error_fg_color);
        }
        let tip = if listening {
            tr("Listening: stops when you pause or let go of F8, or click to stop")
        } else {
            tr("Speak (or hold F8): your words go into the box, to read before you send them")
        };
        let b = ui
            .add_enabled(enabled || listening, egui::Button::new(text))
            .on_hover_text(tip);
        let b = super::widgets::named(b, tr("Speak"));
        if listening {
            // A ring that grows with the voice.
            if let Voice::Listening(r) = &self.voice {
                let l = r.level.load(Ordering::Relaxed) as f32 / 1000.0;
                let c = b.rect.center();
                ui.painter().circle_stroke(
                    c,
                    b.rect.height() * (0.45 + 0.35 * l),
                    egui::Stroke::new(1.5, ui.visuals().error_fg_color),
                );
            }
        }
        if b.clicked() {
            self.voice = match std::mem::take(&mut self.voice) {
                Voice::Listening(r) => {
                    r.stop.store(true, Ordering::Relaxed);
                    Voice::Listening(r)
                }
                Voice::Downloading(d) => Voice::Downloading(d),
                _ if !model_here => Voice::Offer,
                _ => Voice::Listening(voice::Recording::start()),
            };
        }
    }

    /// AS-112: under the input: the speech model's offer and download, or
    /// what went wrong.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn voice_row(&mut self, ui: &mut egui::Ui) {
        use crate::assistant::{local, voice};
        let mut next = None;
        match &self.voice {
            Voice::Offer => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr_args(
                        "Speaking needs a speech model ({mb} MB) that runs on this computer; your voice never leaves it.",
                        &[("mb", &voice::DOWNLOAD_MB.to_string())],
                    ));
                    if ui.button(tr("Download")).clicked() {
                        let p = Arc::new(local::Progress::default());
                        let (tx, rx) = mpsc::channel();
                        let q = p.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(local::download_files(&voice::missing_files(), &q));
                        });
                        next = Some(Voice::Downloading((p, rx)));
                    }
                    if ui.button(tr("Not now")).clicked() {
                        next = Some(Voice::Idle);
                    }
                });
            }
            Voice::Downloading(d) => match progress_row(ui, d) {
                Some(Ok(())) => next = Some(Voice::Listening(voice::Recording::start())),
                Some(Err(e)) => next = Some(Voice::Failed(e)),
                None => {}
            },
            Voice::Failed(e) => {
                let e = e.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        tr_args("Speaking did not work: {why}", &[("why", &e)]),
                    );
                    if ui.small_button(tr("OK")).clicked() {
                        next = Some(Voice::Idle);
                    }
                });
            }
            _ => {}
        }
        if let Some(n) = next {
            self.voice = n;
        }
    }

    /// OM-26: is the built-in assistant's download running?
    pub fn downloading_model(&self) -> bool {
        self.download.is_some()
    }

    /// OM-29: starts the built-in picture model's download, unless it runs.
    pub fn download_generator(&mut self) {
        if self.generator_download.is_some() {
            return;
        }
        let p = Arc::new(crate::assistant::local::Progress::default());
        let (tx, rx) = mpsc::channel();
        let q = p.clone();
        std::thread::spawn(move || {
            let files = crate::assistant::generator::missing_files();
            let _ = tx.send(crate::assistant::local::download_files(&files, &q));
        });
        self.generator_download = Some((p, rx));
        self.generator_error = None;
    }

    /// OM-30: Settings: the models on this computer, what they take, and
    /// what the graphics memory holds now.
    fn models_here(&mut self, ui: &mut egui::Ui, choice: assistant::BuiltinChoice) {
        use crate::assistant::{eyes, generator, local};
        use crate::hardware;
        ui.separator();
        ui.label(RichText::new(tr("Models on this computer")).strong());
        // C6: the graphics memory, and what Pixtorium holds in it.
        let hw = hardware::detect();
        match (hw.best(), hardware::best_free_mib_recent()) {
            (Some(d), Some(free)) => {
                let used = d.total_mib.saturating_sub(free);
                ui.label(
                    RichText::new(tr_args(
                        "{name}: {used} of {total} GB of graphics memory in use.",
                        &[
                            ("name", &d.name),
                            ("used", &format!("{:.1}", used as f32 / 1024.0)),
                            ("total", &format!("{:.0}", d.total_mib as f32 / 1024.0)),
                        ],
                    ))
                    .weak()
                    .small(),
                );
            }
            _ if !hw.devices_known => {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
                ui.label(
                    RichText::new(tr("The graphics device could not be read yet."))
                        .weak()
                        .small(),
                );
            }
            _ => {
                ui.label(
                    RichText::new(tr("No graphics card was found."))
                        .weak()
                        .small(),
                );
            }
        }
        let held: Vec<String> = crate::resources::shared()
            .lock()
            .map(|m| {
                m.loaded_mib()
                    .into_iter()
                    .map(|(id, mib)| {
                        let name = if id == crate::resources::GENERATOR.id {
                            tr("Picture model")
                        } else {
                            tr("Assistant")
                        };
                        format!("{name} ({:.1} GB)", mib as f32 / 1024.0)
                    })
                    .collect()
            })
            .unwrap_or_default();
        ui.label(
            RichText::new(if held.is_empty() {
                tr("Nothing is loaded in memory now.").to_string()
            } else {
                tr_args("In memory now: {list}.", &[("list", &held.join(", "))])
            })
            .weak()
            .small(),
        );
        // The parts: where each stands, with its download or removal.
        let eyes_left = eyes::missing_megabytes();
        let rows: [(&'static str, String, bool, bool, f32); 3] = [
            (
                "assistant",
                tr("Built-in assistant").to_string(),
                local::model_ready(),
                self.downloading_model(),
                // AS-138: what is here (both built-in models, maybe), or
                // the download of the one chosen.
                if local::model_ready() {
                    local::bytes_here() as f32 / 1e9
                } else {
                    local::wanted_for(choice).download_gb
                },
            ),
            (
                "finding",
                tr("Finding models").to_string(),
                eyes_left == 0,
                self.downloading_eyes(),
                1.0,
            ),
            (
                "pictures",
                tr("Picture model").to_string(),
                generator::models_ready(),
                self.downloading_generator(),
                generator::DOWNLOAD_GB,
            ),
        ];
        for (id, title, here, busy, gb) in rows {
            if id == "pictures" && !generator::available() && !here {
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&title).strong());
                if busy {
                    ui.label(tr("Downloading…"));
                } else if here {
                    ui.label(tr_args(
                        "On this computer (about {gb} GB)",
                        &[("gb", &format!("{gb:.0}"))],
                    ));
                    if self.remove_ask == Some(id) {
                        ui.label(tr_args("Remove {what}?", &[("what", &title)]));
                        if ui.button(tr("Yes, remove")).clicked() {
                            let freed = match id {
                                "assistant" => local::remove_model(),
                                "finding" => eyes::remove_models(),
                                _ => generator::remove_models(),
                            };
                            self.removed = Some(tr_args(
                                "Removed {what}: {gb} GB of disk space freed.",
                                &[
                                    ("what", &title),
                                    ("gb", &format!("{:.1}", freed as f64 / 1e9)),
                                ],
                            ));
                            self.remove_ask = None;
                        }
                        if ui.button(tr("Keep")).clicked() {
                            self.remove_ask = None;
                        }
                    } else if ui
                        .button(tr("Remove"))
                        .on_hover_text(tr_args("Remove {what}", &[("what", &title)]))
                        .clicked()
                    {
                        self.remove_ask = Some(id);
                    }
                } else {
                    ui.label(tr_args(
                        "Not downloaded (about {gb} GB)",
                        &[("gb", &format!("{gb:.0}"))],
                    ));
                    if ui
                        .button(format!("{} {}", icon::DOWNLOAD_SIMPLE, tr("Download")))
                        .on_hover_text(tr_args("Download {what}", &[("what", &title)]))
                        .clicked()
                    {
                        match id {
                            "assistant" => self.download_model(choice),
                            "finding" => self.download_eyes(),
                            _ => self.download_generator(),
                        }
                    }
                }
            });
        }
        if let Some(s) = &self.removed {
            ui.label(RichText::new(s.as_str()).weak().small());
        }
    }

    /// OM-29: is the built-in picture model's download running?
    pub fn downloading_generator(&self) -> bool {
        self.generator_download.is_some()
    }

    /// AS-144: in a window that needs the built-in picture model, its
    /// download where the person is: the offer, then its progress.
    pub fn generator_download_row(&mut self, ui: &mut egui::Ui) {
        use crate::assistant::generator;
        if let Some(d) = &self.generator_download {
            if let Some(r) = progress_row(ui, d) {
                self.generator_error = r.err();
                self.generator_download = None;
            }
        } else {
            ui.label(tr_args(
                "The built-in picture model is not downloaded yet: about {gb} GB, once. It runs on this computer, and your pictures never leave it.",
                &[("gb", &format!("{:.0}", generator::DOWNLOAD_GB))],
            ));
            let b = ui.button(format!("{} {}", icon::DOWNLOAD_SIMPLE, tr("Download")));
            if super::widgets::named(b, tr("Download the picture model")).clicked() {
                self.download_generator();
            }
        }
        if let Some(e) = &self.generator_error {
            ui.label(RichText::new(shown(e)).color(Color32::from_rgb(220, 90, 60)));
        }
    }

    /// OM-29: under the picture model's choice, when it is the built-in one:
    /// what it is, where it stands, and the download.
    fn generator_offer(&mut self, ui: &mut egui::Ui) {
        use crate::assistant::generator;
        if let Some(d) = &self.generator_download {
            if let Some(r) = progress_row(ui, d) {
                self.generator_error = r.err();
                self.generator_download = None;
            }
            return;
        }
        ui.label(
            RichText::new(tr(
                "FLUX.2 klein 4B (free, Apache-2.0) runs on this computer when you ask for a picture: your pictures never leave it. It uses graphics memory only while it works, and the assistant steps aside for it if they do not fit together.",
            ))
            .weak()
            .small(),
        );
        if generator::models_ready() {
            ui.label(tr("The picture model is on this computer."));
            if !generator::available() {
                ui.label(
                    RichText::new(tr(
                        "The picture server is not part of this build, or this system cannot run it: picture making on this computer is not available here.",
                    ))
                    .color(Color32::from_rgb(220, 120, 60)),
                );
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(tr_args(
                        "Download the picture model: about {gb} GB, once.",
                        &[("gb", &format!("{:.0}", generator::DOWNLOAD_GB))],
                    ))
                    .weak(),
                );
                let b = ui.button(format!("{} {}", icon::DOWNLOAD_SIMPLE, tr("Download")));
                if super::widgets::named(b, tr("Download the picture model")).clicked() {
                    self.download_generator();
                }
            });
        }
        if let Some(n) = crate::resources::last_note().lock().ok().and_then(|g| *g) {
            ui.label(RichText::new(crate::resources::words(n)).weak().small());
        }
        if let Some(e) = &self.generator_error {
            ui.label(RichText::new(shown(e)).color(Color32::from_rgb(220, 90, 60)));
        }
    }

    /// AS-104: is the finding models' download running?
    pub fn downloading_eyes(&self) -> bool {
        self.eyes_download.is_some() || (self.download.is_some() && self.download_with_eyes)
    }

    /// AS-100: the finding models, offered whichever model answers, while
    /// they are not `here`.
    fn eyes_offer(&mut self, ui: &mut egui::Ui, here: bool) {
        // AS-149: said and fetched with the built-in model, not beside it.
        if std::mem::take(&mut self.covers_eyes) && self.eyes_download.is_none() {
            return;
        }
        if let Some(d) = &self.eyes_download {
            if let Some(r) = progress_row(ui, d) {
                self.eyes_error = r.err();
                self.eyes_download = None;
            }
            return;
        }
        if !here {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(tr(
                        "Find things by name on this computer: about 1 GB, once.",
                    ))
                    .weak(),
                );
                let b = ui.button(format!("{} {}", icon::DOWNLOAD_SIMPLE, tr("Download")));
                if super::widgets::named(b, tr("Download the finding models")).clicked() {
                    self.download_eyes();
                }
            });
        }
        if let Some(e) = &self.eyes_error {
            ui.label(RichText::new(shown(e)).color(Color32::from_rgb(220, 90, 60)));
        }
    }

    /// Looks up Ollama's models at `url` (again), off the UI thread.
    fn refresh_ollama(&mut self, url: &str) {
        let (tx, rx) = mpsc::channel();
        let u = url.to_string();
        std::thread::spawn(move || {
            let _ = tx.send(crate::assistant::provider::ollama_models(&u));
        });
        self.ollama_rx = Some((url.to_string(), rx));
    }

    /// The Ollama lookup's result, starting one if there is none for `url`.
    fn ollama_for(&mut self, url: &str) -> Option<&Option<OllamaModels>> {
        if let Some((u, rx)) = &self.ollama_rx
            && let Ok(r) = rx.try_recv()
        {
            if u == url {
                self.ollama = Some(r);
            }
            self.ollama_rx = None;
        }
        if self.ollama.is_none() && self.ollama_rx.is_none() {
            self.refresh_ollama(url);
        }
        self.ollama.as_ref()
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// Starts answering `prompt` on a worker thread.
    pub fn ask(&mut self, prompt: String, settings: &ModelSettings, ctx: &egui::Context) {
        if self.busy() || prompt.trim().is_empty() {
            return;
        }
        self.lines.push(Line::You(prompt.clone()));
        let (etx, erx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let before = self.history.clone();
        let asked = prompt.clone();
        let mut history = std::mem::take(&mut self.history);
        let mut provider = make_provider(settings);
        let short = settings.short_prompt;
        let generator = crate::assistant::provider::make_generator(settings);
        let guided = self.guided;
        let to_editor = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("assistant".into())
            .spawn(move || {
                let mut mcp = |body: &str| -> Option<String> {
                    let (reply_tx, reply_rx) = mpsc::channel();
                    to_editor
                        .send(Request {
                            body: body.to_string(),
                            reply: reply_tx,
                        })
                        .ok()?;
                    ctx.request_repaint();
                    reply_rx
                        .recv_timeout(Duration::from_secs(600))
                        .ok()
                        .flatten()
                };
                let report_tx = etx.clone();
                let report_ctx = ctx.clone();
                let mut report = |s: Step| {
                    let _ = report_tx.send(Event::Step(s));
                    report_ctx.request_repaint();
                };
                // AS-107: on this thread, the run's prompt.
                crate::assistant::short::set(short);
                if let Some(note) = provider.prepare() {
                    report(Step::Said(note));
                }
                let r = assistant::run_with(
                    provider.as_mut(),
                    &mut history,
                    &prompt,
                    &mut mcp,
                    &mut report,
                    &stop,
                    guided,
                    generator
                        .as_deref()
                        .map(|g| g as &dyn crate::assistant::picture::Generator),
                );
                let _ = etx.send(Event::Finished(r, history));
                ctx.request_repaint();
            })
            .ok();
        self.running = Some(Running {
            events: erx,
            cancel,
            before,
            prompt: asked,
        });
    }

    /// AS-84: Stop ends the request at once. The worker may still be
    /// waiting for the provider; it is left to finish on its own and does
    /// nothing more (it looks at `cancel` before every step), and what it
    /// would report is dropped.
    pub fn stop(&mut self) {
        let Some(r) = self.running.take() else { return };
        r.cancel.store(true, Ordering::Relaxed);
        // Steps it reported before Stop still show.
        for e in r.events.try_iter() {
            if let Event::Step(s) = e {
                self.lines.push(Line::Step(s));
            }
        }
        self.history = r.before;
        if !self.history.is_empty() {
            self.history.push(Turn::User(r.prompt));
            self.history
                .push(Turn::Assistant(crate::assistant::provider::Reply {
                    text: "(Stopped by the person before it was finished.)".into(),
                    calls: Vec::new(),
                    // AS-110: what a stopped run left is not known.
                    seen: None,
                }));
        }
        self.lines.push(Line::Problem(STOPPED.into()));
    }

    /// Forgets the conversation.
    pub fn clear(&mut self) {
        if !self.busy() {
            self.lines.clear();
            self.history.clear();
            self.waiting = None;
        }
    }

    /// Takes in what the worker reported.
    pub fn poll(&mut self) {
        let Some(r) = &self.running else { return };
        let mut done = None;
        for e in r.events.try_iter() {
            match e {
                Event::Step(s) => self.lines.push(Line::Step(s)),
                Event::Finished(res, history) => done = Some((res, history)),
            }
        }
        if let Some((Err(e), _)) = &done
            && crate::assistant::local::says_not_downloaded(e)
        {
            // AS-139: no dead end; the question waits for the model, and
            // the conversation is as it was before it.
            let r = self.running.take().expect("running");
            self.history = r.before;
            self.waiting = Some(r.prompt);
            return;
        }
        if let Some((res, history)) = done {
            self.history = history;
            self.lines.push(match res {
                Ok(t) if t.is_empty() => Line::Answer("Done.".into()),
                Ok(t) => Line::Answer(t),
                Err(e) => Line::Problem(assistant::presets::explain(&e)),
            });
            self.running = None;
        }
    }
}

impl App {
    /// AS-128, AS-141: in the background, the built-in model reads and
    /// saves its prompt where it is the one that will answer and has not
    /// read this prompt yet, so the first question does not wait for it.
    pub(super) fn read_prompt_ahead(model: &ModelSettings) {
        let (provider, url, short) = (
            model.provider.clone(),
            model.url.clone(),
            model.short_prompt,
        );
        let _ = std::thread::Builder::new()
            .name("prompt reading".into())
            .spawn(move || crate::assistant::local::warm_up_for(&provider, &url, short));
    }

    /// The prompt bar under the picture.
    /// Suggestions for the active picture, worked out once per version.
    /// The chips to show. While the assistant works they stay as they
    /// were (shown disabled, UX-95): removing them and recomputing at
    /// every step made them blink and the bar jump.
    fn suggestions(&mut self, busy: bool) -> Vec<Suggestion> {
        let Some(d) = self.docs.get(self.active) else {
            return Vec::new();
        };
        let key = (d.id, d.version, d.history().len());
        if let Some(s) = keep_chips(self.assist.chips.as_ref(), key, busy) {
            return s;
        }
        let s = crate::ops::develop::suggest::suggest(&d.composite());
        self.assist.chips = Some((key, s.clone()));
        s
    }

    /// A suggestion chip clicked: done at once, or opened in Guide me.
    fn take_suggestion(&mut self, s: &Suggestion) {
        let Some(op) = crate::engine::catalog::find(s.op) else {
            return;
        };
        let params = s.params.as_object().cloned().unwrap_or_default();
        if self.assist.guided {
            let mut full = super::catalog_ui::defaults(op);
            full.extend(params);
            self.dialog = Some(super::Dialog::Catalog(op, full));
            self.panel.tab = super::shell::DockTab::Operation;
            self.panel.visible = true;
        } else if self.job.is_none() {
            self.run_catalog(op, params);
            // Say what was done, as Apply does (UX-67).
            self.notify_applied(op.title);
        }
    }

    pub(super) fn prompt_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let busy = self.assist.busy();
        // Suggestion chips from a quick look at the picture.
        let working = busy || self.job.is_some();
        let chips = self.suggestions(working);
        if !chips.is_empty() {
            let mut take = None;
            ui.horizontal_wrapped(|ui| {
                ui.add_space(30.0);
                for s in &chips {
                    let b =
                        egui::Button::new(RichText::new(tr(s.label)).small()).corner_radius(10.0);
                    if ui
                        .add_enabled(!working, b)
                        .on_hover_text(shown(&s.why))
                        .clicked()
                    {
                        take = Some(s.clone());
                    }
                }
            });
            if let Some(s) = take {
                self.take_suggestion(&s);
            }
            ui.add_space(2.0);
        }
        ui.horizontal(|ui| {
            let sparkle = super::widgets::named_label(
                ui.label(
                    RichText::new(icon::SPARKLE)
                        .size(18.0)
                        .color(ui.visuals().hyperlink_color),
                ),
                tr("Ask the assistant"),
            );
            let hint = if busy {
                tr("Working…")
            } else if self.assist.guided {
                tr(assistant::GUIDE_HINT)
            } else {
                tr("Ask Pixtorium: “make it warmer”, “remove the red eye”, “crop to a square”…")
            };
            let guide = format!(
                "{} {}",
                icon::GRADUATION_CAP,
                tr(assistant::guide_label(self.assist.guided))
            );
            let ask = format!("{} {}", icon::PAPER_PLANE_RIGHT, tr("Ask"));
            let stop = format!("{} {}", icon::STOP, tr("Stop"));
            let guide_en = format!(
                "{} {}",
                icon::GRADUATION_CAP,
                assistant::guide_label(self.assist.guided)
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
                if cfg!(target_arch = "wasm32") {
                    200.0
                } else {
                    236.0
                },
            );
            let w = (ui.available_width() - reserve).max(120.0);
            let input = &mut self.assist.input;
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
            // UX-132: egui keeps its own node for a text field, so it is
            // named by the (named) icon beside it.
            let edit = edit.labelled_by(sparkle.id);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            #[cfg(not(target_arch = "wasm32"))]
            {
                let here = !self.models_hidden_for_test && crate::assistant::voice::ready();
                self.assist.voice_button(ui, !busy, here);
            }
            // UX-87: says when it is on.
            let label = tr(assistant::guide_label(self.assist.guided));
            ui.toggle_value(
                &mut self.assist.guided,
                format!("{} {label}", icon::GRADUATION_CAP),
            )
            .on_hover_text(tr(assistant::GUIDE_TIP));
            if busy {
                ui.spinner();
                if ui
                    .button(format!("{} {}", icon::STOP, tr("Stop")))
                    .clicked()
                {
                    self.assist.stop();
                }
            } else if (ui
                .button(format!("{} {}", icon::PAPER_PLANE_RIGHT, tr("Ask")))
                .on_hover_text(tr(assistant::ASK_TIP))
                .clicked()
                || enter)
                && !self.assist.input.trim().is_empty()
            {
                let prompt = std::mem::take(&mut self.assist.input);
                self.assist.ask(prompt, &self.tools.model, &ctx);
                self.panel.tab = super::shell::DockTab::Assistant;
                self.panel.visible = true;
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        self.assist.voice_row(ui);
    }

    /// The Assistant panel: transcript and model settings.
    pub(super) fn assistant_panel(&mut self, ui: &mut egui::Ui) {
        let eyes_here =
            self.model_ready(&crate::ai::VISION) && self.model_ready(&crate::ai::OBJECTS);
        let a = &mut self.assist;
        let disc = &mut self.discovery;
        let model = &mut self.tools.model;
        let ai_gpu = &mut self.tools.ai_gpu;
        // UX-279: the two buttons take their room first; the words wrap in
        // what is left, so they never run under the buttons.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let bin = ui.add_enabled(!a.busy(), egui::Button::new(icon::TRASH));
            if super::widgets::named(bin, tr("New conversation"))
                .on_hover_text(tr("New conversation"))
                .clicked()
            {
                a.clear();
            }
            let gear = ui.selectable_label(a.show_settings, icon::GEAR);
            if super::widgets::named(gear, tr("Model settings"))
                .on_hover_text(tr("Model settings"))
                .clicked()
            {
                a.show_settings = !a.show_settings;
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                // UX-85: where it runs first; the engine's name after.
                ui.label(assistant::where_it_runs_shown(
                    &model.provider,
                    !model.key.trim().is_empty(),
                ));
                ui.label(
                    RichText::new(shown(&make_provider(model).describe()))
                        .weak()
                        .small(),
                );
            });
        });
        // What Ollama offers, for Automatic and Ollama.
        let uses_ollama = matches!(model.provider.as_str(), "auto" | "ollama");
        let ollama = if uses_ollama {
            a.ollama_for(&model.url).cloned()
        } else {
            None
        };
        let mut refresh = false;
        if a.show_settings {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                let s = &mut *model;
                disc.provider_combo(ui, s, true);
                if matches!(s.provider.as_str(), "auto" | "local") {
                    builtin_combo(ui, s);
                }
                if ModelSettings::is_hosted(&s.provider) {
                    disc.hosted(ui, s);
                } else if s.provider != "local" {
                    egui::Grid::new("model-settings")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Ollama");
                            ui.horizontal(|ui| {
                                if ui.text_edit_singleline(&mut s.url).lost_focus() {
                                    refresh = true;
                                }
                                if ui
                                    .button(icon::ARROWS_CLOCKWISE)
                                    .on_hover_text(tr("Look again"))
                                    .clicked()
                                {
                                    refresh = true;
                                }
                            });
                            ui.end_row();
                            if s.provider == "auto" {
                                return;
                            }
                            ui.label(tr("Model"));
                            match &ollama {
                                Some(Some((installed, loaded))) if !installed.is_empty() => {
                                    egui::ComboBox::from_id_salt("ollama-model")
                                        .selected_text(s.model.clone())
                                        .show_ui(ui, |ui| {
                                            for m in installed {
                                                let label = if loaded.contains(m) {
                                                    tr_args("{model} (loaded)", &[("model", m)])
                                                } else {
                                                    m.clone()
                                                };
                                                ui.selectable_value(&mut s.model, m.clone(), label);
                                            }
                                        });
                                }
                                _ => {
                                    ui.text_edit_singleline(&mut s.model);
                                }
                            }
                            ui.end_row();
                        });
                }
                super::provider_ui::pictures_row(ui, s);
                if s.picture_provider == "builtin" {
                    a.generator_offer(ui);
                }
                a.models_here(ui, s.builtin);
            });
        }
        if refresh {
            a.ollama = None;
            a.refresh_ollama(&model.url);
        }
        if uses_ollama {
            let pick = ollama.as_ref().map(|o| {
                o.as_ref()
                    .and_then(|(i, l)| crate::assistant::provider::pick_gemma(i, l))
            });
            let warn = Color32::from_rgb(220, 120, 60);
            match (model.provider.as_str(), &pick, &ollama) {
                (_, None, _) => {
                    ui.label(RichText::new(tr("Looking for Ollama…")).weak());
                }
                ("auto", Some(Some(m)), Some(Some((_, loaded)))) => {
                    let text = if loaded.contains(m) {
                        tr_args("Uses {model} in Ollama, already loaded.", &[("model", m)])
                    } else {
                        tr_args("Uses {model} in Ollama.", &[("model", m)])
                    };
                    ui.label(RichText::new(text).weak());
                }
                ("auto", Some(None), Some(found)) => {
                    let text = if found.is_some() {
                        tr("Ollama has no Gemma model: uses the built-in model.")
                    } else {
                        tr("Ollama is not running here: uses the built-in model.")
                    };
                    ui.label(RichText::new(text).weak());
                    a.local_status(ui, model.builtin);
                }
                ("ollama", _, Some(None)) => {
                    ui.label(
                        RichText::new(tr_args(
                            "No Ollama answers at {url}.",
                            &[("url", &model.url)],
                        ))
                        .color(warn),
                    );
                }
                ("ollama", _, Some(Some((installed, _)))) if !installed.contains(&model.model) => {
                    ui.label(
                        RichText::new(tr_args(
                            "Ollama has no model {model}.",
                            &[("model", &model.model)],
                        ))
                        .color(warn),
                    );
                }
                _ => {}
            }
        }
        if model.provider == "local" {
            a.local_status(ui, model.builtin);
        }
        a.eyes_offer(ui, eyes_here);
        device_row(ui, ai_gpu);
        ui.separator();
        if a.lines.is_empty() {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(icon::SPARKLE).size(32.0).weak());
                ui.label(RichText::new(tr("Ask in your own words")).strong());
                ui.label(
                    RichText::new(tr("Type below the picture. The assistant edits with the same tools you have; every step is in History and can be undone."))
                        .weak(),
                );
            });
            // AS-87: a lesson, taught in Guide me.
            if let Some(l) = super::widgets::lessons_list(ui, !a.busy()) {
                a.guided = true;
                let ctx = ui.ctx().clone();
                a.ask(format!("Teach me: {}", l.title), model, &ctx);
            }
            return;
        }
        let weak = ui.visuals().weak_text_color();
        for l in &a.lines {
            // LC-19: a request or a reply in another script than the
            // interface's has its font (fetched on the web).
            if let Line::You(t) | Line::Answer(t) | Line::Step(Step::Said(t)) = l {
                crate::fonts::want_for(t, ui.ctx());
            }
            match l {
                Line::You(t) => {
                    ui.add_space(6.0);
                    ui.label(RichText::new(t).strong());
                }
                Line::Step(Step::Said(t)) => {
                    ui.label(RichText::new(shown(t)).italics().color(weak));
                }
                Line::Step(Step::Calling(name, args)) => {
                    // UX-72: in words; the call itself on hover.
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            icon::WRENCH,
                            assistant::step_words_shown(name, args)
                        ))
                        .small()
                        .color(weak),
                    )
                    .on_hover_text(format!("{name} {args}"));
                }
                Line::Step(Step::Result(name, text, error)) => {
                    if let Some(words) = assistant::result_line(*error) {
                        // UX-108: in words; the editor's message on hover.
                        ui.label(
                            RichText::new(format!("  {}", tr(words)))
                                .small()
                                .color(Color32::from_rgb(220, 120, 60)),
                        )
                        .on_hover_text(format!("{name}: {text}"));
                    }
                }
                Line::Answer(t) => {
                    ui.label(if t == "Done." {
                        tr("Done.").to_string()
                    } else {
                        t.clone()
                    });
                }
                Line::Problem(t) => {
                    ui.label(RichText::new(shown(t)).color(Color32::from_rgb(220, 90, 60)));
                }
            }
        }
        if a.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tr("Working…")).weak());
            });
        }
        if a.waiting_row(ui, model.builtin)
            && let Some(q) = a.take_waiting()
        {
            a.ask(q, model, ui.ctx());
        }
        if std::mem::take(&mut a.downloaded) && !cfg!(test) {
            Self::read_prompt_ahead(model);
        }
    }
}

/// OM-19: the graphics card for the on-device models, where this build
/// has a way to use one, and where they run.
fn device_row(ui: &mut egui::Ui, wanted: &mut bool) {
    use crate::ai::device::{self, Status};
    if !device::offered() {
        return;
    }
    let label = tr("Use the graphics card for the on-device models");
    let r = ui.checkbox(wanted, label);
    if r.changed() {
        device::set_wanted(*wanted);
    }
    let said = match device::status() {
        Status::Card(p) => tr_args(
            "Models run on the graphics card ({device}).",
            &[("device", &p.name())],
        ),
        Status::CardFailed => {
            tr("Models run on the processor (no graphics card could be used).").into()
        }
        // OM-32: what the person can do about it.
        Status::OldDriver(v) => tr_args(
            "The NVIDIA driver is too old for the graphics card (CUDA {found}; 12 or later is needed). Update the driver to use it.",
            &[("found", &v)],
        ),
        Status::NoPack => tr("The graphics card needs the graphics card pack (about 3 GB).").into(),
        Status::PackNextStart => {
            tr("The graphics card pack is here; it is used from the next start.").into()
        }
        Status::Processor => tr("Models run on the processor.").into(),
    };
    ui.label(RichText::new(said).weak());
}

#[cfg(test)]
mod waiting_tests {
    use super::*;

    fn finished(a: &mut Assist, prompt: &str, result: Result<String, String>) {
        let (tx, rx) = mpsc::channel();
        a.lines.push(Line::You(prompt.into()));
        a.running = Some(Running {
            events: rx,
            cancel: Arc::new(AtomicBool::new(false)),
            before: vec![Turn::User("earlier".into())],
            prompt: prompt.into(),
        });
        tx.send(Event::Finished(result, Vec::new())).unwrap();
        a.poll();
    }

    /// AS-139: a request that ends because the built-in model is not
    /// downloaded leaves no problem line: the question waits, the
    /// conversation is as it was before it, and once the model is here the
    /// question is taken to be asked, its line going so that asking writes
    /// it once. Any other failure is a problem line, as before.
    #[test]
    fn a_question_waits_for_the_model_instead_of_failing() {
        let mut a = Assist::new();
        let missing = crate::assistant::local::ensure_running_error_for_test();
        assert!(crate::assistant::local::says_not_downloaded(&missing));
        finished(&mut a, "Make it warmer", Err(missing));
        assert!(!a.busy());
        assert_eq!(a.waiting.as_deref(), Some("Make it warmer"));
        assert!(matches!(a.lines.as_slice(), [Line::You(q)] if q == "Make it warmer"));
        assert!(matches!(a.history.as_slice(), [Turn::User(t)] if t == "earlier"));

        assert_eq!(a.take_waiting().as_deref(), Some("Make it warmer"));
        assert!(a.lines.is_empty() && a.waiting.is_none());
        assert_eq!(a.take_waiting(), None);

        finished(&mut a, "Again", Err("the server stopped".into()));
        assert!(a.waiting.is_none());
        assert!(matches!(a.lines.last(), Some(Line::Problem(_))));
        assert!(!crate::assistant::local::says_not_downloaded(
            "the server stopped"
        ));

        // A new conversation forgets a waiting question.
        a.waiting = Some("x".into());
        a.clear();
        assert!(a.waiting.is_none());
    }
}

#[cfg(test)]
mod chip_tests {
    use super::*;

    /// UX-95: the chips stay while the assistant works, and are
    /// worked out again only when it is idle and the picture changed.
    #[test]
    fn chips_do_not_come_and_go_while_the_assistant_works() {
        let chip = Suggestion {
            label: "Make it better",
            why: String::new(),
            op: "auto_enhance",
            params: serde_json::json!({}),
        };
        let cached = ((1, 5, 2), vec![chip.clone()]);
        let now = (1, 5, 2);
        let changed = (1, 6, 3);
        assert_eq!(
            keep_chips(Some(&cached), now, false),
            Some(vec![chip.clone()])
        );
        assert_eq!(
            keep_chips(Some(&cached), changed, false),
            None,
            "idle: look again"
        );
        assert_eq!(
            keep_chips(Some(&cached), changed, true),
            Some(vec![chip]),
            "busy: keep"
        );
        assert_eq!(keep_chips(None, now, true), None, "nothing to keep yet");
    }
}
