//! Small widgets shared by the toolbox and the dialogs, and the app's look.

/// AS-87: the lessons, under "Learn", in an empty Assistant panel;
/// the one chosen.
pub fn lessons_list(
    ui: &mut egui::Ui,
    enabled: bool,
) -> Option<&'static crate::engine::lessons::Lesson> {
    let mut chosen = None;
    ui.add_space(14.0);
    ui.label(egui::RichText::new(crate::i18n::tr("Learn")).strong());
    ui.label(
        egui::RichText::new(crate::i18n::tr("A practice picture with a problem; the assistant teaches you to fix it, a step at a time."))
            .weak()
            .small(),
    );
    ui.horizontal_wrapped(|ui| {
        for l in crate::engine::lessons::LESSONS {
            let b = egui::Button::new(egui::RichText::new(crate::i18n::tr(l.title)).small())
                .corner_radius(10.0);
            if ui.add_enabled(enabled, b).clicked() {
                chosen = Some(l);
            }
        }
    });
    chosen
}

use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2,
};

use crate::core::Rgb;

/// The accent color: the original default "system color" (the original settings file
/// RED=0 GREEN=166 BLUE=166).
pub const ACCENT: Color32 = Color32::from_rgb(0, 150, 150);

/// A slightly more contemporary look: rounder corners, more air, the teal
/// accent for selections and the default button.
/// UX-49, UX-80: text that reads comfortably in both themes:
/// body and secondary text at least 4.5:1 against the panels.
pub fn legible_text(ctx: &egui::Context) {
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_gray(214);
        s.visuals.weak_text_color = Some(Color32::from_gray(172));
    });
    ctx.style_mut_of(egui::Theme::Light, |s| {
        s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_gray(40);
        s.visuals.weak_text_color = Some(Color32::from_gray(96));
    });
}

/// UX-116: the prompt bar's placeholder, dimmer than secondary text (the
/// owner: "make the placeholder in AI input dimmer"): still 3:1 against the
/// panel, as a placeholder needs only to be seen, not read like a label.
pub fn placeholder_color(visuals: &egui::Visuals) -> Color32 {
    if visuals.dark_mode {
        Color32::from_gray(112)
    } else {
        Color32::from_gray(140)
    }
}

/// UX-116: a text field whose placeholder is drawn in
/// [`placeholder_color`]. egui paints a hint in the weak text color,
/// whatever color it was given, so that color is set around the field.
pub fn with_placeholder<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        let c = placeholder_color(ui.visuals());
        ui.visuals_mut().weak_text_color = Some(c);
        add(ui)
    })
    .inner
}

/// The WCAG contrast ratio of two colors (1 to 21).
#[cfg(test)]
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The first row of a window made without the toolkit's title bar: the
/// title and a close button that is named in the interface's language
/// (UX-286: the toolkit's own is named in English). True when it was clicked.
pub fn window_header(ui: &mut egui::Ui, title: &str) -> bool {
    let mut shut = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).heading());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let b = ui
                .button(egui_phosphor::regular::X)
                .on_hover_text(crate::i18n::tr("Close"));
            shut = named(b, crate::i18n::tr("Close")).clicked();
        });
    });
    ui.separator();
    shut
}

/// The size of small text, in points (UX-277).
pub const SMALL_TEXT: f32 = 11.5;

/// The size of the words typed to the assistant, in points (UX-431).
pub const PROMPT_TEXT: f32 = 15.0;

