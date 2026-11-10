//! File › Export: a copy of the visible result for the web, email or print,
//! scaled and compressed, without changing the image or its file.

use eframe::egui::{self, RichText};

use super::{App, widgets};
use crate::core::Image;
use crate::engine::layers::Stack;
use crate::formats::{self, Export, Format};
use crate::i18n::{tr, tr_args};

/// UX-236, UX-325: SVG too, the picture traced into shapes or as
/// Triangulate's triangles.
const FORMATS: &[Format] = &[
    Format::Jpeg,
    Format::Png,
    Format::WebP,
    Format::Avif,
    Format::AvifHdr,
    Format::Gif,
    Format::SvgShapes,
    Format::Svg,
];

/// The file size Export expects (UX-59).
pub struct ExportSize {
    settings: Export,
    /// The watermark when it is on, so a changed one works the size out again.
    mark_key: String,
    /// When the settings were last changed.
    since: f64,
    bytes: Option<usize>,
    computing: Option<std::sync::mpsc::Receiver<Option<Made>>>,
    /// #615: the copy as the file will show it and the picture it is made
    /// from, small, the same size (the copy's, then the picture before it).
    preview: Option<[egui::TextureHandle; 2]>,
}

/// What the worker makes: the file's size and the two small pictures.
type Made = (usize, Option<(Image, Image)>);

/// The preview's box, in points.
const PREVIEW: (usize, usize) = (360, 240);

/// `img` scaled to fit the preview's box (never enlarged).
fn thumb(img: &Image) -> Image {
    let k = (PREVIEW.0 as f32 / img.w as f32)
        .min(PREVIEW.1 as f32 / img.h as f32)
        .min(1.0);
    let (w, h) = (
        ((img.w as f32 * k).round() as usize).max(1),
        ((img.h as f32 * k).round() as usize).max(1),
    );
    crate::ops::transform::resize(img, w, h)
}

/// The size of the file `e` makes of `stack`, and the preview pictures: the
/// copy decoded again (what the file shows), and the picture before.
fn make_preview(stack: &Stack, e: &Export, want: bool) -> Option<Made> {
    let bytes = formats::export(stack, e).ok()?;
    if !want {
        return Some((bytes.len(), None));
    }
    let copy = formats::load_bytes(&bytes, Some(e.format)).ok().map(|c| {
        let before = stack.composite_rgba(None).0;
        let (c, b) = (thumb(&c), thumb(&before));
        // The copy may differ by a pixel in size: show both alike.
        let c = if (c.w, c.h) == (b.w, b.h) {
            c
        } else {
            crate::ops::transform::resize(&c, b.w, b.h)
        };
        (c, b)
    });
    Some((bytes.len(), copy))
}

/// #615: File › Export's "Fit to size": the largest file wanted, the run
/// that finds the settings, and what it said.
pub struct ExportFit {
    pub kb: u32,
    /// #614: the target the copy is cut to (0 none, else 1 + its place in
    /// `crop::FITS`), and whether transparent areas are filled with white.
    pub target: usize,
    pub white: bool,
    /// #624: with a target, the whole picture inside it with this margin in
    /// percent (None: cropped to the target's proportions).
    pub whole: Option<u8>,
    /// #615: the preview: 0 none (to start), 1 the copy, 2 the picture before.
    pub preview: u8,
    run: Option<std::sync::mpsc::Receiver<Option<Export>>>,
    note: Option<String>,
}

impl ExportFit {
    /// The target's size, when one is chosen.
    pub fn size(&self) -> Option<(usize, usize)> {
        let (_, w, h, _) = *super::crop::FITS.get(self.target.checked_sub(1)?)?;
        Some((w, h))
    }

    /// What is exported: the picture cut to the target and filled with
    /// white as chosen. (Choosing a target clears the longest side; Fit to
    /// size may set it again, to go below the target's size.)
    pub fn prepared(&self, stack: &Stack, e: &Export) -> (Stack, Export) {
        if self.size().is_none() && !self.white {
            return (stack.clone(), *e);
        }
        (
            formats::fit_stack(stack, self.size(), self.white, self.whole),
            *e,
        )
    }
}

impl Default for ExportFit {
    fn default() -> Self {
        ExportFit {
            kb: 200,
            target: 0,
            white: false,
            whole: None,
            preview: 0,
            run: None,
            note: None,
        }
    }
}

