//! The Layers panel (docked, beside Operation, Gallery and History), and
//! editing adjustment layers in the Operation panel.

use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;
use serde_json::{Map, Value};

use super::doc::Doc;
use super::shell::DockTab;
use super::{App, Dialog, catalog_ui, edge, widgets};
use crate::engine::blend::BlendMode;
use crate::engine::catalog::{self, Operation, Reach};
use crate::engine::layers::{Content, LayerCmd};
use crate::i18n::{n_, shown, tr, tr_args};

/// Effects offered as live filter layers (applied to what is below,
/// changeable any time): pixel operations of the Filters and Effects menus
/// that need no other image and no points, and run no downloaded model.
/// Laid out as the menus are (UX-315): `(menu, [(submenu, operations)])`,
/// the submenu named "" for the menu's own.
pub type FilterTree = Vec<(&'static str, Vec<(&'static str, Vec<&'static Operation>)>)>;

pub fn filter_ops() -> FilterTree {
    use super::commands::{self, MenuItem};
    let usable = |name: &&str| -> Option<&'static Operation> {
        catalog::find(name)
            .filter(|o| o.reach == Reach::Pixels && catalog_ui::offered(o) && catalog::here(o))
            .filter(|o| catalog::image_refs(o, &catalog_ui::defaults(o)).is_empty())
            .filter(|o| {
                !o.params
                    .iter()
                    .any(|p| matches!(p.kind, catalog::Kind::Points { .. }))
            })
            .filter(|o| !catalog::NOT_ADJUSTMENTS.contains(&o.name))
    };
    let ops = |items: &[MenuItem]| -> Vec<&'static Operation> {
        commands::ops_in_items(items)
            .iter()
            .filter_map(usable)
            .collect()
    };
    let mut filters = Vec::new();
    if let Some((_, items)) = commands::image_menus()
        .into_iter()
        .find(|(t, _)| *t == "Filters")
    {
        let top: Vec<&'static str> = items
            .iter()
            .filter_map(|m| match m {
                MenuItem::Op(n) => Some(*n),
                MenuItem::Cmd(_, c, _) => commands::op_of(*c),
                _ => None,
            })
            .collect();
        filters.push(("", top.iter().filter_map(usable).collect::<Vec<_>>()));
        for m in &items {
            if let MenuItem::Sub(name, inner) = m {
                filters.push((*name, ops(inner)));
            }
        }
    }
    let effects = commands::effects_menus()
        .into_iter()
        .map(|(name, items)| (name, ops(&items)))
        .collect();
    [(n_("Filters"), filters), (n_("Effects"), effects)]
        .into_iter()
        .map(|(t, subs)| (t, subs.into_iter().filter(|(_, o)| !o.is_empty()).collect()))
        .collect()
}

/// The menu of live filters, laid out as Filters and Effects are; the
/// chosen one.
pub fn filter_menu(ui: &mut egui::Ui) -> Option<&'static Operation> {
    let mut chosen = None;
    for (title, subs) in filter_ops() {
        ui.menu_button(tr(title), |ui| {
            for (name, ops) in subs {
                let list = |ui: &mut egui::Ui| {
                    for op in ops {
                        if ui.button(catalog_ui::ui_title(op)).clicked() {
                            chosen = Some(op);
                            ui.close();
                        }
                    }
                };
                if name.is_empty() {
                    list(ui);
                } else {
                    ui.menu_button(tr(name), list);
                }
            }
        });
    }
    chosen
}

/// The menu of adjustment layers, laid out as the Adjust menu is: the best
/// starting points, the three most used, then Tone, Color and Creative; the
/// chosen one.
pub fn adjustment_menu(ui: &mut egui::Ui) -> Option<&'static Operation> {
    use super::{ADJUST_COLOR, ADJUST_CREATIVE, ADJUST_TONE, ADJUST_TOP};
    let (first, then) = catalog_ui::split_for_menu("Adjust", adjustment_ops());
    let pick = |names: &[&str]| -> Vec<&'static Operation> {
        names
            .iter()
            .filter_map(|n| then.iter().find(|o| o.name == *n).copied())
            .collect()
    };
    // What no list names (a new adjustment) goes last, in Creative.
    let listed: Vec<&str> = [ADJUST_TOP, ADJUST_TONE, ADJUST_COLOR, ADJUST_CREATIVE].concat();
    let mut creative = pick(ADJUST_CREATIVE);
    creative.extend(then.iter().filter(|o| !listed.contains(&o.name)).copied());
    let mut chosen = catalog_ui::menu_items(ui, &first);
    ui.separator();
    chosen = chosen.or(catalog_ui::menu_items(ui, &pick(ADJUST_TOP)));
    ui.separator();
    for (title, ops) in [
        (n_("Tone"), pick(ADJUST_TONE)),
        (n_("Color"), pick(ADJUST_COLOR)),
        (n_("Creative"), creative),
    ] {
        if !ops.is_empty() {
            ui.menu_button(tr(title), |ui| {
                chosen = chosen.or(catalog_ui::menu_items(ui, &ops));
            });
        }
    }
    chosen
}

