//! Looks at the top of the Gallery: the built-in ones and your own, each
//! as a thumbnail of the current image. A built-in look opens in the
//! Operation panel (strength, compare, apply or add as a layer); one of
//! yours comes back as its adjustment layers. The adjustment layers of a
//! picture can be saved as a new look.

use std::sync::mpsc::Receiver;

use eframe::egui::{self, RichText, TextureHandle, TextureOptions, vec2};
use egui_phosphor::regular as icon;
use serde_json::{Map, Value, json};

use super::shell::DockTab;
use super::{App, Dialog, Preview, catalog_ui};
use crate::core::Image;
use crate::engine::catalog::{self, Operation};
use crate::engine::layers::LayerCmd;
use crate::engine::looks::{self, GROUPS, LOOKS, Step, UserLook};
use crate::i18n::{shown, tr, tr_args, tr_str_ctx};

const THUMB: usize = 176;

/// Thumbnails of the looks for the current image, and your looks.
#[derive(Default)]
pub struct Looks {
    doc: u64,
    version: u64,
    /// UX-368: the thumbnails are of the whole picture, because the active
    /// layer has no pixels of its own to show a look on.
    of_picture: bool,
    /// Your looks, read when first shown.
    user: Option<Vec<UserLook>>,
    /// Bumped when your looks change, so the thumbnails follow.
    rev: u64,
    shown_rev: u64,
    thumbs: Vec<Option<TextureHandle>>,
    rx: Option<Receiver<(usize, Image)>>,
    /// The name being typed for a new look.
    naming: Option<String>,
    /// What is shown: 0 all, then one of the groups, then your own (UX-294).
    group: usize,
}

impl Looks {
    /// Thumbnails ready, and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        (
            self.thumbs.iter().filter(|t| t.is_some()).count(),
            self.thumbs.len(),
        )
    }
}

/// A look's adjustments: the built-in ones as one `look` operation.
fn chains(user: &[UserLook]) -> Vec<Vec<Step>> {
    let look = catalog::find("look").expect("the look operation");
    LOOKS
        .iter()
        .map(|l| {
            let mut params = Map::new();
            params.insert("look".into(), json!(l.name));
            vec![Step { op: look, params }]
        })
        .chain(user.iter().map(|u| u.steps.clone()))
        .collect()
}

