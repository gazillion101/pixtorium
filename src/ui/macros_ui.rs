//! UX-202: recording and playing macros in the app. While
//! recording, each step the person takes is kept as what an agent would ask
//! for (engine::macros::Step); a macro plays its steps one after another on
//! the active image, the heavy ones away from the page as an agent's are.

use crate::i18n::{tr, tr_args, tr_n};
use std::sync::mpsc;

use eframe::egui::{self, RichText};
use serde_json::{Value, json};

use super::App;
use super::apply::{self, OpParams};
use super::commands::Cmd;
use crate::engine::blend::{BlendMode, Mix};
use crate::engine::layers::{LayerCmd, Stack};
use crate::engine::macros::{self, Macro, Step};

/// A macro being recorded: its steps so far, and the steps that could not
/// be kept (a brush stroke, a paste).
#[derive(Default)]
pub struct Recording {
    pub steps: Vec<Step>,
    pub skipped: usize,
}

/// A macro playing: the next step, and the reply it waits for.
pub struct Player {
    name: String,
    steps: Vec<Step>,
    next: usize,
    waiting: Option<mpsc::Receiver<Option<String>>>,
}

/// The classic commands a macro can replay (not Rubber, which is
/// drawn by hand).
const CLASSIC: &[Cmd] = &[
    Cmd::Clip,
    Cmd::Move,
    Cmd::Size,
    Cmd::Deformations,
    Cmd::Rotate,
    Cmd::FlipH,
    Cmd::FlipV,
    Cmd::RgbTv,
    Cmd::RgbLinear,
    Cmd::Gamma,
    Cmd::Expand,
    Cmd::Equalization,
    Cmd::FillPlain,
    Cmd::FillFluctuated,
    Cmd::GradientV,
    Cmd::GradientH,
    Cmd::GradientRadial,
    Cmd::PatternTiled,
    Cmd::PatternScaled,
    Cmd::PatternFitted,
    Cmd::Smoothing,
    Cmd::Sharpening,
    Cmd::HeavySharpening,
    Cmd::SpotRemoving,
    Cmd::Minimum,
    Cmd::Maximum,
    Cmd::CleaningBackground,
    Cmd::ContourOutlining,
    Cmd::Emboss,
    Cmd::Mosaic,
    Cmd::FacetedGlass,
    Cmd::Scatter,
    Cmd::Erase,
];

fn mix_args(mix: Mix, args: &mut serde_json::Map<String, Value>) {
    if !mix.is_plain() {
        args.insert("blend".into(), json!(mix.mode.name()));
        args.insert("opacity".into(), json!(mix.opacity));
    }
}