pub fn adjustment_ops() -> Vec<&'static Operation> {
    catalog::all()
        .filter(|o| o.group == "adjust" && o.reach == Reach::Pixels)
        .filter(|o| catalog::image_refs(o, &catalog_ui::defaults(o)).is_empty())
        .filter(|o| {
            !o.params
                .iter()
                .any(|p| matches!(p.kind, catalog::Kind::Points { .. }))
                || o.name == "curves"
        })
        .collect()
}

/// Cached layer thumbnails: by (image, layer), with the image's (version,
/// undo steps, redo steps) they were made at.
pub type Thumbs = std::collections::HashMap<(u64, u64), ((u64, usize, usize), egui::TextureHandle)>;

/// A layer's own pixels, small, over a checkerboard where transparent.
pub fn layer_thumb(
    img: &crate::core::Image,
    alpha: &crate::core::Mask,
    side: usize,
) -> crate::core::Image {
    use crate::engine::thumbnail;
    let small = thumbnail(img, side);
    let a = crate::core::Image {
        w: alpha.w,
        h: alpha.h,
        px: alpha.data.iter().map(|&v| [v, v, v]).collect(),
    };
    let a = thumbnail(&a, side);
    let mut out = small.clone();
    for (i, p) in out.px.iter_mut().enumerate() {
        let (x, y) = (i % small.w, i / small.w);
        let bg = if (x / 4 + y / 4) % 2 == 0 { 200 } else { 255 };
        let k = a.px[i][0] as u32;
        *p = p.map(|v| ((v as u32 * k + bg * (255 - k) + 127) / 255) as u8);
    }
    out
}

impl App {
    /// Thumbnails of the active image's layers (bottom first; None for
    /// adjustment layers), cached until the image changes.
    pub(super) fn layer_thumbnails(&mut self, ctx: &egui::Context) -> Vec<Option<egui::TextureId>> {
        let Some(d) = self.docs.get(self.active) else {
            return Vec::new();
        };
        let stamp = (d.version, d.history().len(), d.redo_history().len());
        let mut out = Vec::new();
        for (k, l) in d.stack.layers.iter().enumerate() {
            let Content::Pixels { img, alpha } = &l.content else {
                out.push(None);
                continue;
            };
            let key = (d.id, l.id);
            let fresh = self
                .layer_thumbs
                .get(&key)
                .is_some_and(|(s, _)| *s == stamp);
            if !fresh {
                // The active layer's pixels are the ones being edited.
                let src = if k == d.stack.active && (d.img.w, d.img.h) == (img.w, img.h) {
                    &d.img
                } else {
                    img
                };
                let t = layer_thumb(src, alpha, 32);
                let mut raw: Vec<u8> = t.px.iter().flatten().copied().collect();
                d.for_screen(&mut raw);
                let ci = egui::ColorImage::from_rgb([t.w, t.h], &raw);
                let tex = ctx.load_texture(
                    format!("layer-{}-{}", d.id, l.id),
                    ci,
                    egui::TextureOptions::LINEAR,
                );
                self.layer_thumbs.insert(key, (stamp, tex));
            }
            out.push(self.layer_thumbs.get(&key).map(|(_, t)| t.id()));
        }
        out
    }

    /// The histogram for Curves and Levels: of the active layer, or (for an
    /// adjustment layer, given) of the whole picture when its editing began.
    pub(super) fn histogram(
        &mut self,
        adjusting: Option<u64>,
    ) -> Option<std::sync::Arc<super::tone_ui::Histogram>> {
        let d = self.docs.get(self.active)?;
        let key = match adjusting {
            Some(layer) => (d.id, layer | 1 << 63),
            None => (d.id, d.version),
        };
        if let Some((k, h)) = &self.hist
            && *k == key
        {
            return Some(h.clone());
        }
        let img = if adjusting.is_some() {
            d.composite()
        } else {
            d.img.clone()
        };
        let h = std::sync::Arc::new(super::tone_ui::histogram(&img));
        self.hist = Some((key, h.clone()));
        Some(h)
    }