pub fn apply_style(ctx: &egui::Context) {
    // The fonts: egui's, the Phosphor icons (`egui_phosphor::regular::*`
    // glyphs render inline with text), and the language's own (LC-12).
    crate::fonts::install(ctx);
    ctx.all_styles_mut(|s| {
        // UX-277: the small text (hints, the step counter, the key's privacy
        // note) stays readable.
        if let Some(f) = s.text_styles.get_mut(&egui::TextStyle::Small) {
            f.size = SMALL_TEXT;
        }
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(8.0, 3.0);
        s.spacing.slider_width = 160.0;
        s.visuals.window_corner_radius = CornerRadius::same(10);
        s.visuals.menu_corner_radius = CornerRadius::same(8);
        for w in [
            &mut s.visuals.widgets.noninteractive,
            &mut s.visuals.widgets.inactive,
            &mut s.visuals.widgets.hovered,
            &mut s.visuals.widgets.active,
            &mut s.visuals.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(5);
        }
        s.visuals.selection.bg_fill =
            ACCENT.gamma_multiply(if s.visuals.dark_mode { 0.75 } else { 0.55 });
        s.visuals.selection.stroke = Stroke::new(
            1.0,
            if s.visuals.dark_mode {
                Color32::WHITE
            } else {
                Color32::BLACK
            },
        );
        s.visuals.hyperlink_color = if s.visuals.dark_mode {
            Color32::from_rgb(80, 210, 210)
        } else {
            ACCENT
        };
        s.visuals.slider_trailing_fill = true;
    });
}

pub fn to_color(c: Rgb) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// A square color well; click to edit. With `bevel` it is drawn like the
/// original toolbox's 3D bitmap buttons.
/// Gives an icon-only control its name for screen readers and assistive
/// tools (its tooltip alone is not exposed).
pub fn named(r: egui::Response, name: &str) -> egui::Response {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    r
}

/// UX-132: names a label (an icon) for assistive tools and the GUI driver.
pub fn named_label(r: egui::Response, name: &str) -> egui::Response {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, name));
    r
}

/// UX-132: names a choice box for assistive tools and the GUI driver.
pub fn named_combo(r: egui::Response, name: &str) -> egui::Response {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, name));
    r
}

/// UX-132: names a slider for assistive tools and the GUI driver.
pub fn named_slider(r: egui::Response, name: &str, value: f64) -> egui::Response {
    r.widget_info(|| egui::WidgetInfo::slider(true, value, name));
    r
}