fn start(base: Image, chains: Vec<Vec<Step>>) -> Receiver<(usize, Image)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let work = move || {
        let images = catalog::Images::new();
        for (i, chain) in chains.iter().enumerate() {
            let mut out = base.clone();
            for s in chain {
                out = catalog::run(s.op, &s.params, &out, None, &images).unwrap_or(out);
            }
            if tx.send((i, out)).is_err() {
                return;
            }
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(work);
    #[cfg(target_arch = "wasm32")]
    work();
    rx
}

enum Chosen {
    BuiltIn(&'static str),
    Mine(usize),
    Delete(usize),
}

impl App {
    pub(super) fn looks_section(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let user = self.looks.user.get_or_insert_with(looks::load_user).clone();
        let n = LOOKS.len() + user.len();
        // UX-368: an empty layer has nothing to light: the looks are shown on,
        // and added over, the picture as it looks.
        let of_picture = has_no_pixels(d) && d.stack.layers.len() > 1;
        if self.looks.doc != d.id
            || self.looks.version != d.version
            || self.looks.of_picture != of_picture
            || self.looks.shown_rev != self.looks.rev
            || self.looks.thumbs.len() != n
        {
            self.looks.doc = d.id;
            self.looks.version = d.version;
            self.looks.of_picture = of_picture;
            self.looks.shown_rev = self.looks.rev;
            self.looks.thumbs = vec![None; n];
            let base = if of_picture {
                crate::engine::thumbnail(&d.composite(), THUMB)
            } else {
                crate::engine::thumbnail(&d.img, THUMB)
            };
            self.looks.rx = Some(start(base, chains(&user)));
        }
        if let Some(rx) = &self.looks.rx {
            let profile = self
                .docs
                .get(self.active)
                .and_then(|d| d.stack.profile.clone());
            for (i, img) in rx.try_iter() {
                let mut raw: Vec<u8> = img.px.iter().flatten().copied().collect();
                if let Some(t) = profile.as_ref().and_then(crate::formats::icc::to_screen) {
                    t.rgb_bytes(&mut raw);
                }
                let ci = egui::ColorImage::from_rgb([img.w, img.h], &raw);
                if let Some(t) = self.looks.thumbs.get_mut(i) {
                    *t = Some(ui.ctx().load_texture(
                        format!("look{i}"),
                        ci,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            if self.looks.thumbs.iter().any(Option::is_none) {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60));
            }
        }
        let savable = looks::look_steps(&d.stack);

        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Looks")).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let b = ui
                    .add_enabled(
                        !savable.is_empty() && self.looks.naming.is_none(),
                        egui::Button::new(format!("{} {}", icon::PLUS, tr("Save as look"))).small(),
                    )
                    .on_hover_text(tr("Save this picture's adjustment layers as a look of your own"))
                    .on_disabled_hover_text(tr(
                        "Add adjustment layers (Layers › New adjustment layer) to save them as a look",
                    ));
                if b.clicked() {
                    self.looks.naming = Some(String::new());
                }
                // UX-158: a Lightroom preset becomes a look.
                if ui
                    .add(egui::Button::new(format!("{} {}", icon::DOWNLOAD_SIMPLE, tr("Import"))).small())
                    .on_hover_text(tr("Import a Lightroom preset (.xmp) as a look of your own"))
                    .clicked()
                {
                    self.files
                        .request(super::platform::Purpose::Preset, crate::i18n::n_("Lightroom preset"));
                }
            });
        });
        if self.looks.naming.is_some() {
            self.naming_row(ui, savable);
        }
        if self.looks.of_picture {
            ui.label(
                RichText::new(tr(
                    "The active layer is empty: the looks are shown on the whole picture, and are added over it as adjustment layers.",
                ))
                .weak()
                .small(),
            );
        }

        let names: Vec<(String, String)> = LOOKS
            .iter()
            .map(|l| {
                (
                    tr_str_ctx("look", l.title),
                    crate::i18n::tr_str(l.description),
                )
            })
            .chain(user.iter().map(|u| {
                let titles: Vec<_> = u.steps.iter().map(|s| catalog_ui::ui_title(s.op)).collect();
                (
                    u.name.clone(),
                    tr_args("Your look: {steps}", &[("steps", &titles.join(", "))]),
                )
            }))
            .collect();
        // UX-294: one row of chips keeps a long gallery short.
        let yours = GROUPS.len() + 1;
        if user.is_empty() && self.looks.group == yours {
            self.looks.group = 0;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut chips = vec![(0, tr("All").to_string())];
            chips.extend(
                GROUPS
                    .iter()
                    .enumerate()
                    .map(|(k, (_, t))| (k + 1, tr_str_ctx("look group", t))),
            );
            if !user.is_empty() {
                chips.push((yours, tr("Yours").to_string()));
            }
            for (k, label) in chips {
                let on = self.looks.group == k;
                if ui
                    .selectable_label(on, RichText::new(label).small())
                    .clicked()
                {
                    self.looks.group = k;
                }
            }
        });
        let shown_here = |i: usize| match self.looks.group {
            0 => true,
            g if g == yours => i >= LOOKS.len(),
            g => i < LOOKS.len() && LOOKS[i].group == GROUPS[g - 1].0,
        };
        let mut chosen = None;
        let mut seen = 0;
        let w = ((ui.available_width() - 16.0) / 3.0).floor();
        egui::Grid::new("looks")
            .num_columns(3)
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                for (i, (title, why)) in names.iter().enumerate() {
                    if !shown_here(i) {
                        continue;
                    }
                    let mine = i >= LOOKS.len();
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        // The tile is exactly its column: a button's padding
                        // would widen the grid past the panel.
                        ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                        let resp = match &self.looks.thumbs[i] {
                            Some(t) => {
                                let size = tile_size(t.size_vec2(), w);
                                ui.add(
                                    egui::Button::image(
                                        egui::Image::new(t).fit_to_exact_size(size).alt_text(
                                            tr_args("{title} look preview", &[("title", title)]),
                                        ),
                                    )
                                    .frame(false),
                                )
                            }
                            None => {
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(w, 60.0), egui::Sense::click());
                                ui.painter()
                                    .rect_filled(r, 6.0, ui.visuals().faint_bg_color);
                                ui.put(r, egui::Spinner::new());
                                resp
                            }
                        };
                        let resp = resp.on_hover_text(why);
                        let label = if mine {
                            format!("{} {title}", icon::USER)
                        } else {
                            title.clone()
                        };
                        let name = ui.add(
                            egui::Label::new(RichText::new(label).small())
                                .sense(egui::Sense::click()),
                        );
                        if resp.clicked() || name.clicked() {
                            chosen = Some(if mine {
                                Chosen::Mine(i - LOOKS.len())
                            } else {
                                Chosen::BuiltIn(LOOKS[i].name)
                            });
                        }
                        if mine {
                            let menu = |ui: &mut egui::Ui| {
                                if ui.button(tr("Delete look")).clicked() {
                                    chosen = Some(Chosen::Delete(i - LOOKS.len()));
                                }
                            };
                            resp.context_menu(menu);
                        }
                    });
                    seen += 1;
                    if seen % 3 == 0 {
                        ui.end_row();
                    }
                }
            });
        match chosen {
            Some(Chosen::BuiltIn(name)) if self.looks.of_picture => {
                if let Some(l) = LOOKS.iter().find(|l| l.name == name) {
                    self.layer_cmd(LayerCmd::AddLook {
                        name: l.title.to_string(),
                        steps: l
                            .steps()
                            .iter()
                            .map(|s| (s.op.name, s.params.clone()))
                            .collect(),
                    });
                    self.panel.tab = DockTab::Layers;
                }
            }
            Some(Chosen::BuiltIn(name)) => self.open_look(name),
            Some(Chosen::Mine(k)) => {
                let u = &user[k];
                self.layer_cmd(LayerCmd::AddLook {
                    name: u.name.clone(),
                    steps: u
                        .steps
                        .iter()
                        .map(|s| (s.op.name, s.params.clone()))
                        .collect(),
                });
                self.panel.tab = DockTab::Layers;
            }
            Some(Chosen::Delete(k)) => {
                match looks::delete_user(&user[k].name) {
                    Ok(_) => {
                        self.message = Some(tr_args(
                            "Deleted the look {name}",
                            &[("name", &user[k].name)],
                        ))
                    }
                    Err(e) => self.message = Some(shown(&e)),
                }
                self.reload_looks();
            }
            None => {}
        }
        ui.add_space(10.0);
    }

    fn naming_row(&mut self, ui: &mut egui::Ui, steps: Vec<Step>) {
        let mut done = false;
        ui.horizontal(|ui| {
            let name = self.looks.naming.as_mut().expect("naming");
            let field = ui.add(
                egui::TextEdit::singleline(name)
                    .hint_text(tr("Name of the look"))
                    .desired_width(ui.available_width() - 110.0),
            );
            let enter = (field.has_focus() || field.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !field.lost_focus() {
                field.request_focus();
            }
            let ok = !name.trim().is_empty();
            if (ui.add_enabled(ok, egui::Button::new(tr("Save"))).clicked() || enter) && ok {
                let look = UserLook {
                    name: name.trim().to_string(),
                    steps: steps.clone(),
                };
                let title = look.name.clone();
                match looks::save_user(look) {
                    Ok(()) => {
                        self.message = Some(tr_args("Saved the look {title}", &[("title", &title)]))
                    }
                    Err(e) => self.message = Some(shown(&e)),
                }
                done = true;
            }
            if ui.button(tr("Cancel")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                done = true;
            }
        });
        if done {
            self.looks.naming = None;
            self.reload_looks();
        }
    }

    /// UX-158: a Lightroom preset's settings saved as a look of your own,
    /// named after the preset (or the file); what could not be applied is
    /// named in the message.
    pub(super) fn import_preset(&mut self, file: &str, bytes: &[u8]) {
        let preset =
            match crate::formats::presets::parse_lightroom_xmp(&String::from_utf8_lossy(bytes)) {
                Ok(p) => p,
                Err(e) => {
                    self.message = Some(format!("{file}: {}", shown(&e)));
                    return;
                }
            };
        let name = preset
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                std::path::Path::new(file)
                    .file_stem()
                    .map_or(tr("Imported preset").to_string(), |s| {
                        s.to_string_lossy().into_owned()
                    })
            });
        if preset.layers.is_empty() {
            self.message = Some(tr_args(
                "{file} changes nothing Pixtorium applies, so no look was made.",
                &[("file", &file)],
            ));
            return;
        }
        let steps: Vec<serde_json::Value> = preset
            .layers
            .iter()
            .map(|(op, params)| serde_json::json!({"op": op, "params": params}))
            .collect();
        let left = if preset.left_out.is_empty() {
            String::new()
        } else {
            format!(
                " {}",
                tr_args(
                    "Not applied: {list}.",
                    &[("list", &preset.left_out.join(", "))]
                )
            )
        };
        let look =
            match UserLook::from_json(&serde_json::json!({"name": name.trim(), "steps": steps})) {
                Ok(l) => l,
                Err(e) => {
                    self.message = Some(format!("{file}: {}", shown(&e)));
                    return;
                }
            };
        let title = look.name.clone();
        match looks::save_user(look) {
            Ok(()) => {
                self.message = Some(tr_args(
                    "Imported the Lightroom preset as the look {title}.{left}",
                    &[("title", &title), ("left", &left)],
                ));
                self.reload_looks();
            }
            Err(e) => self.message = Some(shown(&e)),
        }
    }

    fn reload_looks(&mut self) {
        self.looks.user = Some(looks::load_user());
        self.looks.rev += 1;
    }

    /// Opens a built-in look in the Operation panel.
    pub(super) fn open_look(&mut self, name: &str) {
        let op: &'static Operation = catalog::find("look").expect("the look operation");
        let mut params = catalog_ui::defaults(op);
        params.insert("look".into(), Value::from(name));
        self.preview = Preview::default();
        self.dialog = Some(Dialog::Catalog(op, params));
        self.panel.tab = DockTab::Operation;
    }
}