    /// UX-305: the histogram of the preview being shown for the open
    /// operation (None while there is none for this picture).
    pub(super) fn preview_histogram(
        &mut self,
    ) -> Option<std::sync::Arc<super::tone_ui::Histogram>> {
        let d = self.docs.get(self.active)?;
        let img = self.preview.img.as_ref()?;
        if self.preview.doc != d.id || self.preview.version != d.version {
            return None;
        }
        let key = (format!("{}#{}", self.preview.key, d.version), img.w, img.h);
        if let Some((k, h)) = &self.preview_hist
            && *k == key
        {
            return Some(h.clone());
        }
        let h = std::sync::Arc::new(super::tone_ui::histogram(img));
        self.preview_hist = Some((key, h.clone()));
        Some(h)
    }

    /// UX-307: the texture that paints the clipped highlights and shadows of
    /// the picture as it is shown (the open preview, or the picture), when
    /// View › Show clipping is on.
    pub(super) fn clipping_texture(
        &mut self,
        ctx: &egui::Context,
        previewing: bool,
    ) -> Option<egui::TextureId> {
        if !self.tools.clipping {
            return None;
        }
        let d = self.docs.get(self.active)?;
        let shown = self.preview.img.as_ref().filter(|_| {
            previewing && self.preview.doc == d.id && self.preview.version == d.version
        });
        let key = match shown {
            Some(i) => format!("p{}#{}:{}x{}", self.preview.key, d.version, i.w, i.h),
            None => format!("d{}#{}", d.id, d.version),
        };
        if let Some((k, t)) = &self.clip_overlay
            && *k == key
        {
            return Some(t.id());
        }
        let img = shown.unwrap_or(&d.img);
        let (w, h, px) = super::tone_ui::clipping_overlay(img, 2048);
        let color = egui::ColorImage {
            size: [w, h],
            source_size: egui::vec2(w as f32, h as f32),
            pixels: px
                .iter()
                .map(|p| egui::Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]))
                .collect(),
        };
        let t = ctx.load_texture("clipping", color, egui::TextureOptions::NEAREST);
        let id = t.id();
        self.clip_overlay = Some((key, t));
        Some(id)
    }

    /// Runs a layer command on the active image; reports errors in the
    /// status bar.
    /// L-101: "Delete the group: with its contents, or the group only?"
    pub(super) fn delete_group_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some((doc, group)) = self.delete_group_prompt else {
            return;
        };
        // The question is about one group: if a history change (or anything
        // else) made another layer or picture active, it no longer applies.
        let asked = (doc == self.active)
            .then(|| self.docs.get(doc))
            .flatten()
            .map(|d| d.stack.active_layer())
            .filter(|l| l.id == group && l.is_group())
            .map(|l| l.name.clone());
        let Some(name) = asked else {
            self.delete_group_prompt = None;
            return;
        };
        let mut choice: Option<Option<LayerCmd>> = None;
        egui::Modal::new(egui::Id::new("delete-group")).show(ctx, |ui| {
            ui.label(
                RichText::new(tr_args("Delete the group “{name}”?", &[("name", &name)])).strong(),
            );
            ui.label(tr("Its layers can go with it, or stay where they are."));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Group and contents")).clicked() {
                    choice = Some(Some(LayerCmd::Delete));
                }
                if ui.button(tr("Group only")).clicked() {
                    choice = Some(Some(LayerCmd::Ungroup));
                }
                if ui.button(tr("Cancel")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    choice = Some(None);
                }
            });
        });
        let Some(choice) = choice else { return };
        self.delete_group_prompt = None;
        let Some(cmd) = choice else { return };
        let sel = self.selection().map(|s| s.coverage(edge(self.tools.edge)));
        if let Some(d) = self.docs.get_mut(self.active) {
            let label = matches!(cmd, LayerCmd::Delete).then_some(n_("Delete group"));
            let r =
                d.layer_command_named(&cmd, sel.as_ref(), label.or(Some(n_("Delete group only"))));
            match r {
                Err(e) => self.message = Some(shown(&e)),
                Ok(_) => {
                    let step = super::macros_ui::layer_step(&cmd, &d.stack);
                    self.record_step(step);
                }
            }
        }
        self.preview = Default::default();
    }

    pub(super) fn layer_cmd(&mut self, cmd: LayerCmd) {
        // M-9: an open transform closes as its own step first.
        self.transform_close(true);
        // L-101 (the owner, 2026-10-19): deleting a group asks first, as
        // Photoshop does: the group and its contents, or the group only.
        if matches!(cmd, LayerCmd::Delete)
            && let Some(d) = self.docs.get(self.active)
            && d.stack.active_layer().is_group()
        {
            self.delete_group_prompt = Some((self.active, d.stack.active_layer().id));
            return;
        }
        // W-23: a new or duplicated layer needs room in the browser.
        if matches!(cmd, LayerCmd::New | LayerCmd::Duplicate) && !self.room_for(self.edit_need()) {
            return;
        }
        let sel = self.selection().map(|s| s.coverage(edge(self.tools.edge)));
        let mut kept = None;
        if let Some(d) = self.docs.get_mut(self.active) {
            // A person's action: the names it gives are in their language.
            match crate::i18n::as_person(|| d.layer_command(&cmd, sel.as_ref())) {
                Err(e) => self.message = Some(shown(&e)),
                // kept in a macro being recorded; a refusal said before
                // (a lock, M-13) is no longer the news.
                Ok(_) => {
                    self.message = None;
                    kept = Some(super::macros_ui::layer_step(&cmd, &d.stack));
                }
            }
        }
        if let Some(step) = kept {
            self.record_step(step);
        }
        self.preview = Default::default();
    }

    /// Opens the adjustment layer with this identity for editing in the
    /// Operation panel; its changes show live.
    pub(super) fn edit_adjustment(&mut self, layer: u64) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let Some(l) = d.stack.layers.iter().find(|l| l.id == layer) else {
            return;
        };
        if let Content::Adjustment { op, params } = &l.content
            && let Some(op) = catalog::find(op)
        {
            let mut full = catalog_ui::defaults(op);
            full.extend(params.clone());
            self.dialog = Some(Dialog::Adjust {
                layer,
                op,
                params: full,
                original: params.clone(),
            });
            self.panel.tab = DockTab::Operation;
            self.panel.visible = true;
        }
    }

    /// A new adjustment layer, opened for editing.
    pub(super) fn add_adjustment(&mut self, op: &'static Operation) {
        self.layer_cmd(LayerCmd::AddAdjustment {
            op: op.name,
            params: catalog_ui::defaults(op),
        });
        if let Some(d) = self.docs.get(self.active) {
            let id = d.stack.active_layer().id;
            self.edit_adjustment(id);
        }
    }

    /// The Operation panel while editing an adjustment layer.
    pub(super) fn adjustment_panel(
        &mut self,
        ui: &mut egui::Ui,
        layer: u64,
        op: &'static Operation,
        mut params: Map<String, Value>,
        original: Map<String, Value>,
        escape: bool,
    ) {
        let title = crate::i18n::tr_args(
            "{title} (adjustment layer)",
            &[("title", &catalog_ui::ui_title(op))],
        );
        let close = self.panel_header(ui, &title, &catalog_ui::ui_description(op), true);
        ui.separator();
        let images = self.image_choices();
        let hist = self.histogram(Some(layer));
        let runnable = catalog_ui::dialog_ui(ui, op, &mut params, &images, hist.as_deref());
        // Compare with the picture without this layer (UX-61): Preview,
        // Hold to compare and \ show it; no split (one picture).
        let (reset, mut result) = self.panel_footer_with(ui, true, false, runnable, tr("Apply"));
        if reset {
            params = catalog_ui::defaults(op);
        }
        if close || escape {
            result = Some(false);
        }
        if result == Some(true) {
            // M-9: an open transform closes as its own step first.
            self.transform_close(true);
        }
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        if !d.stack.layers.iter().any(|l| l.id == layer) {
            return; // the layer went away (undo)
        }
        if result.is_some() {
            d.hide_live(None);
        }
        match result {
            Some(true) => {
                // The edit is one history step, from the settings before it.
                d.set_adjustment_live(layer, &original);
                select_layer(d, layer);
                match d.layer_command(&LayerCmd::SetAdjustment(params.clone()), None) {
                    Ok(_) => {}
                    Err(e) => self.message = Some(crate::i18n::shown(&e)),
                }
            }
            Some(false) => d.set_adjustment_live(layer, &original),
            None => {
                // Before: the picture without this layer (UX-61).
                let before = self.panel.comparing || !self.show_preview;
                d.hide_live(before.then_some(layer));
                d.set_adjustment_live(layer, &params);
                self.dialog = Some(Dialog::Adjust {
                    layer,
                    op,
                    params,
                    original,
                });
            }
        }
    }

    pub(super) fn layers_panel(&mut self, ui: &mut egui::Ui) {
        let thumbs = self.layer_thumbnails(ui.ctx());
        let Some(d) = self.docs.get_mut(self.active) else {
            ui.label(RichText::new(tr("No image open.")).weak());
            return;
        };
        let mut cmd: Option<LayerCmd> = None;
        // (layer position, paint its mask, show its mask alone) (UX-37)
        let mut mask_pick: Option<(usize, bool, bool)> = None;
        let mut edit: Option<u64> = None;
        let mut edit_text: Option<usize> = None;
        let mut adjust: Option<&'static Operation> = None;

        // The active layer's blend mode and opacity.
        let (blend, opacity) = {
            let l = d.stack.active_layer();
            (l.blend, l.opacity)
        };
        ui.horizontal(|ui| {
            let blend_combo = egui::ComboBox::from_id_salt("layer_blend")
                .selected_text(tr(blend.name()))
                .width(110.0)
                .show_ui(ui, |ui| {
                    for m in BlendMode::ALL {
                        if ui.selectable_label(m == blend, tr(m.name())).clicked() && m != blend {
                            cmd = Some(LayerCmd::Blend(m));
                        }
                    }
                })
                .response
                .on_hover_text(tr("Blend mode: how this layer mixes with those below"));
            widgets::named_combo(blend_combo, tr("Layer blend mode"));
            let mut v = self.layer_opacity.unwrap_or(opacity);
            let r = ui
                .add(egui::Slider::new(&mut v, 0..=100).suffix("%"))
                .on_hover_text(tr("Opacity"));
            let r = widgets::named_slider(r, tr("Layer opacity"), v as f64);
            if r.dragged() {
                self.layer_opacity = Some(v);
            } else if r.drag_stopped() || (r.changed() && !r.dragged()) {
                self.layer_opacity = None;
                if v != opacity {
                    cmd = Some(LayerCmd::Opacity(v));
                }
            }
        });
        // L-18: the active layer's locks, as Photoshop's Layers panel
        // shows them; transparency and image pixels only on a pixel layer.
        {
            use crate::engine::layers::LockKind;
            let l = d.stack.active_layer();
            let plain = l.is_pixels() && l.text.is_none();
            let locks = l.lock;
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Lock")).weak().small());
                for (k, glyph) in [
                    (LockKind::Alpha, icon::CHECKERBOARD),
                    (LockKind::Image, icon::PAINT_BRUSH),
                    (LockKind::Position, icon::ARROWS_OUT_CARDINAL),
                    (LockKind::All, icon::LOCK),
                ] {
                    let offered = plain || matches!(k, LockKind::Position | LockKind::All);
                    let r = ui
                        .add_enabled(offered, egui::Button::selectable(locks.get(k), glyph))
                        .on_hover_text(tr(k.title()))
                        .on_disabled_hover_text(tr_args(
                            "{lock}: for pixel layers",
                            &[("lock", &tr(k.title()))],
                        ));
                    let on = locks.get(k);
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Checkbox,
                            offered,
                            on,
                            tr(k.title()),
                        )
                    });
                    if r.clicked() {
                        cmd = Some(LayerCmd::Lock(k));
                    }
                }
            });
        }
        // Show the opacity live while dragging (no history step yet).
        if let Some(v) = self.layer_opacity {
            d.set_opacity_live(v);
        }
        ui.add_space(4.0);

        let n = d.stack.layers.len();
        let active = d.stack.active;
        // L-13 (drag): the row being dragged, and each row's place.
        let drag_id = egui::Id::new("layer-row-drag");
        let mut dragging: Option<usize> = ui.data(|m| m.get_temp(drag_id));
        let mut rows: Vec<(usize, egui::Rect)> = Vec::with_capacity(n);
        let mut dropped = false;
        // L-102: the contents of a closed group are not shown (the depth
        // of the closed group whose contents these are).
        let mut closed: Option<u8> = None;
        for k in (0..n).rev() {
            let l = &d.stack.layers[k];
            match closed {
                Some(cd) if l.depth > cd => continue,
                _ => closed = None,
            }
            if l.is_group() && !l.expanded {
                closed = Some(l.depth);
            }
            let row = ui.horizontal(|ui| {
                let eye = if l.visible {
                    icon::EYE
                } else {
                    icon::EYE_SLASH
                };
                let name = if l.visible {
                    tr("Hide layer")
                } else {
                    tr("Show layer")
                };
                if widgets::named(
                    ui.add(egui::Button::new(eye).frame(false))
                        .on_hover_text(name),
                    name,
                )
                .clicked()
                {
                    cmd = Some(LayerCmd::Toggle(k));
                }
                // L-100: indented by how deep it is in groups; a group opens
                // and closes (L-102).
                ui.add_space(l.depth as f32 * 14.0);
                if l.is_group() {
                    let (glyph, tip) = if l.expanded {
                        (icon::CARET_DOWN, tr("Close group"))
                    } else {
                        (icon::CARET_RIGHT, tr("Open group"))
                    };
                    if widgets::named(
                        ui.add(egui::Button::new(glyph).frame(false))
                            .on_hover_text(tip),
                        tip,
                    )
                    .clicked()
                    {
                        cmd = Some(LayerCmd::Fold(k));
                    }
                }
                // A thumbnail of the layer, or the adjustment's icon.
                match thumbs.get(k).copied().flatten() {
                    Some(t) => {
                        let size =
                            egui::vec2(32.0, 32.0 * d.stack.h as f32 / d.stack.w.max(1) as f32)
                                .min(egui::vec2(32.0, 32.0));
                        let r = ui
                            .add(
                                egui::Image::new((t, size))
                                    .corner_radius(2.0)
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_text(tr("Paint on the picture"));
                        let on_picture = k == active && !d.edit_mask;
                        if l.mask.is_some() && on_picture {
                            ui.painter().rect_stroke(
                                r.rect.expand(1.0),
                                2.0,
                                egui::Stroke::new(1.5, ui.visuals().selection.bg_fill),
                                egui::StrokeKind::Outside,
                            );
                        }
                        if r.clicked() && l.mask.is_some() {
                            mask_pick = Some((k, false, false));
                        }
                    }
                    None => {
                        let glyph = match (l.is_group(), l.expanded) {
                            (true, true) => icon::FOLDER_OPEN,
                            (true, false) => icon::FOLDER,
                            _ => icon::SLIDERS,
                        };
                        ui.add_sized(
                            [32.0, 24.0],
                            egui::Label::new(RichText::new(glyph).size(18.0)),
                        );
                    }
                }
                // The layer's mask: what shows (white) and hides (black).
                if let Some(m) = &l.mask {
                    let side = 24.0;
                    let (r, resp) = ui.allocate_exact_size(
                        egui::vec2(side, side),
                        egui::Sense::click(),
                    );
                    let cells = 12usize;
                    let cell = side / cells as f32;
                    for cy in 0..cells {
                        for cx in 0..cells {
                            let (x, y) = (
                                (cx * m.w / cells + m.w / (2 * cells)).min(m.w.saturating_sub(1)),
                                (cy * m.h / cells + m.h / (2 * cells)).min(m.h.saturating_sub(1)),
                            );
                            let v = m.data.get(y * m.w + x).copied().unwrap_or(255);
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    r.min + egui::vec2(cx as f32, cy as f32) * cell,
                                    egui::vec2(cell + 0.5, cell + 0.5),
                                ),
                                0.0,
                                egui::Color32::from_gray(v),
                            );
                        }
                    }
                    if k == active && d.edit_mask {
                        ui.painter().rect_stroke(
                            r.expand(1.0),
                            2.0,
                            egui::Stroke::new(1.5, ui.visuals().selection.bg_fill),
                            egui::StrokeKind::Outside,
                        );
                    }
                    let resp = resp
                        .on_hover_text(tr("Layer mask: black hides, white shows. Click to paint on it, Alt-click to see it alone."));
                    widgets::named(resp.clone(), tr("Layer mask"));
                    if resp.clicked() {
                        let alt = ui.input(|i| i.modifiers.alt);
                        mask_pick = Some((k, !alt, alt && !(k == active && d.view_mask)));
                    }
                }
                let mut text = if l.text.is_some() {
                    format!("{} {}", icon::TEXT_T, l.name)
                } else {
                    l.name.clone()
                };
                // L-19: a clipped layer is indented under its base with a
                // bent arrow, as in Photoshop.
                if l.clipped {
                    text = format!("{} {text}", icon::ARROW_ELBOW_LEFT_DOWN);
                }
                // L-18: a locked layer says so, as in Photoshop.
                if l.lock.any() {
                    text = format!("{text} {}", icon::LOCK_SIMPLE);
                }
                let mut t = RichText::new(text);
                if !l.visible {
                    t = t.weak();
                }
                let r = ui.selectable_label(k == active, t);
                let mut extra = Vec::new();
                if l.opacity < 100 {
                    extra.push(format!("{}%", l.opacity));
                }
                if l.blend != BlendMode::Normal {
                    extra.push(tr(l.blend.name()).to_string());
                }
                if !extra.is_empty() {
                    ui.label(RichText::new(extra.join(" · ")).weak().small());
                }
                if r.clicked() && k != active {
                    cmd = Some(LayerCmd::Select(k));
                }
                // L-13 (drag): the name also drags the layer; the click that
                // starts the drag selects it, as in Photoshop.
                let grab = ui.interact(r.rect, egui::Id::new(("layer-row", k)), egui::Sense::drag());
                if grab.drag_started() {
                    dragging = Some(k);
                    if k != active {
                        cmd = Some(LayerCmd::Select(k));
                    }
                }
                if grab.drag_stopped() {
                    dropped = true;
                }
                if r.double_clicked() && !l.is_pixels() && !l.is_group() {
                    edit = Some(l.id);
                }
                if r.double_clicked() && l.text.is_some() {
                    edit_text = Some(k);
                }
                if matches!(l.content, Content::Adjustment { .. }) {
                    r.on_hover_text(tr("Double-click to change the adjustment"));
                } else if l.text.is_some() {
                    r.on_hover_text(tr("Double-click to edit the text"));
                }
            });
            rows.push((k, row.response.rect));
        }
        // L-13 (drag): where the dragged layer would go, shown as a line;
        // dropped, one MoveTo (no step when it is where it was).
        if let Some(from) = dragging {
            let y = ui.input(|i| i.pointer.interact_pos()).map(|p| p.y);
            let to = y.map(|y| {
                rows.iter()
                    .find(|(_, r)| y >= r.min.y && y <= r.max.y)
                    .map(|(k, _)| *k)
                    .unwrap_or(if rows.first().is_some_and(|(_, r)| y < r.min.y) {
                        n - 1
                    } else {
                        0
                    })
            });
            if let Some(to) = to
                && let Some((_, r)) = rows.iter().find(|(k, _)| *k == to)
            {
                let line_y = if to >= from { r.min.y } else { r.max.y };
                ui.painter().hline(
                    r.x_range(),
                    line_y,
                    egui::Stroke::new(2.0, ui.visuals().selection.bg_fill),
                );
            }
            if dropped {
                if let Some(to) = to
                    && to != from
                {
                    cmd = Some(LayerCmd::MoveTo(to));
                }
                dragging = None;
            }
        }
        ui.data_mut(|m| match dragging {
            Some(k) => {
                m.insert_temp(drag_id, k);
            }
            None => m.remove::<usize>(drag_id),
        });
        ui.add_space(6.0);
        ui.separator();
        let has_mask = d.stack.active_layer().mask.is_some();
        ui.horizontal_wrapped(|ui| {
            let mut b =
                |ui: &mut egui::Ui, glyph: &str, tip: &'static str, enabled: bool, c: LayerCmd| {
                    let tip = tr(tip);
                    if widgets::named(
                        ui.add_enabled(enabled, egui::Button::new(glyph))
                            .on_hover_text(tip),
                        tip,
                    )
                    .clicked()
                    {
                        cmd = Some(c);
                    }
                };
            b(ui, icon::PLUS, n_("New layer"), true, LayerCmd::New);
            // L-100 (Ctrl+G).
            b(
                ui,
                icon::FOLDER_PLUS,
                n_("Group layer"),
                true,
                LayerCmd::Group,
            );
            b(
                ui,
                icon::COPY,
                n_("Duplicate layer"),
                true,
                LayerCmd::Duplicate,
            );
            b(
                ui,
                icon::ARROW_UP,
                n_("Move up"),
                active + 1 < n,
                LayerCmd::MoveUp,
            );
            b(
                ui,
                icon::ARROW_DOWN,
                n_("Move down"),
                active > 0,
                LayerCmd::MoveDown,
            );
            b(
                ui,
                icon::STACK_SIMPLE,
                n_("Merge down"),
                active > 0,
                LayerCmd::MergeDown,
            );
            b(
                ui,
                icon::SQUARE_HALF,
                n_("Flatten image"),
                n > 1,
                LayerCmd::Flatten,
            );
            b(ui, icon::TRASH, n_("Delete layer"), n > 1, LayerCmd::Delete);
        });
        ui.horizontal_wrapped(|ui| {
            ui.menu_button(format!("{} {}", icon::SLIDERS, tr("Adjustment")), |ui| {
                if let Some(op) = adjustment_menu(ui) {
                    adjust = Some(op);
                    ui.close();
                }
            })
            .response
            .on_hover_text(tr("A non-destructive adjustment of the layers below, changeable any time"));
            ui.menu_button(format!("{} {}", icon::MAGIC_WAND, tr("Filter")), |ui| {
                if let Some(op) = filter_menu(ui) {
                    adjust = Some(op);
                }
            })
            .response
            .on_hover_text(tr("A live filter: an effect on the layers below that you can change or remove any time"));
            ui.menu_button(format!("{} {}", icon::CIRCLE_HALF, tr("Mask")), |ui| {
                if ui.button(tr("Add mask from selection")).clicked() {
                    cmd = Some(LayerCmd::MaskFromSelection);
                    ui.close();
                }
                if ui
                    .add_enabled(has_mask, egui::Button::new(tr("Invert mask")))
                    .clicked()
                {
                    cmd = Some(LayerCmd::InvertMask);
                    ui.close();
                }
                if ui
                    .add_enabled(has_mask, egui::Button::new(tr("Delete mask")))
                    .clicked()
                {
                    cmd = Some(LayerCmd::DeleteMask);
                    ui.close();
                }
            });
        });
        let (name, is_adj) = {
            let l = d.stack.active_layer();
            (l.name.clone(), !l.is_pixels())
        };
        ui.horizontal(|ui| {
            // UX-132: named "Layer name" through the label beside it (egui
            // keeps its own node for a text field).
            let label = widgets::named_label(ui.label(tr("Name")), tr("Layer name"));
            let mut s = self.layer_name.clone().unwrap_or(name.clone());
            let r = ui.text_edit_singleline(&mut s).labelled_by(label.id);
            if r.changed() {
                self.layer_name = Some(s.clone());
            }
            if r.lost_focus() {
                self.layer_name = None;
                if !s.trim().is_empty() && s != name {
                    cmd = Some(LayerCmd::Rename(s.trim().to_string()));
                }
            }
        });
        if is_adj {
            ui.label(RichText::new(tr("Double-click an adjustment layer to change it.")).weak());
        }
        if !is_adj {
            let styles = d.stack.active_layer().styles.clone();
            let (c, copy) =
                super::styles_ui::section(ui, &styles, !self.style_clipboard.is_empty());
            if let Some(c) = c {
                cmd = Some(if matches!(c, LayerCmd::PasteStyles(_)) {
                    LayerCmd::PasteStyles(self.style_clipboard.clone())
                } else {
                    c
                });
            }
            if copy {
                self.style_clipboard = styles;
            }
        }
        if let Some(c) = cmd {
            let selects = matches!(c, LayerCmd::Select(_));
            self.layer_cmd(c);
            if selects && let Some(d) = self.docs.get_mut(self.active) {
                d.set_mask_target(false, false);
            }
        }
        if let Some((k, edit_mask, view)) = mask_pick {
            if self
                .docs
                .get(self.active)
                .is_some_and(|d| d.stack.active != k)
            {
                self.layer_cmd(LayerCmd::Select(k));
            }
            if let Some(d) = self.docs.get_mut(self.active) {
                d.set_mask_target(edit_mask, view);
            }
        }
        if let Some(id) = edit {
            self.edit_adjustment(id);
        }
        if let Some(k) = edit_text {
            self.edit_text_layer(k);
        }
        if let Some(op) = adjust {
            self.add_adjustment(op);
        }
    }
}

fn select_layer(d: &mut Doc, id: u64) {
    if let Some(k) = d.stack.layers.iter().position(|l| l.id == id) {
        let _ = d.layer_command(&LayerCmd::Select(k), None);
    }
}