pub fn swatch(ui: &mut egui::Ui, c: &mut Rgb, side: f32, bevel: bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let p = ui.painter();
    if bevel {
        // Light top-left, dark bottom-right, black outer line: the 1993 look.
        p.rect_filled(rect, 0.0, Color32::BLACK);
        let r = rect.shrink(1.0);
        p.rect_filled(r, 0.0, Color32::from_gray(128));
        p.rect_filled(
            Rect::from_min_max(r.min, r.max - vec2(1.0, 1.0)),
            0.0,
            Color32::WHITE,
        );
        p.rect_filled(r.shrink(1.0), 0.0, Color32::from_gray(192));
        p.rect_filled(r.shrink(3.0), 0.0, to_color(*c));
    } else {
        p.rect_filled(rect, 5.0, to_color(*c));
        p.rect_stroke(
            rect,
            5.0,
            ui.visuals().widgets.inactive.bg_stroke,
            egui::StrokeKind::Inside,
        );
    }
    if resp.hovered() {
        p.rect_stroke(
            rect.expand(1.0),
            2.0,
            Stroke::new(1.0, ui.visuals().hyperlink_color),
            egui::StrokeKind::Outside,
        );
    }
    // Clicks inside (the hex field, the values) keep it open.
    let popup = egui::Popup::from_toggle_button_response(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let mut changed = false;
    popup.show(|ui| {
        changed = color_picker(ui, c);
    });
    if changed {
        resp.mark_changed();
    }
    resp
}

/// Hue (0..1), saturation and value of a color.
pub fn to_hsv(c: Rgb) -> [f32; 3] {
    let [r, g, b] = c.map(|v| v as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h, if max == 0.0 { 0.0 } else { d / max }, max]
}

pub fn from_hsv([h, s, v]: [f32; 3]) -> Rgb {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h6 % 2.0 - 1.0).abs());
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|t| ((t + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// UX-79: the color picker, in plain words: a saturation and
/// brightness square, a hue strip, a hex code (#00A6A6, which a pasted
/// code replaces) and the Red, Green and Blue values (0..255).
pub fn color_picker(ui: &mut egui::Ui, c: &mut Rgb) -> bool {
    let id = ui.id().with("pixtorium-picker");
    // The hue and saturation are kept, so a gray or black keeps them.
    let mut hsv = ui
        .data(|d| d.get_temp::<([f32; 3], Rgb)>(id))
        .filter(|(_, was)| was == c)
        .map_or_else(|| to_hsv(*c), |(h, _)| h);
    let before = *c;
    let side = 180.0;
    // The square: saturation across, brightness up.
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    let n = 16;
    let mut mesh = egui::Mesh::default();
    for j in 0..=n {
        for i in 0..=n {
            let (s, v) = (i as f32 / n as f32, 1.0 - j as f32 / n as f32);
            mesh.colored_vertex(
                rect.min
                    + vec2(
                        rect.width() * i as f32 / n as f32,
                        rect.height() * j as f32 / n as f32,
                    ),
                to_color(from_hsv([hsv[0], s, v])),
            );
        }
    }
    for j in 0..n {
        for i in 0..n {
            let k = (j * (n + 1) + i) as u32;
            mesh.add_triangle(k, k + 1, k + n as u32 + 1);
            mesh.add_triangle(k + 1, k + n as u32 + 2, k + n as u32 + 1);
        }
    }
    ui.painter().add(mesh);
    if let Some(p) = resp.interact_pointer_pos() {
        hsv[1] = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        hsv[2] = 1.0 - ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
    }
    let dot = rect.min + vec2(hsv[1] * rect.width(), (1.0 - hsv[2]) * rect.height());
    ui.painter()
        .circle_stroke(dot, 5.0, Stroke::new(2.0, Color32::WHITE));
    ui.painter()
        .circle_stroke(dot, 6.5, Stroke::new(1.0, Color32::BLACK));
    named(resp, "Saturation and brightness");
    // The hue strip.
    let (strip, hresp) = ui.allocate_exact_size(vec2(side, 14.0), Sense::click_and_drag());
    let mut mesh = egui::Mesh::default();
    let m = 36;
    for i in 0..=m {
        let t = i as f32 / m as f32;
        let col = to_color(from_hsv([t, 1.0, 1.0]));
        let x = strip.left() + strip.width() * t;
        mesh.colored_vertex(egui::pos2(x, strip.top()), col);
        mesh.colored_vertex(egui::pos2(x, strip.bottom()), col);
        if i > 0 {
            let k = 2 * i as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    ui.painter().add(mesh);
    if let Some(p) = hresp.interact_pointer_pos() {
        hsv[0] = ((p.x - strip.left()) / strip.width()).clamp(0.0, 0.999);
    }
    let hx = strip.left() + hsv[0] * strip.width();
    ui.painter().rect_stroke(
        Rect::from_min_max(
            egui::pos2(hx - 2.0, strip.top() - 1.0),
            egui::pos2(hx + 2.0, strip.bottom() + 1.0),
        ),
        1.0,
        Stroke::new(1.5, Color32::WHITE),
        egui::StrokeKind::Outside,
    );
    named(hresp, "Hue");
    if hsv
        != ui
            .data(|d| d.get_temp::<([f32; 3], Rgb)>(id))
            .map_or(to_hsv(before), |(h, _)| h)
    {
        *c = from_hsv(hsv);
    }
    // The code and the three values.
    ui.horizontal(|ui| {
        ui.label(crate::i18n::tr("Hex"));
        let tid = id.with("hex");
        let mut text = ui
            .data(|d| d.get_temp::<(String, Rgb)>(tid))
            .filter(|(_, was)| was == c)
            .map_or_else(
                || format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]),
                |(t, _)| t,
            );
        let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(80.0));
        named(r.clone(), "Hex color code");
        if r.changed() {
            let t = text.trim().trim_start_matches('#');
            if t.len() == 6
                && let Ok(v) = u32::from_str_radix(t, 16)
            {
                *c = [(v >> 16) as u8, (v >> 8) as u8, v as u8];
                hsv = to_hsv(*c);
            }
        }
        ui.data_mut(|d| d.insert_temp(tid, (text, *c)));
    });
    ui.horizontal(|ui| {
        for (k, name) in ["Red", "Green", "Blue"].into_iter().enumerate() {
            ui.label(&name[..1]).on_hover_text(name);
            let r = ui.add(egui::DragValue::new(&mut c[k]).range(0..=255));
            if r.changed() {
                hsv = to_hsv(*c);
            }
            named(r, name);
        }
    });
    ui.data_mut(|d| d.insert_temp(id, (hsv, *c)));
    *c != before
}

/// A labeled section inside a dialog.
/// The width of `text` on one line in the button font.
pub fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE))
        .size()
        .x
}