/// "412 KB", "3.1 MB".
pub fn file_size(bytes: usize) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{} KB", bytes.div_ceil(1000))
    }
}

/// UX-296: the watermark's rows, in File › Export and Batch convert: a tick
/// to add it, and (ticked) its text, place, size and strength. `wm` is the
/// one set watermark; `mark` is this export's choice to use it.
pub fn watermark_cells(ui: &mut egui::Ui, wm: &mut crate::watermark::Watermark, mark: &mut bool) {
    ui.label(tr("Watermark"));
    ui.vertical(|ui| {
        ui.checkbox(mark, tr("Add a watermark"));
        if !*mark {
            return;
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut wm.text)
                .hint_text(tr("© Your name, or a web address"))
                .desired_width(230.0),
        );
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, tr("Watermark text"))
        });
        ui.horizontal(|ui| {
            let combo = egui::ComboBox::from_id_salt("watermark-place")
                .width(110.0)
                .selected_text(tr(wm.corner.title()))
                .show_ui(ui, |ui| {
                    for c in crate::watermark::Corner::ALL {
                        ui.selectable_value(&mut wm.corner, c, tr(c.title()));
                    }
                });
            widgets::named_combo(combo.response, tr("Watermark place"));
            ui.selectable_value(&mut wm.dark, false, tr("Light"));
            ui.selectable_value(&mut wm.dark, true, tr("Dark"));
        });
        for (name, value, range) in [
            (tr("Size"), &mut wm.size, 1..=20u8),
            (tr("Strength"), &mut wm.opacity, 5..=100u8),
        ] {
            ui.horizontal(|ui| {
                let l = ui.label(name);
                ui.add(egui::Slider::new(value, range).suffix("%"))
                    .labelled_by(l.id);
            });
        }
        if !wm.text.trim().is_empty() {
            let missing = crate::text::missing_letters(&wm.text, "");
            if !missing.is_empty() {
                ui.label(
                    RichText::new(tr_args(
                        "The watermark's font cannot draw: {letters}",
                        &[("letters", &missing.iter().collect::<String>())],
                    ))
                    .color(ui.visuals().warn_fg_color),
                );
            }
        }
    });
}