/// UX-368: is the active layer a pixel layer with nothing in it (fully
/// transparent)?
fn has_no_pixels(d: &super::doc::Doc) -> bool {
    use crate::engine::layers::Content;
    match &d.stack.active_layer().content {
        Content::Pixels { alpha, .. } => alpha.data.iter().all(|&a| a == 0),
        _ => false,
    }
}

/// UX-97: a look's tile fills its column (a landscape picture is as
/// wide as the column); a tall picture is limited in height so a tile is
/// never much taller than wide.
pub fn tile_size(thumb: egui::Vec2, column: f32) -> egui::Vec2 {
    thumb * (column / thumb.x).min(column * 0.8 / thumb.y)
}

#[cfg(test)]
mod tile_tests {
    use super::*;

    #[test]
    fn tiles_fill_their_column() {
        let wide = tile_size(vec2(176.0, 117.0), 250.0);
        assert_eq!(wide.x, 250.0, "a landscape tile is as wide as its column");
        let tall = tile_size(vec2(117.0, 176.0), 250.0);
        assert!(tall.y <= 200.0 + 0.01 && tall.x < 250.0, "{tall:?}");
        let square = tile_size(vec2(176.0, 176.0), 250.0);
        assert!(square.x <= 250.0 && square.y <= 200.01);
    }
}