/// UX-265: the room the prompt bar keeps to the right of its text field
/// for the Guide me toggle and the Ask (or Stop) button: `least` (what
/// English needs) plus however much wider the buttons are in this language
/// than in English, so English does not change and a longer language gets
/// the room it needs. Each button is a `(shown, English)` pair of texts.
pub fn prompt_buttons_width(
    ui: &egui::Ui,
    guide: (&str, &str),
    ask: (&str, &str),
    stop: (&str, &str),
    least: f32,
) -> f32 {
    let w = |t: &str| text_width(ui, t);
    let grow = (w(guide.0) - w(guide.1)).max(0.0)
        + (w(ask.0).max(w(stop.0)) - w(ask.1).max(w(stop.1))).max(0.0);
    least + grow
}

pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(title.to_uppercase())
            .small()
            .strong()
            .color(ui.visuals().weak_text_color()),
    );
}

/// A plot of transfer curves (input → output, 0..255) with a grid and the
/// identity diagonal.
pub fn curve_plot(ui: &mut egui::Ui, curves: &[(&[u8; 256], Color32)], size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let v = ui.visuals();
    p.rect_filled(rect, 6.0, v.extreme_bg_color);
    let grid = Stroke::new(
        1.0,
        v.widgets.noninteractive.bg_stroke.color.gamma_multiply(0.6),
    );
    for i in 1..4 {
        let t = i as f32 / 4.0;
        p.line_segment(
            [
                pos2(rect.left() + rect.width() * t, rect.top()),
                pos2(rect.left() + rect.width() * t, rect.bottom()),
            ],
            grid,
        );
        p.line_segment(
            [
                pos2(rect.left(), rect.top() + rect.height() * t),
                pos2(rect.right(), rect.top() + rect.height() * t),
            ],
            grid,
        );
    }
    let at = |i: usize, o: u8| {
        pos2(
            rect.left() + rect.width() * i as f32 / 255.0,
            rect.bottom() - rect.height() * o as f32 / 255.0,
        )
    };
    p.extend(Shape::dashed_line(
        &[rect.left_bottom(), rect.right_top()],
        Stroke::new(1.0, v.weak_text_color()),
        4.0,
        4.0,
    ));
    for (lut, col) in curves {
        let pts: Vec<Pos2> = (0..256).map(|i| at(i, lut[i])).collect();
        p.add(Shape::line(pts, Stroke::new(2.0, *col)));
    }
    p.rect_stroke(
        rect,
        6.0,
        v.widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
}

/// A preview bar of a two-color gradient (linear, or radial from the
/// middle).
pub fn gradient_bar(ui: &mut egui::Ui, a: Rgb, b: Rgb, radial: bool, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    let n = 64;
    for i in 0..n {
        let t0 = i as f32 / n as f32;
        let t1 = (i + 1) as f32 / n as f32;
        let t = (t0 + t1) / 2.0;
        let k = if radial { (2.0 * t - 1.0).abs() } else { t };
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
        let c = Color32::from_rgb(mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2]));
        let r = Rect::from_min_max(
            pos2(rect.left() + rect.width() * t0, rect.top()),
            pos2(rect.left() + rect.width() * t1 + 0.5, rect.bottom()),
        );
        p.rect_filled(r, 0.0, c);
    }
    p.rect_stroke(
        rect,
        4.0,
        ui.visuals().widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
}