/// A layer command as the `layer` tool call that does the same, from the
/// stack after it (a toggle records what it turned into); None for what
/// cannot be replayed (a paste, a generated picture, a drag).
pub fn layer_step(cmd: &LayerCmd, after: &Stack) -> Option<Step> {
    let l = after.active_layer();
    let action = |a: &str, more: Value| {
        let mut args = json!({"action": a});
        if let (Some(m), Value::Object(more)) = (args.as_object_mut(), more) {
            m.extend(more);
        }
        Some(Step::tool("layer", args))
    };
    match cmd {
        LayerCmd::New => action("new", json!({})),
        LayerCmd::Duplicate => action("duplicate", json!({})),
        LayerCmd::Delete => action("delete", json!({})),
        LayerCmd::MoveUp => action("move_up", json!({})),
        LayerCmd::MoveDown => action("move_down", json!({})),
        LayerCmd::MergeDown => action("merge_down", json!({})),
        LayerCmd::Flatten => action("flatten", json!({})),
        LayerCmd::Select(k) => action("select", json!({"index": k})),
        LayerCmd::Toggle(k) => {
            let shown = after.layers.get(*k).is_some_and(|l| l.visible);
            action(if shown { "show" } else { "hide" }, json!({"index": k}))
        }
        LayerCmd::Rename(n) => action("rename", json!({"name": n})),
        LayerCmd::Opacity(o) => action("set_opacity", json!({"opacity": o})),
        LayerCmd::Blend(m) => action("set_blend", json!({"blend": m.name()})),
        LayerCmd::AddAdjustment { op, params } => action(
            "add_adjustment",
            json!({"operation": op, "parameters": params}),
        ),
        LayerCmd::SetAdjustment(p) => action("set_adjustment", json!({"parameters": p})),
        LayerCmd::MaskFromSelection => action("add_mask", json!({})),
        LayerCmd::DeleteMask => action("delete_mask", json!({})),
        LayerCmd::InvertMask => action("invert_mask", json!({})),
        LayerCmd::RefineMask(r) => action("refine_mask", json!({"radius": r})),
        LayerCmd::HardenMask => action("harden_mask", json!({})),
        LayerCmd::MatchBelow(s) => action("match_below", json!({"strength": s})),
        LayerCmd::AddLook { name, .. } => Some(Step::tool(
            "looks",
            json!({"action": "apply", "name": name}),
        )),
        LayerCmd::NewText(spec) => action("add_text", spec.to_json()),
        LayerCmd::SetText(spec) => action("set_text", spec.to_json()),
        LayerCmd::Offset(dx, dy) => action("move", json!({"dx": dx, "dy": dy})),
        LayerCmd::Transform(t) => action(
            "transform",
            json!({"scale_x": t.sx, "scale_y": t.sy, "degrees": t.degrees, "dx": t.dx, "dy": t.dy}),
        ),
        LayerCmd::Lock(k) => action(
            if l.lock.get(*k) { "lock" } else { "unlock" },
            json!({"lock": k.name()}),
        ),
        LayerCmd::Clip => action(if l.clipped { "clip" } else { "release_clip" }, json!({})),
        LayerCmd::Group => action("group", json!({})),
        LayerCmd::Ungroup => action("ungroup", json!({})),
        LayerCmd::Fold(k) => action("fold", json!({"index": k})),
        LayerCmd::SetBits(b) => action("set_depth", json!({"bits": b.count()})),
        LayerCmd::AddStyle(k) => action("add_style", json!({"style": k.name()})),
        LayerCmd::EditStyle(st) => action(
            "set_style",
            json!({"style": st.kind.name(), "settings": st.params, "enabled": st.enabled}),
        ),
        LayerCmd::RemoveStyle(k) => action("remove_style", json!({"style": k.name()})),
        LayerCmd::ClearStyles => action("clear_styles", json!({})),
        // Styles pasted from another layer are many steps, so like a paste
        // of pixels they are not recorded.
        LayerCmd::PasteStyles(_) => None,
        LayerCmd::MoveTo(_) | LayerCmd::Paste { .. } | LayerCmd::Place { .. } => None,
    }
}

impl App {
    /// While recording, keeps `step`.
    pub(super) fn record_step(&mut self, step: Option<Step>) {
        // A macro playing does not record its own steps.
        if self.player.is_some() {
            return;
        }
        if let Some(r) = &mut self.recording {
            match step {
                Some(s) => r.steps.push(s),
                None => r.skipped += 1,
            }
        }
    }

    /// A catalog operation, as `apply` with the panel's Blend.
    pub(super) fn record_catalog(
        &mut self,
        op: &str,
        params: &serde_json::Map<String, Value>,
        mix: Mix,
    ) {
        if self.recording.is_none() {
            return;
        }
        let mut args = serde_json::Map::new();
        args.insert("operation".into(), json!(op));
        args.insert("parameters".into(), Value::Object(params.clone()));
        mix_args(mix, &mut args);
        self.record_step(Some(Step::tool("apply", Value::Object(args))));
    }

    /// One of the classic commands with its settings and Blend.
    pub(super) fn record_classic(&mut self, cmd: Cmd, params: &OpParams, mix: Mix) {
        if self.recording.is_none() {
            return;
        }
        let step = CLASSIC.contains(&cmd).then(|| Step::Classic {
            command: format!("{cmd:?}"),
            params: apply::params_to_json(params),
            blend: mix.mode.name().to_string(),
            opacity: mix.opacity,
        });
        self.record_step(step);
    }

    pub(super) fn start_recording(&mut self) {
        self.recording = Some(Recording::default());
        self.notice = Some((
            tr("Recording a macro: what you do now is kept").into(),
            self.egui.input(|i| i.time) + 3.0,
        ));
    }

    /// Plays macro `name` on the active image.
    pub(super) fn play_macro(&mut self, name: &str) {
        let Some(m) = macros::find(name) else {
            self.message = Some(tr_args(
                "There is no macro \u{201c}{name}\u{201d}.",
                &[("name", &name)],
            ));
            return;
        };
        if self.docs.get(self.active).is_none() {
            self.message = Some(tr("Open a picture to play a macro on.").into());
            return;
        }
        if let Some(path) = macros::loop_in(&m, &macros::all()) {
            self.message = Some(tr_args(
                "Not played: {why}.",
                &[("why", &crate::i18n::shown(&macros::loop_message(&path)))],
            ));
            return;
        }
        self.player = Some(Player {
            name: m.name,
            steps: m.steps,
            next: 0,
            waiting: None,
        });
    }