impl App {
    /// The Export window, while open. `e` is edited in place.
    pub(super) fn export_dialog(&mut self, ctx: &egui::Context, e: &mut Export) -> Option<bool> {
        let (w, h) = self
            .docs
            .get(self.active)
            .map_or((0, 0), |d| (d.img.w, d.img.h));
        // F-13: the choice to leave the photo's details out, when there are any.
        let has_details = self
            .docs
            .get(self.active)
            .is_some_and(|d| !d.stack.metadata.is_empty());
        // #617: a picture that was redacted and still carries its details.
        let redacted = self.docs.get(self.active).is_some_and(|d| {
            d.history().iter().any(|h| {
                h.starts_with("Redact")
                    || h.starts_with(&crate::i18n::tr_str_ctx("operation", "Redact"))
            })
        });
        // F-28: "AVIF, HDR" holds light, so it is offered for a picture that has some.
        let has_light = self
            .docs
            .get(self.active)
            .is_some_and(|d| d.stack.has_light());
        // UX-340: "transparency kept" only where the picture can have some: a
        // single plain opaque layer has none.
        let can_be_clear = self
            .docs
            .get(self.active)
            .is_some_and(|d| !d.stack.is_simple());
        let mut result = None;
        // UX-300: the visible pixel layers: the frames an animation has.
        let frames = self
            .docs
            .get(self.active)
            .map_or(0, |d| formats::animation_frames(&d.stack));
        // UX-296: edited here, kept in the settings, used by the export.
        let mut wm = self.tools.watermark.clone();
        crate::watermark::set(wm.clone());
        if let Some(rx) = &self.export_fit.run {
            match rx.try_recv() {
                Ok(found) => {
                    self.export_fit.run = None;
                    self.export_fit.note = Some(match found {
                        Some(f) => {
                            let side = if f.long_side == 0 {
                                String::new()
                            } else {
                                tr_args(", {side} px", &[("side", &f.long_side)])
                            };
                            let said = if matches!(
                                f.format,
                                Format::Jpeg | Format::WebP | Format::Avif | Format::AvifHdr
                            ) {
                                tr_args("Quality {q}%{side}", &[("q", &f.quality), ("side", &side)])
                            } else {
                                tr_args("Fitted{side}", &[("side", &side)])
                            };
                            *e = f;
                            said
                        }
                        None => tr("No picture that small can be made.").into(),
                    });
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.export_fit.run = None,
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let size = self.export_estimate(ctx, *e);
        let preview = self
            .export_size
            .as_ref()
            .and_then(|s| s.preview.as_ref())
            .cloned();
        // Modal, with Esc and Enter (UX-59).
        let keys_free = !ctx.egui_wants_keyboard_input();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            result = Some(false);
        } else if keys_free && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            result = Some(true);
        }
        egui::Modal::new(egui::Id::new("export")).show(ctx, |ui| {
            // UX-310: a narrow window holds the dialog: its rows wrap.
            widgets::fit_narrow(ui, ctx);
            ui.heading(tr("Export"));
            ui.label(
                RichText::new(tr(
                    "A copy of what you see, for sharing. The image and its file stay as they are.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            let mut rows = |ui: &mut egui::Ui| {
            egui::Grid::new("export")
                .num_columns(2)
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    ui.label(tr("Preset"));
                    let current = Export::PRESETS
                        .iter()
                        .find(|(_, p)| *p == Export { mark: false, ..*e })
                        .map_or(tr("Custom"), |(n, _)| tr(n));
                    let combo = egui::ComboBox::from_id_salt("export-preset")
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (name, p) in Export::PRESETS {
                                if ui.selectable_label(Export { mark: false, ..*e } == p, tr(name)).clicked() {
                                    *e = Export { mark: e.mark, ..p };
                                }
                            }
                        });
                    // UX-132: named for assistive tools and the driver.
                    widgets::named_combo(combo.response, tr("Export preset"));
                    ui.end_row();
                    ui.label(tr("Format"));
                    // UX-341: inside a vertical, so the cell is as tall as all
                    // the lines the buttons wrap to.
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            for &f in FORMATS {
                                if f == Format::AvifHdr && !has_light && e.format != f {
                                    continue;
                                }
                                ui.selectable_value(&mut e.format, f, f.ui_description());
                            }
                        });
                    });
                    ui.end_row();
                    // UX-300: the layers as the frames of a GIF or WebP.
                    if matches!(e.format, Format::Gif | Format::WebP) && frames >= 2 {
                        ui.label(tr("Animation"));
                        ui.horizontal(|ui| {
                            let mut on = e.frame_ms > 0;
                            ui.checkbox(&mut on, tr("Animate the layers"));
                            if on {
                                if e.frame_ms == 0 {
                                    e.frame_ms = 200;
                                }
                                let mut ms = e.frame_ms as u32;
                                let l = ui.label(tr("Each frame"));
                                ui.add(egui::DragValue::new(&mut ms).range(10..=10000).suffix(" ms"))
                                    .labelled_by(l.id);
                                e.frame_ms = ms as u16;
                                ui.label(RichText::new(tr_args("{n} frames", &[("n", &frames)])).weak());
                            } else {
                                e.frame_ms = 0;
                            }
                        });
                        ui.end_row();
                    }
                    if e.format == Format::Svg {
                        ui.label("");
                        ui.label(
                            RichText::new(tr(
                                "Vectors: the picture as triangles that follow its edges (Effects › Mosaic & tiles › Triangulate)",
                            ))
                            .weak(),
                        );
                        ui.end_row();
                    }
                    if e.format == Format::SvgShapes {
                        ui.label("");
                        ui.label(
                            RichText::new(tr(
                                "Vectors: the picture traced into shapes of flat color with smooth outlines (Effects › Mosaic & tiles › Vectorize shows them)",
                            ))
                            .weak(),
                        );
                        ui.end_row();
                    }
                    if matches!(
                        e.format,
                        Format::Jpeg | Format::WebP | Format::Avif | Format::AvifHdr
                    ) {
                        // UX-132: named by their labels.
                        let l = ui.label(tr("Quality"));
                        ui.add(egui::Slider::new(&mut e.quality, 10..=100).suffix("%"))
                            .labelled_by(l.id);
                        if e.format == Format::WebP {
                            ui.label(RichText::new(tr("100 = lossless")).weak());
                        }
                        ui.end_row();
                    }
                    if has_details {
                        ui.label(tr("Photo details"));
                        let mut keep = !e.strip_metadata;
                        ui.checkbox(&mut keep, tr("Keep camera and copyright"));
                        e.strip_metadata = !keep;
                        ui.end_row();
                        if keep {
                            // #636: the place apart from the rest.
                            ui.label("");
                            let mut place = !e.strip_location;
                            ui.checkbox(&mut place, tr("Keep where it was taken (GPS)"));
                            e.strip_location = !place;
                            ui.end_row();
                        }
                        if redacted && keep {
                            ui.label("");
                            ui.label(
                                RichText::new(tr(
                                    "This picture was redacted, but the file still carries its camera, copyright and location details. Untick the box to leave them out.",
                                ))
                                .color(ui.visuals().warn_fg_color),
                            );
                            ui.end_row();
                        }
                    }
                    sharpen_row(ui, &mut e.sharpen);
                    // #614: a target's size, as Crop's Fit for, and white
                    // behind what is clear.
                    ui.label(tr("Fit for"));
                    ui.horizontal(|ui| {
                        let was = self.export_fit.target;
                        let now = super::crop::FITS.get(self.export_fit.target.wrapping_sub(1));
                        let combo = egui::ComboBox::from_id_salt("export-fit-for")
                            .selected_text(now.map_or(tr("None"), |f| tr(f.0)))
                            .height(320.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.export_fit.target, 0, tr("None"));
                                for (k, (name, _, _, why)) in super::crop::FITS.iter().enumerate() {
                                    ui.selectable_value(&mut self.export_fit.target, k + 1, tr(name))
                                        .on_hover_text(tr(why));
                                }
                            });
                        widgets::named_combo(combo.response, tr("Export fit for"));
                        if self.export_fit.target != was && self.export_fit.target != 0 {
                            e.long_side = 0;
                        }
                        if can_be_clear {
                            ui.checkbox(&mut self.export_fit.white, tr("White background"));
                        }
                    });
                    ui.end_row();
                    // #624: the product whole, in the middle, with room around it.
                    if self.export_fit.target != 0 {
                        ui.label("");
                        ui.horizontal(|ui| {
                            let mut on = self.export_fit.whole.is_some();
                            ui.checkbox(&mut on, tr("Keep the whole picture"));
                            let mut m = self.export_fit.whole.unwrap_or(10);
                            if on {
                                let l = ui.label(tr("Margin"));
                                ui.add(egui::DragValue::new(&mut m).range(0..=40).suffix(" %"))
                                    .labelled_by(l.id);
                            }
                            self.export_fit.whole = on.then_some(m);
                        });
                        ui.end_row();
                    }
                    let l = ui.label(tr("Longest side"));
                    ui.horizontal(|ui| {
                        let mut v = e.long_side as u32;
                        ui.add_enabled(
                            self.export_fit.target == 0,
                            egui::DragValue::new(&mut v).range(0..=30000).suffix(" px"),
                        )
                        .labelled_by(l.id);
                        e.long_side = v as usize;
                        ui.label(RichText::new(tr("(0 = as is)")).weak());
                    });
                    ui.end_row();
                    // #615: the best settings for a file of at most this size.
                    let l = ui.label(tr("Fit to size"));
                    ui.horizontal(|ui| {
                        let busy = self.export_fit.run.is_some();
                        ui.add_enabled(
                            !busy,
                            egui::DragValue::new(&mut self.export_fit.kb)
                                .range(5..=50000)
                                .suffix(" KB"),
                        )
                        .labelled_by(l.id);
                        if ui.add_enabled(!busy, egui::Button::new(tr("Fit"))).clicked()
                            && let Some(d) = self.docs.get(self.active)
                        {
                            let (stack, want) = self.export_fit.prepared(&d.current_stack(), e);
                            let max = self.export_fit.kb as usize * 1000;
                            self.export_fit.run = Some(super::platform::spawn(move || {
                                formats::fit_export(&stack, &want, max)
                            }));
                            self.export_fit.note = Some(tr("working it out…").into());
                        }
                        if let Some(n) = &self.export_fit.note {
                            ui.label(RichText::new(n.as_str()).weak());
                        }
                    });
                    ui.end_row();
                    watermark_cells(ui, &mut wm, &mut e.mark);
                    ui.end_row();
                    let target = self.export_fit.size();
                    let (ow, oh) = target.unwrap_or_else(|| formats::export_size(w, h, e.long_side));
                    ui.label(tr("Result"));
                    let kept = if can_be_clear && formats::keeps_transparency(e.format) {
                        tr(", transparency kept")
                    } else {
                        ""
                    };
                    if target.is_some() {
                        ui.label(format!("{ow} × {oh}{kept}"));
                    } else if (ow, oh) != (w, h) {
                        // UX-149: a copy scaled down says so, plainly.
                        ui.label(
                            RichText::new(tr_args(
                                "{ow} × {oh}, scaled down from {w} × {h}{kept}",
                                &[("ow", &ow), ("oh", &oh), ("w", &w), ("h", &h), ("kept", &kept)],
                            ))
                                .color(ui.visuals().warn_fg_color),
                        );
                    } else {
                        ui.label(format!("{ow} × {oh}{kept}"));
                    }
                    ui.end_row();
                    ui.label(tr("File size"));
                    ui.label(match size {
                        Some(n) => tr_args("about {size}", &[("size", &file_size(n))]),
                        None => tr("working it out…").into(),
                    });
                    ui.end_row();
                    // #615: the copy as the file shows it, or the picture
                    // before it, one to look at over the other (off to
                    // start: it makes the dialog tall).
                    ui.label(tr("Preview"));
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.export_fit.preview, 0, tr("None"));
                            ui.selectable_value(&mut self.export_fit.preview, 1, tr("Copy"));
                            ui.selectable_value(&mut self.export_fit.preview, 2, tr("Original"));
                        });
                        if self.export_fit.preview != 0 {
                            let (w, h) = (PREVIEW.0 as f32, PREVIEW.1 as f32);
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(w, h),
                                egui::Sense::hover(),
                            );
                            match &preview {
                                Some([copy, before]) => {
                                    let tex = if self.export_fit.preview == 2 { before } else { copy };
                                    let at = egui::Rect::from_center_size(rect.center(), tex.size_vec2());
                                    egui::Image::new(tex).paint_at(ui, at);
                                }
                                None => {
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        tr("working it out…"),
                                        egui::FontId::proportional(13.0),
                                        ui.visuals().weak_text_color(),
                                    );
                                }
                            }
                        }
                    });
                    ui.end_row();
                });
            };
            // On a short window the rows scroll, so Export and Cancel stay on
            // screen (#629); a tall one lays them out plainly.
            if ctx.content_rect().height() < 760.0 {
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 190.0).max(160.0))
                    .show(ui, |ui| rows(ui));
            } else {
                rows(ui);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let primary = egui::Button::new(
                    RichText::new(tr("Export…"))
                        .strong()
                        .color(egui::Color32::WHITE),
                )
                .fill(super::widgets::ACCENT);
                if ui.add(primary).clicked() {
                    result = Some(true);
                }
                if ui.button(tr("Cancel")).clicked() {
                    result = Some(false);
                }
            });
        });
        if wm != self.tools.watermark {
            self.tools.watermark = wm.clone();
        }
        crate::watermark::set(wm);
        if result.is_some() {
            self.export_size = None;
        }
        result
    }

    /// The size of the file `e` makes, once known: worked out in the
    /// background after the settings rest for a moment (UX-59).
    fn export_estimate(&mut self, ctx: &egui::Context, e: Export) -> Option<usize> {
        let now = ctx.input(|i| i.time);
        let mut key = if e.mark {
            format!("{:?}", self.tools.watermark)
        } else {
            String::new()
        };
        key.push_str(&format!(
            "|{}|{}|{:?}|{}",
            self.export_fit.target,
            self.export_fit.white,
            self.export_fit.whole,
            self.export_fit.preview != 0
        ));
        let s = self.export_size.get_or_insert_with(|| ExportSize {
            settings: e,
            mark_key: key.clone(),
            since: now,
            bytes: None,
            computing: None,
            preview: None,
        });
        if s.settings != e || s.mark_key != key {
            // The last preview stays until the new one is ready.
            *s = ExportSize {
                settings: e,
                mark_key: key,
                since: now,
                bytes: None,
                computing: None,
                preview: s.preview.take(),
            };
        }
        if let Some(rx) = &s.computing {
            match rx.try_recv() {
                Ok(made) => {
                    s.bytes = made.as_ref().map(|m| m.0);
                    if let Some((_, Some((copy, before)))) = made {
                        let tex = |name: &str, i: &Image| {
                            ctx.load_texture(
                                name,
                                egui::ColorImage::from_rgb([i.w, i.h], i.px.as_flattened()),
                                egui::TextureOptions::LINEAR,
                            )
                        };
                        s.preview =
                            Some([tex("export-copy", &copy), tex("export-before", &before)]);
                    }
                    s.computing = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => s.computing = None,
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
            }
        } else if s.bytes.is_none()
            && cfg!(target_arch = "wasm32")
            && matches!(e.format, Format::Avif | Format::AvifHdr)
        {
            // F-29: an AVIF takes seconds to make on the browser's one
            // thread: its size is not worked out in advance there.
        } else if s.bytes.is_none() {
            if now - s.since < 0.3 {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            } else if let Some(d) = self.docs.get(self.active) {
                let (stack, e) = self.export_fit.prepared(&d.current_stack(), &e);
                let want = self.export_fit.preview != 0;
                s.computing = Some(super::platform::spawn(move || {
                    make_preview(&stack, &e, want)
                }));
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        self.export_size.as_ref().and_then(|s| s.bytes)
    }

    /// F-29: downloads the AVIF the worker made, or says why it could not.
    pub(super) fn poll_export(&mut self, ctx: &egui::Context) {
        let Some((name, rx)) = &self.export_job else {
            return;
        };
        let got = match rx.try_recv() {
            Ok(r) => Some(r),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        let name = name.clone();
        self.export_job = None;
        self.notice = None;
        match got {
            Some(Ok(bytes)) => {
                #[cfg(target_arch = "wasm32")]
                if let Err(err) = super::platform::download(&name, &bytes) {
                    self.message = Some(tr_args("Can't export: {err}", &[("err", &err)]));
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = (name, bytes);
            }
            Some(Err(err)) => self.message = Some(tr_args("Can't export: {err}", &[("err", &err)])),
            None => {
                self.message = Some(tr_args(
                    "Can't export: {err}",
                    &[("err", &"the worker stopped")],
                ))
            }
        }
    }

    /// Writes the export (asks where on the desktop; downloads on the web).
    pub(super) fn do_export(&mut self, e: Export) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let stem = std::path::Path::new(&d.name)
            .file_stem()
            .map_or("image".into(), |s| s.to_string_lossy().into_owned());
        let name = format!("{stem}.{}", e.format.extensions()[0]);
        // #614: the picture as the target and the background ask.
        #[cfg(not(target_arch = "wasm32"))]
        let target = self.export_fit.size();
        let (shown, e) = self.export_fit.prepared(&d.current_stack(), &e);
        // F-29: in the browser an AVIF is made in a worker, so that the page
        // keeps drawing; it is downloaded when it is ready.
        #[cfg(target_arch = "wasm32")]
        if matches!(e.format, Format::Avif | Format::AvifHdr) {
            if self.export_job.is_some() {
                self.message = Some(tr("An export is still being made; wait for it.").to_string());
                return;
            }
            let input = crate::engine::work::Input {
                task: crate::engine::work::Task::ExportAvif {
                    export: e,
                    mark: e.mark.then(crate::watermark::current),
                },
                img: crate::core::Image::new(1, 1, [0; 3]),
                alpha: None,
                sel: None,
                images: Default::default(),
                stack: Some(shown.clone()),
            };
            let rx =
                super::platform::run_task(input, super::platform::Lane::Keep, &self.egui, |r| {
                    match r {
                        Ok(crate::engine::work::Output::Bytes(b)) => Ok(b),
                        Ok(_) => Err("the worker gave something else".to_string()),
                        Err(e) => Err(e),
                    }
                });
            self.export_job = Some((name, rx));
            // Shown until it is ready (the poll clears it); ten minutes at most.
            let until = self.egui.input(|i| i.time) + 600.0;
            self.notice = Some((tr("Making the AVIF…").to_string(), until));
            return;
        }
        let bytes = match formats::export(&shown, &e) {
            Ok(b) => b,
            Err(err) => {
                self.message = Some(tr_args("Can't export: {err}", &[("err", &err)]));
                return;
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            if std::env::var_os("PIXTORIUM_NO_DIALOGS").is_some() {
                return; // tests: as if canceled
            }
            let Some(path) = rfd::FileDialog::new()
                .set_title(tr("Export"))
                .set_file_name(&name)
                .add_filter(e.format.ui_description(), e.format.extensions())
                .save_file()
            else {
                return;
            };
            match std::fs::write(&path, &bytes) {
                Ok(()) => {
                    // UX-149: a copy scaled down says so.
                    let (ow, oh) = formats::export_size(shown.w, shown.h, e.long_side);
                    let scaled = if target.is_some() && (ow, oh) == (shown.w, shown.h) {
                        tr_args(
                            " at {ow} × {oh} px, cropped to fit",
                            &[("ow", &ow), ("oh", &oh)],
                        )
                    } else if (ow, oh) != (d.img.w, d.img.h) {
                        tr_args(
                            " at {ow} × {oh} px, scaled down from {w} × {h}",
                            &[("ow", &ow), ("oh", &oh), ("w", &d.img.w), ("h", &d.img.h)],
                        )
                    } else {
                        String::new()
                    };
                    self.message = Some(tr_args(
                        "Exported {path} ({kb} KB){scaled}.",
                        &[
                            ("path", &path.display()),
                            ("kb", &(bytes.len() / 1024)),
                            ("scaled", &scaled),
                        ],
                    ))
                }
                Err(err) => self.message = Some(tr_args("Can't export: {err}", &[("err", &err)])),
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Err(err) = super::platform::download(&name, &bytes) {
            self.message = Some(tr_args("Can't export: {err}", &[("err", &err)]));
        }
    }
}

/// UX-308: the Sharpen row of File › Export and Batch convert: the combo
/// for the output sharpening level (0 none, 1 low, 2 standard, 3 high).
pub fn sharpen_row(ui: &mut egui::Ui, level: &mut u8) {
    ui.label(tr("Sharpen"));
    let combo = egui::ComboBox::from_id_salt("export-sharpen")
        .selected_text(match *level {
            0 => tr("None"),
            1 => tr("Low"),
            2 => tr("Standard"),
            _ => tr("High"),
        })
        .show_ui(ui, |ui| {
            for (v, n) in [
                (0u8, tr("None")),
                (1, tr("Low")),
                (2, tr("Standard")),
                (3, tr("High")),
            ] {
                ui.selectable_value(level, v, n);
            }
        });
    widgets::named_combo(combo.response, tr("Sharpen"));
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sizes_read_as_people_say_them() {
        assert_eq!(file_size(412_300), "413 KB");
        assert_eq!(file_size(3_140_000), "3.1 MB");
    }

    #[test]
    fn exports_are_never_enlarged() {
        assert_eq!(formats::export_size(4000, 3000, 2048), (2048, 1536));
        assert_eq!(formats::export_size(300, 200, 2048), (300, 200));
        assert_eq!(formats::export_size(300, 200, 0), (300, 200));
        assert_eq!(formats::export_size(1000, 3000, 1080), (360, 1080));
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    fn picture() -> Stack {
        let mut img = Image::new(480, 320, [0; 3]);
        for y in 0..320 {
            for x in 0..480 {
                let v = ((x * 5 + y * 3) % 251) as u8;
                img.set(x, y, [v, 255 - v, ((x * y) % 256) as u8]);
            }
        }
        Stack::new(img)
    }

    /// #615: the preview's copy is what the file decodes to, so a harsh
    /// quality shows against the original and a lossless copy shows none; both
    /// are small and the same size.
    #[test]
    fn the_preview_shows_what_the_file_keeps() {
        let mut e = Export::PRESETS[0].1;
        e.long_side = 0;
        e.format = Format::Jpeg;
        e.quality = 10;
        let (bytes, pair) = make_preview(&picture(), &e, true).unwrap();
        let (copy, before) = pair.unwrap();
        assert!(bytes > 0);
        assert_eq!((copy.w, copy.h), (before.w, before.h));
        assert!(copy.w <= PREVIEW.0 && copy.h <= PREVIEW.1);
        let off = copy
            .px
            .iter()
            .zip(&before.px)
            .map(|(a, b)| a[0].abs_diff(b[0]) as u32)
            .sum::<u32>();
        assert!(off > copy.px.len() as u32, "a quality of 10 shows: {off}");
        e.format = Format::Png;
        let (_, pair) = make_preview(&picture(), &e, true).unwrap();
        let (copy, before) = pair.unwrap();
        assert_eq!(copy.px, before.px, "a lossless copy is the original");
    }
}