/// A tiny diagram of an N×M filter window.
pub fn window_grid(ui: &mut egui::Ui, w: usize, h: usize) {
    let cell = (64.0 / w.max(h) as f32).clamp(3.0, 12.0);
    let (rect, _) = ui.allocate_exact_size(vec2(cell * w as f32, cell * h as f32), Sense::hover());
    let p = ui.painter();
    let v = ui.visuals();
    for y in 0..h {
        for x in 0..w {
            let r = Rect::from_min_size(
                rect.min + vec2(x as f32 * cell, y as f32 * cell),
                Vec2::splat(cell),
            )
            .shrink(0.5);
            let center = x == w / 2 && y == h / 2;
            p.rect_filled(
                r,
                1.0,
                if center {
                    v.hyperlink_color
                } else {
                    v.widgets.inactive.bg_fill
                },
            );
        }
    }
}

/// A dial showing an angle (degrees, counter-clockwise).
pub fn angle_dial(ui: &mut egui::Ui, degrees: f64, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let v = ui.visuals();
    let c = rect.center();
    let r = size / 2.0 - 2.0;
    p.circle_filled(c, r, v.extreme_bg_color);
    p.circle_stroke(c, r, v.widgets.noninteractive.bg_stroke);
    p.line_segment([c, c + vec2(r, 0.0)], Stroke::new(1.0, v.weak_text_color()));
    let a = (degrees as f32).to_radians();
    p.line_segment(
        [c, c + vec2(a.cos(), -a.sin()) * r],
        Stroke::new(2.5, v.hyperlink_color),
    );
    p.circle_filled(c, 3.0, v.hyperlink_color);
}

/// Content that may be taller than the window: it scrolls (with a visible
/// bar) instead of being cut off at the bottom.
pub fn tall<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) {
    tall_leaving(ui, 140.0, add)
}

/// [`tall`] for a window with little around its content (the About box):
/// `margin` points of the window's height stay free for the frame.
pub fn tall_leaving<R>(ui: &mut egui::Ui, margin: f32, add: impl FnOnce(&mut egui::Ui) -> R) {
    let h = (ui.ctx().content_rect().height() - margin).max(160.0);
    egui::ScrollArea::vertical()
        .max_height(h)
        .auto_shrink([true, true])
        .scroll_source(
            egui::containers::scroll_area::ScrollSource::SCROLL_BAR
                | egui::containers::scroll_area::ScrollSource::MOUSE_WHEEL,
        )
        .show(ui, add);
}

#[cfg(test)]
mod picker_tests {
    use super::*;

    /// UX-79: the picker's color conversions round-trip.
    #[test]
    fn hsv_round_trips() {
        for c in [
            [0, 166, 166],
            [255, 0, 0],
            [112, 66, 20],
            [0, 0, 0],
            [255, 255, 255],
            [10, 200, 90],
        ] {
            assert_eq!(from_hsv(to_hsv(c)), c, "{c:?}");
        }
        assert_eq!(to_hsv([255, 0, 0]), [0.0, 1.0, 1.0]);
    }
}

#[cfg(test)]
mod legibility_tests {
    use super::*;

