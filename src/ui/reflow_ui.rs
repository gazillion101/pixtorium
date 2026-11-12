//! File › Resize design for…: the open design on a canvas of another target's
//! size, as a new picture, the picture positioned where the canvas keeps it
//! (UX-391, #618).

use eframe::egui::{self, RichText};

use super::{App, Dialog};
use crate::i18n::{tr, tr_args};

/// What the window holds between frames: the target, where the picture sits
/// in the canvas, and the preview drawn last.
pub struct State {
    /// The target's place in `crop::FITS`.
    pub which: usize,
    /// The kept window's place on the cover-scaled picture: 0 left or top,
    /// 1 right or bottom, 0.5 the middle.
    pub at: (f32, f32),
    /// The preview drawn last: the texture, the target and place it shows,
    /// and the picture's version.
    preview: Option<(egui::TextureHandle, usize, (f32, f32), u64)>,
}

impl Default for State {
    fn default() -> Self {
        State {
            which: 0,
            at: (0.5, 0.5),
            preview: None,
        }
    }
}

/// The preview's canvas: the target at most 480 long on its long side.
fn preview_size((w, h): (usize, usize)) -> (usize, usize) {
    let f = (w.max(h) as f32 / 480.0).max(1.0);
    (
        ((w as f32 / f).round() as usize).max(1),
        ((h as f32 / f).round() as usize).max(1),
    )
}

impl App {
    /// File › Resize design for…
    pub(super) fn open_reflow(&mut self) {
        if !self.docs.is_empty() {
            self.dialog = Some(Dialog::Reflow(State::default()));
        }
    }

    pub(super) fn reflow_dialog(&mut self, ctx: &egui::Context, mut st: State) {
        let mut result = None;
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let (w, h) = (d.stack.w, d.stack.h);
        // The result small, so a drag shows what it does.
        let fresh = match &st.preview {
            Some((_, which, at, version)) => {
                (*which, *at, *version) != (st.which, st.at, d.version)
            }
            None => true,
        };
        if fresh {
            let f = super::crop::FITS[st.which];
            let p = preview_size((f.1, f.2));
            let stack = d.current_stack();
            let img = crate::engine::reflow::reflow(&stack, p, (st.at.0 as f64, st.at.1 as f64))
                .flattened();
            let ci = egui::ColorImage::from_rgb([img.w, img.h], img.px.as_flattened());
            let tex = ctx.load_texture("reflow-preview", ci, egui::TextureOptions::LINEAR);
            st.preview = Some((tex, st.which, st.at, d.version));
        }
        let (tex, pw, ph) = {
            let (tex, ..) = st.preview.as_ref().expect("drawn above");
            let f = super::crop::FITS[st.which];
            let (pw, ph) = preview_size((f.1, f.2));
            (tex.clone(), pw, ph)
        };
        egui::Modal::new(egui::Id::new("reflow")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(tr("Resize design"));
            ui.label(
                RichText::new(tr(
                    "The same design on a canvas of another size, as a new picture: the background covers it, the other layers keep their shape and place, and the words stay text.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            for (i, (name, tw, th, why)) in super::crop::FITS.iter().enumerate() {
                ui.selectable_value(&mut st.which, i, format!("{} ({tw} × {th})", tr(name)))
                    .on_hover_text(tr(why));
            }
            ui.add_space(6.0);
            // The canvas as it will be, the picture dragged into place.
            let fit = (ui.available_width().min(360.0) / pw as f32).min(260.0 / ph as f32);
            let (box_w, box_h) = (pw as f32 * fit, ph as f32 * fit);
            let (rect, resp) = ui
                .allocate_exact_size(egui::vec2(box_w, box_h), egui::Sense::click_and_drag());
            let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            ui.painter().image(tex.id(), rect, uv, egui::Color32::WHITE);
            ui.painter().rect_stroke(
                rect,
                0.0,
                ui.visuals().widgets.noninteractive.bg_stroke,
                egui::StrokeKind::Inside,
            );
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Image, true, tr("Picture position"))
            });
            // How far the picture can travel under the canvas, on screen:
            // none along a side the cover scale fills exactly.
            let s = (box_w / w as f32).max(box_h / h as f32);
            let extra = (w as f32 * s - box_w, h as f32 * s - box_h);
            let moved = |v: f32, dv: f32, extra: f32| {
                if extra < 0.5 {
                    0.5
                } else {
                    (v - dv / extra).clamp(0.0, 1.0)
                }
            };
            if resp.clicked() {
                resp.request_focus();
            }
            let (mut dx, mut dy) = (0.0, 0.0);
            if resp.has_focus() {
                ui.input(|i| {
                    let on = |k: egui::Key| if i.key_pressed(k) { 1.0 } else { 0.0 };
                    dx = on(egui::Key::ArrowRight) - on(egui::Key::ArrowLeft);
                    dy = on(egui::Key::ArrowDown) - on(egui::Key::ArrowUp);
                });
            }
            if resp.dragged() {
                let d = resp.drag_delta();
                (dx, dy) = (d.x, d.y);
            }
            // The picture moves with the pointer (and the arrows), under the
            // canvas's window.
            st.at = (moved(st.at.0, dx, extra.0), moved(st.at.1, dy, extra.1));
            if resp.dragged() {
                ctx.request_repaint();
            }
            ui.label(
                RichText::new(tr(
                    "Drag the picture to choose the part the canvas keeps; the arrow keys nudge it.",
                ))
                .weak(),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Reset")).clicked() {
                    st.at = (0.5, 0.5);
                }
                ui.add_space(8.0);
                if ui.button(tr("Create")).clicked() {
                    result = Some(true);
                }
                if ui.button(tr("Cancel")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    result = Some(false);
                }
            });
        });
        match result {
            Some(true) => {
                let Some(d) = self.docs.get(self.active) else {
                    return;
                };
                let (target, w, h) = {
                    let f = super::crop::FITS[st.which];
                    (tr(f.0).to_string(), f.1, f.2)
                };
                let stack = crate::engine::reflow::reflow(
                    &d.current_stack(),
                    (w, h),
                    (st.at.0 as f64, st.at.1 as f64),
                );
                let name = tr_args(
                    "{name} ({target})",
                    &[("name", &d.name), ("target", &target)],
                );
                self.add_layered_doc(name, None, stack);
            }
            Some(false) => {}
            None => self.dialog = Some(Dialog::Reflow(st)),
        }
    }
}