    /// Each frame: the playing macro's next step, once the last is done.
    pub(super) fn poll_macro(&mut self, ctx: &egui::Context) {
        let Some(p) = &mut self.player else { return };
        if self.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        }
        if let Some(rx) = &p.waiting {
            match rx.try_recv() {
                Ok(reply) => {
                    p.waiting = None;
                    if let Some(e) = reply_error(reply.as_deref()) {
                        return self.stop_macro(Some(e));
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => p.waiting = None,
            }
        }
        let Some(p) = &mut self.player else { return };
        let Some(step) = p.steps.get(p.next).cloned() else {
            let (name, n) = (p.name.clone(), p.steps.len());
            self.player = None;
            self.notice = Some((
                tr_n(
                    "Played macro \u{201c}{name}\u{201d} ({n} step)",
                    "Played macro \u{201c}{name}\u{201d} ({n} steps)",
                    n as u64,
                    &[("name", &name)],
                ),
                ctx.input(|i| i.time) + 4.0,
            ));
            return;
        };
        p.next += 1;
        match &step {
            Step::Tool { .. } => {
                let body = step.request(p.next as u64).unwrap_or_default();
                let edge = super::edge(self.tools.edge);
                match super::agent::offload(&body, &self.docs, self.active, edge) {
                    Some(work) => {
                        let (tx, rx) = mpsc::channel();
                        self.start_offload(work, tx, body, ctx);
                        if let Some(p) = &mut self.player {
                            p.waiting = Some(rx);
                        }
                    }
                    None => {
                        let reply = self.serve(&body, ctx);
                        if let Some(e) = reply_error(reply.as_deref()) {
                            return self.stop_macro(Some(e));
                        }
                    }
                }
            }
            Step::Classic {
                command,
                params,
                blend,
                opacity,
            } => {
                let Some(cmd) = CLASSIC
                    .iter()
                    .copied()
                    .find(|c| format!("{c:?}") == *command)
                else {
                    return self.stop_macro(Some(tr_args(
                        "{command} is not a command here",
                        &[("command", command)],
                    )));
                };
                let pattern = self.params.pattern.as_deref().cloned();
                let params = apply::params_from_json(params, pattern);
                self.next_mix = Mix {
                    mode: BlendMode::ALL
                        .into_iter()
                        .find(|m| m.name() == blend)
                        .unwrap_or_default(),
                    opacity: *opacity,
                };
                self.execute(cmd, params);
            }
        }
        ctx.request_repaint();
    }

    fn stop_macro(&mut self, error: Option<String>) {
        if let (Some(p), Some(e)) = (self.player.take(), error) {
            let step = p
                .steps
                .get(p.next.saturating_sub(1))
                .map(step_title)
                .unwrap_or_default();
            self.message = Some(tr_args(
                "Macro \u{201c}{name}\u{201d} stopped at step {n} ({step}): {e}",
                &[
                    ("name", &p.name),
                    ("n", &p.next),
                    ("step", &step),
                    ("e", &e),
                ],
            ));
        }
    }

    /// UX-382: Edit › Macros › Export macro: the macro as `name.json`.
    #[cfg(not(target_arch = "wasm32"))]
    fn export_macro(&mut self, name: &str) {
        if std::env::var_os("PIXTORIUM_NO_DIALOGS").is_some() {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr("Export macro"))
            .set_file_name(format!("{name}.json"))
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        self.message = Some(
            match std::fs::write(&path, macros::export_text(&[name.to_string()])) {
                Ok(()) => tr_args("Saved {file}", &[("file", &path.display())]),
                Err(e) => e.to_string(),
            },
        );
    }

    /// UX-382: Edit › Macros › Import a macro…: a file of macros, kept.
    #[cfg(not(target_arch = "wasm32"))]
    fn import_macro(&mut self) {
        if std::env::var_os("PIXTORIUM_NO_DIALOGS").is_some() {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr("Import a macro…"))
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let said = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| macros::import_text(&t));
        self.message = Some(match said {
            Ok(kept) => {
                tr_n("Kept {n} macro", "Kept {n} macros", kept.len() as u64, &[])
                    + ": "
                    + &kept.join(", ")
            }
            Err(why) => tr_args("Can't import: {why}", &[("why", &why)]),
        });
    }