    /// UX-80: secondary text reads at 4.5:1 in both themes.
    #[test]
    fn text_is_legible_in_both_themes() {
        let ctx = egui::Context::default();
        legible_text(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let v = ctx.style_of(theme).visuals.clone();
            for bg in [v.panel_fill, v.window_fill] {
                let weak = contrast(v.weak_text_color(), bg);
                let body = contrast(v.widgets.noninteractive.fg_stroke.color, bg);
                assert!(weak >= 4.5, "{theme:?}: secondary text {weak:.1}:1");
                assert!(body >= 7.0, "{theme:?}: body text {body:.1}:1");
            }
        }
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        // UX-116: the placeholder is dimmer than secondary text, and seen.
        for (theme, dark) in [(egui::Theme::Dark, true), (egui::Theme::Light, false)] {
            let ctx = egui::Context::default();
            legible_text(&ctx);
            let v = ctx.style_of(theme).visuals.clone();
            let bg = v.panel_fill;
            let (ph, weak) = (placeholder_color(&v), v.weak_text_color());
            assert_eq!(v.dark_mode, dark);
            assert!(
                contrast(ph, bg) < contrast(weak, bg),
                "dimmer than weak ({theme:?})"
            );
            assert!(
                contrast(ph, bg) >= 2.8,
                "still seen ({theme:?}): {}",
                contrast(ph, bg)
            );
        }
    }

    /// UX-116: the hint is painted in the placeholder color (egui
    /// used to repaint it in the secondary-text color).
    #[test]
    fn the_hint_is_painted_dim() {
        fn colors(shape: &egui::Shape, hint: &str, out: &mut Vec<Color32>) {
            match shape {
                egui::Shape::Vec(v) => v.iter().for_each(|s| colors(s, hint, out)),
                egui::Shape::Text(t) if t.galley.text() == hint => {
                    out.extend(t.galley.job.sections.iter().map(|s| s.format.color));
                }
                _ => {}
            }
        }
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let ctx = egui::Context::default();
            legible_text(&ctx);
            ctx.set_theme(theme);
            let mut want = Color32::TRANSPARENT;
            let mut found = Vec::new();
            for _ in 0..2 {
                let out = ctx.run_ui(Default::default(), |ui| {
                    want = placeholder_color(ui.visuals());
                    let mut s = String::new();
                    with_placeholder(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut s).hint_text("Ask me"))
                    });
                });
                found.clear();
                for c in &out.shapes {
                    colors(&c.shape, "Ask me", &mut found);
                }
            }
            assert!(!found.is_empty(), "{theme:?}: the hint is painted");
            assert!(
                found.iter().all(|c| *c == want),
                "{theme:?}: {found:?} not {want:?}"
            );
        }
    }
}

#[cfg(test)]
mod small_text_tests {
    use super::*;

    #[test]
    fn small_text_is_readable() {
        // UX-277.
        let ctx = egui::Context::default();
        apply_style(&ctx);
        let small = ctx.global_style().text_styles[&egui::TextStyle::Small].size;
        let body = ctx.global_style().text_styles[&egui::TextStyle::Body].size;
        assert_eq!(small, SMALL_TEXT);
        assert!(small >= 0.85 * body, "small {small} against body {body}");
    }

    #[test]
    fn the_prompt_is_larger_than_the_text_around_it() {
        // UX-431.
        let ctx = egui::Context::default();
        apply_style(&ctx);
        let body = ctx.global_style().text_styles[&egui::TextStyle::Body].size;
        assert!(PROMPT_TEXT >= 1.15 * body, "{PROMPT_TEXT} against {body}");
    }
}

/// UX-310: a dialog in a narrow window is at most the window's width less a
/// margin (its rows wrap), not the width of its widest row.
pub fn fit_narrow(ui: &mut egui::Ui, ctx: &egui::Context) {
    // Never wider than the dialog would be anyway (a wide window keeps its
    // look): only a narrow window shortens it.
    let narrow = (ctx.content_rect().width() - 40.0).max(240.0);
    ui.set_max_width(ui.available_width().min(narrow));
}