    /// Edit › Macros.
    pub(super) fn macros_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(tr("Macros"), |ui| {
            match &self.recording {
                Some(r) => {
                    let n = r.steps.len();
                    if ui
                        .button(tr_n(
                            "Stop recording ({n} step)…",
                            "Stop recording ({n} steps)…",
                            n as u64,
                            &[],
                        ))
                        .clicked()
                    {
                        self.macro_name =
                            Some(tr_args("Macro {n}", &[("n", &(macros::load().len() + 1))]));
                        ui.close();
                    }
                    if ui.button(tr("Cancel recording")).clicked() {
                        self.recording = None;
                        ui.close();
                    }
                }
                None => {
                    if ui.button(tr("Record a macro")).clicked() {
                        self.start_recording();
                        ui.close();
                    }
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            if ui.button(tr("Import a macro…")).clicked() {
                self.import_macro();
                ui.close();
            }
            let all = macros::all();
            if !all.is_empty() {
                ui.separator();
                let can = self.docs.get(self.active).is_some() && self.player.is_none();
                for m in &all {
                    let tip = m
                        .steps
                        .iter()
                        .map(step_title)
                        .collect::<Vec<_>>()
                        .join(", ");
                    if ui
                        .add_enabled(
                            can,
                            egui::Button::new(tr_args(
                                "Play {name}",
                                &[("name", &macro_shown(&m.name))],
                            )),
                        )
                        .on_hover_text(tip)
                        .clicked()
                    {
                        self.play_macro(&m.name);
                        ui.close();
                    }
                }
                // UX-382: a macro as a file, to hand to someone (desktop).
                #[cfg(not(target_arch = "wasm32"))]
                ui.menu_button(tr("Export macro"), |ui| {
                    for m in &all {
                        if ui.button(macro_shown(&m.name)).clicked() {
                            self.export_macro(&m.name);
                            ui.close();
                        }
                    }
                });
                ui.menu_button(tr("Delete"), |ui| {
                    for m in all.iter().filter(|m| !macros::is_ready_made(&m.name)) {
                        if ui.button(macro_shown(&m.name)).clicked() {
                            if let Err(e) = macros::delete(&m.name) {
                                self.message = Some(crate::i18n::shown(&e));
                            }
                            ui.close();
                        }
                    }
                });
            }
        });
    }

    /// Naming the recorded macro, then keeping it.
    pub(super) fn macro_name_ui(&mut self, ctx: &egui::Context) {
        let Some(mut name) = self.macro_name.take() else {
            return;
        };
        let mut done: Option<bool> = None;
        egui::Modal::new(egui::Id::new("macro-name")).show(ctx, |ui| {
            ui.label(RichText::new(tr("Keep the macro")).strong());
            if let Some(r) = &self.recording {
                ui.label(
                    r.steps
                        .iter()
                        .map(step_title)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                if r.skipped > 0 {
                    ui.label(
                        RichText::new(tr_n(
                            "{n} step could not be kept (brush strokes, pastes and drags are not replayed).",
                            "{n} steps could not be kept (brush strokes, pastes and drags are not replayed).",
                            r.skipped as u64,
                            &[],
                        ))
                        .weak(),
                    );
                }
            }
            let edit = ui.add(egui::TextEdit::singleline(&mut name).hint_text(tr("Name")));
            widgets_name(&edit);
            ui.horizontal(|ui| {
                if ui.button(tr("Keep")).clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    done = Some(true);
                }
                if ui.button(tr("Cancel")).clicked() {
                    done = Some(false);
                }
            });
        });
        match done {
            None => self.macro_name = Some(name),
            Some(false) => {}
            Some(true) => {
                let steps = self.recording.take().map(|r| r.steps).unwrap_or_default();
                if steps.is_empty() {
                    self.message = Some(tr("Nothing was recorded to keep.").into());
                } else if let Err(e) = macros::keep(Macro {
                    name: name.trim().to_string(),
                    steps,
                }) {
                    self.message = Some(tr_args(
                        "Can't keep the macro: {e}",
                        &[("e", &crate::i18n::shown(&e))],
                    ));
                }
            }
        }
    }
}

/// A macro's name as shown: the ready-made ones are translated, the
/// person's own stay as they typed them (LC-4).
fn macro_shown(name: &str) -> String {
    if macros::is_ready_made(name) {
        crate::i18n::tr_str(name)
    } else {
        name.to_string()
    }
}

fn widgets_name(r: &egui::Response) {
    super::widgets::named(r.clone(), tr("Macro name"));
}

/// The error a tool reply carries, if any.
fn reply_error(reply: Option<&str>) -> Option<String> {
    let v: Value = serde_json::from_str(reply?).ok()?;
    if let Some(e) = v.get("error") {
        return Some(e["message"].as_str().unwrap_or("failed").to_string());
    }
    (v["result"]["isError"] == json!(true)).then(|| {
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("failed")
            .to_string()
    })
}

/// UX-202: a step as the menus and History name it, in the interface's
/// language: an operation's title, a built-in command's title; the other
/// steps as [`Step::describe_shown`] puts them. (The name box listed
/// "RgbTv, vibrance".)
fn step_title(step: &Step) -> String {
    match step {
        Step::Tool { tool, arguments } if tool == "apply" => {
            let name = arguments["operation"].as_str().unwrap_or("");
            crate::engine::catalog::find(name)
                .map_or_else(|| step.describe_shown(), super::catalog_ui::ui_title)
        }
        Step::Classic { command, .. } => CLASSIC
            .iter()
            .find(|c| format!("{c:?}") == *command)
            .map_or_else(|| step.describe_shown(), |c| tr(c.title()).to_string()),
        _ => step.describe_shown(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Image;
    use crate::engine::styles::{LayerStyle, StyleKind};

    /// UX-202: the steps are listed by their titles, never by the
    /// internal names they are kept under.
    #[test]
    fn a_step_is_listed_by_its_title() {
        assert_eq!(
            step_title(&Step::tool(
                "apply",
                json!({"operation": "vibrance", "parameters": {}})
            )),
            "Vibrance / saturation"
        );
        assert_eq!(
            step_title(&Step::Classic {
                command: "RgbTv".into(),
                params: json!({}),
                blend: "Normal".into(),
                opacity: 100,
            }),
            "Brightness / contrast (basic)"
        );
        // The rest keep their words.
        let select = Step::tool("select", json!({"shape": "all"}));
        assert_eq!(step_title(&select), select.describe_shown());
    }

    /// Layer styles are recorded as the `layer` tool calls that make them,
    /// and replaying those gives the same styles.
    #[test]
    fn style_commands_are_recorded_and_replay_to_the_same_styles() {
        let mut st = Stack::new(Image::new(8, 6, [10, 20, 30]));
        let mut shadow = LayerStyle::new(StyleKind::DropShadow);
        shadow.params.insert("distance".into(), json!(12));
        shadow.enabled = false;
        let cmds = [
            LayerCmd::AddStyle(StyleKind::DropShadow),
            LayerCmd::EditStyle(shadow.clone()),
            LayerCmd::AddStyle(StyleKind::Stroke),
            LayerCmd::RemoveStyle(StyleKind::Stroke),
        ];
        let mut steps = Vec::new();
        for c in &cmds {
            st.apply_cmd(c, None).unwrap();
            steps.push(layer_step(c, &st).expect("recorded"));
        }
        assert!(layer_step(&LayerCmd::PasteStyles(vec![]), &st).is_none());
        assert!(layer_step(&LayerCmd::ClearStyles, &st).is_some());
        // Replayed on a fresh document through the agent tool.
        let mut doc = crate::engine::Document::new(Image::new(8, 6, [10, 20, 30]), None);
        for step in &steps {
            let Step::Tool { tool, arguments } = step else {
                panic!("a tool call");
            };
            assert_eq!(tool, "layer");
            let a = arguments.as_object().unwrap();
            let cmd = match a["action"].as_str().unwrap() {
                "add_style" => {
                    LayerCmd::AddStyle(StyleKind::from_name(a["style"].as_str().unwrap()).unwrap())
                }
                "set_style" => {
                    let mut s = LayerStyle::new(
                        StyleKind::from_name(a["style"].as_str().unwrap()).unwrap(),
                    );
                    for (k, v) in a["settings"].as_object().unwrap() {
                        s.params.insert(k.clone(), v.clone());
                    }
                    s.enabled = a["enabled"].as_bool().unwrap();
                    LayerCmd::EditStyle(s)
                }
                "remove_style" => LayerCmd::RemoveStyle(
                    StyleKind::from_name(a["style"].as_str().unwrap()).unwrap(),
                ),
                other => panic!("unexpected {other}"),
            };
            doc.layer(&cmd).unwrap();
        }
        assert_eq!(doc.stack.active_layer().styles, st.active_layer().styles);
        assert_eq!(doc.stack.active_layer().styles, vec![shadow]);
    }
}
