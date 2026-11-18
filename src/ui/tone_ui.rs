//! Tone editors for the Operation panel: the curves editor and the levels
//! histogram, both drawn over the image's histogram.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

use crate::core::Image;
use crate::ops::develop::tone::Monotone;

/// Counts per value for red, green, blue and luminance (Rec. 709).
pub type Histogram = [[u32; 256]; 4];

pub fn histogram(img: &Image) -> Histogram {
    let mut h = [[0u32; 256]; 4];
    // A million samples describe any picture's histogram.
    let step = (img.px.len() / 1_000_000).max(1);
    for p in img.px.iter().step_by(step) {
        h[0][p[0] as usize] += 1;
        h[1][p[1] as usize] += 1;
        h[2][p[2] as usize] += 1;
        let y = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32 + 0.5) as usize;
        h[3][y.min(255)] += 1;
    }
    h
}

/// UX-307: the overlay that marks the clipped highlights (red) and shadows
/// (blue) of `img`: a pixel whose luminance is 253 or more, or 2 or less,
/// as the clipped shares count them. Reduced to at most `max_side` pixels
/// a side, a block marked if any pixel in it is (so a lone one still
/// shows). Returns (width, height, RGBA pixels).
pub fn clipping_overlay(img: &Image, max_side: usize) -> (usize, usize, Vec<[u8; 4]>) {
    let block = img.w.max(img.h).div_ceil(max_side.max(1)).max(1);
    let (w, h) = (img.w.div_ceil(block), img.h.div_ceil(block));
    let mut out = vec![[0u8; 4]; w * h];
    for y in 0..img.h {
        for x in 0..img.w {
            let p = img.px[y * img.w + x];
            let l =
                (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32 + 0.5) as u32;
            let o = &mut out[(y / block) * w + x / block];
            if l >= 253 {
                *o = [255, 40, 40, 210];
            } else if l <= 2 && o[3] == 0 {
                *o = [60, 90, 255, 210];
            }
        }
    }
    (w, h, out)
}

/// The operations whose panels show the picture's histogram (UX-305).
pub const HISTOGRAM_PANELS: &[&str] = &[
    "light",
    "white_balance",
    "vibrance",
    "hue_saturation",
    "auto_enhance",
    "look",
    "color_mixer",
    "color_balance",
    "clarity",
];

/// The share of pixels at the very ends of the luminance histogram, in
/// percent: (shadows at 0..=2, highlights at 253..=255).
pub fn clipped(h: &Histogram) -> (f32, f32) {
    let total: u64 = h[3].iter().map(|&c| c as u64).sum();
    if total == 0 {
        return (0.0, 0.0);
    }
    let sum = |r: std::ops::RangeInclusive<usize>| h[3][r].iter().map(|&c| c as u64).sum::<u64>();
    (
        sum(0..=2) as f32 * 100.0 / total as f32,
        sum(253..=255) as f32 * 100.0 / total as f32,
    )
}

/// UX-305: the small luminance histogram of the picture as it looks now,
/// for the tone and color panels, with the share of clipped shadows and
/// highlights under it.
pub fn panel_histogram(ui: &mut egui::Ui, h: &Histogram) {
    let w = ui.available_width().min(320.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
    let weak = ui.visuals().weak_text_color();
    let p = ui.painter_at(r);
    p.rect_filled(r, 2.0, ui.visuals().extreme_bg_color);
    draw_histogram(&p, r, Some(h), "luminance", weak.gamma_multiply(0.6));
    let (lo, hi) = clipped(h);
    let warn = ui.visuals().warn_fg_color;
    let colour = |v: f32| if v >= 1.0 { warn } else { weak };
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(crate::i18n::tr_args(
                "Shadows clipped {lo}%",
                &[("lo", &format!("{lo:.1}"))],
            ))
            .small()
            .color(colour(lo)),
        );
        ui.label(
            egui::RichText::new(crate::i18n::tr_args(
                "Highlights clipped {hi}%",
                &[("hi", &format!("{hi:.1}"))],
            ))
            .small()
            .color(colour(hi)),
        );
    });
}

/// Which histogram row a channel name shows.
fn row(channel: &str) -> usize {
    match channel {
        "red" => 0,
        "green" => 1,
        "blue" => 2,
        _ => 3,
    }
}

fn tint(channel: &str) -> Color32 {
    match channel {
        "red" => Color32::from_rgb(230, 80, 70),
        "green" => Color32::from_rgb(90, 200, 100),
        "blue" => Color32::from_rgb(80, 140, 240),
        _ => Color32::from_gray(220),
    }
}

/// Draws the histogram (square-root scaled, so small counts show) in `r`.
fn draw_histogram(p: &egui::Painter, r: Rect, h: Option<&Histogram>, channel: &str, fill: Color32) {
    let Some(h) = h else { return };
    let counts = &h[row(channel)];
    let max = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
    for (v, &c) in counts.iter().enumerate() {
        if c == 0 {
            continue;
        }
        let x0 = r.left() + r.width() * v as f32 / 256.0;
        let x1 = r.left() + r.width() * (v + 1) as f32 / 256.0;
        let top = r.bottom() - r.height() * (c as f32 / max).sqrt();
        p.rect_filled(
            Rect::from_min_max(pos2(x0, top), pos2(x1, r.bottom())),
            0.0,
            fill,
        );
    }
}

fn frame(ui: &mut egui::Ui, size: Vec2, sense: Sense) -> (egui::Response, egui::Painter, Rect) {
    let (resp, painter) = ui.allocate_painter(size, sense);
    let r = resp.rect.shrink(1.0);
    let v = ui.visuals();
    painter.rect_filled(resp.rect, 2.0, v.extreme_bg_color);
    painter.rect_stroke(
        resp.rect,
        2.0,
        Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color),
        egui::StrokeKind::Inside,
    );
    (resp, painter, r)
}

/// The curves editor: `points` are [input, output] on 0..255. Drag a
/// point to move it, click elsewhere to add one, double-click a point or
/// drag it out of the box to remove it. Returns whether they changed.
pub fn curve_editor(
    ui: &mut egui::Ui,
    points: &mut Vec<[f64; 2]>,
    hist: Option<&Histogram>,
    channel: &str,
    smooth: bool,
) -> bool {
    let side = ui.available_width().clamp(180.0, 300.0);
    let (resp, p, r) = frame(ui, vec2(side, side), Sense::click_and_drag());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            true,
            crate::i18n::tr("Curve editor"),
        )
    });
    let to_screen = |v: [f64; 2]| {
        pos2(
            r.left() + r.width() * v[0] as f32 / 255.0,
            r.bottom() - r.height() * v[1] as f32 / 255.0,
        )
    };
    let to_value = |s: Pos2| {
        [
            (((s.x - r.left()) / r.width()) * 255.0)
                .clamp(0.0, 255.0)
                .round() as f64,
            (((r.bottom() - s.y) / r.height()) * 255.0)
                .clamp(0.0, 255.0)
                .round() as f64,
        ]
    };
    let weak = ui.visuals().weak_text_color();
    draw_histogram(&p, r, hist, channel, weak.gamma_multiply(0.35));
    for k in 1..4 {
        let t = k as f32 / 4.0;
        let grid = Stroke::new(1.0, weak.gamma_multiply(0.25));
        p.line_segment(
            [
                pos2(r.left() + r.width() * t, r.top()),
                pos2(r.left() + r.width() * t, r.bottom()),
            ],
            grid,
        );
        p.line_segment(
            [
                pos2(r.left(), r.top() + r.height() * t),
                pos2(r.right(), r.top() + r.height() * t),
            ],
            grid,
        );
    }
    p.line_segment(
        [r.left_bottom(), r.right_top()],
        Stroke::new(1.0, weak.gamma_multiply(0.4)),
    );

    let mut changed = false;
    let drag_id = resp.id.with("dragging");
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id)).flatten();
    let hit = |pts: &[[f64; 2]], s: Pos2| pts.iter().position(|q| to_screen(*q).distance(s) < 8.0);
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.double_clicked() {
            if let Some(k) = hit(points, pos) {
                points.remove(k);
                changed = true;
            }
            dragging = None;
        } else if resp.drag_started() || resp.clicked() {
            dragging = hit(points, pos);
            if dragging.is_none() && points.len() < 32 {
                points.push(to_value(pos));
                dragging = Some(points.len() - 1);
                changed = true;
            }
        } else if resp.dragged()
            && let Some(k) = dragging
            && k < points.len()
        {
            if !resp.rect.expand(24.0).contains(pos) {
                // Dragged out: removed.
                points.remove(k);
                dragging = None;
            } else {
                points[k] = to_value(pos);
            }
            changed = true;
        }
    }
    if resp.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
        dragging = None;
    }
    // Keep the dragged point between its neighbors' inputs.
    if let Some(k) = dragging
        && k < points.len()
    {
        let x = points[k][0];
        let lo = points
            .iter()
            .enumerate()
            .filter(|(j, q)| *j != k && q[0] < x)
            .map(|(_, q)| q[0])
            .fold(-1.0, f64::max);
        let hi = points
            .iter()
            .enumerate()
            .filter(|(j, q)| *j != k && q[0] > x)
            .map(|(_, q)| q[0])
            .fold(256.0, f64::min);
        points[k][0] = x.clamp(lo + 1.0, hi - 1.0).clamp(0.0, 255.0);
    }
    ui.data_mut(|d| d.insert_temp(drag_id, dragging));

    // The curve.
    let mut all: Vec<(f32, f32)> = points
        .iter()
        .map(|q| (q[0] as f32 / 255.0, q[1] as f32 / 255.0))
        .collect();
    if !all.iter().any(|q| q.0 <= 0.0) {
        all.push((0.0, 0.0));
    }
    if !all.iter().any(|q| q.0 >= 1.0) {
        all.push((1.0, 1.0));
    }
    let line: Vec<Pos2> = if smooth {
        let c = Monotone::new(&all);
        (0..=128)
            .map(|i| {
                let x = i as f32 / 128.0;
                to_screen([x as f64 * 255.0, c.eval(x) as f64 * 255.0])
            })
            .collect()
    } else {
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.iter()
            .map(|q| to_screen([q.0 as f64 * 255.0, q.1 as f64 * 255.0]))
            .collect()
    };
    p.add(egui::Shape::line(line, Stroke::new(2.0, tint(channel))));
    for (k, q) in points.iter().enumerate() {
        let s = to_screen(*q);
        let active = dragging == Some(k);
        p.circle(
            s,
            if active { 5.5 } else { 4.5 },
            ui.visuals().extreme_bg_color,
            Stroke::new(2.0, tint(channel)),
        );
    }
    if let Some(h) = resp.hover_pos() {
        let v = to_value(h);
        p.text(
            r.left_top() + vec2(6.0, 4.0),
            egui::Align2::LEFT_TOP,
            format!("{:.0} → {:.0}", v[0], v[1]),
            egui::FontId::monospace(11.0),
            weak,
        );
    }
    resp.on_hover_text(crate::i18n::tr(
        "Drag points; click to add one; double-click or drag out to remove",
    ));
    changed
}

/// Levels' Auto (commands-audit.md, C-4): the darkest and brightest values
/// in `channel` (all three colors for "rgb"), leaving out the share of
/// pixels Auto levels leaves out at each end (#674), as the input black and
/// white points; None for an empty histogram.
pub fn auto_points(hist: &Histogram, channel: &str) -> Option<(i64, i64)> {
    let rows: &[usize] = match channel {
        "red" => &[0],
        "green" => &[1],
        "blue" => &[2],
        "luminosity" => &[3],
        _ => &[0, 1, 2],
    };
    let mut sum = [0u64; 256];
    for (v, s) in sum.iter_mut().enumerate() {
        *s = rows.iter().map(|&r| hist[r][v] as u64).sum();
    }
    let (lo, hi) = crate::ops::tune::clipped_range(&sum, crate::ops::tune::AUTO_LEVELS_CLIP)?;
    let (lo, hi) = (lo as i64, hi as i64);
    // Levels keeps white at least two above black.
    Some((lo.min(253), hi.max(lo.min(253) + 2)))
}

/// The levels histogram with draggable black (◢), gamma and white (◣)
/// markers. Returns whether any of them moved.
pub fn levels_editor(
    ui: &mut egui::Ui,
    hist: Option<&Histogram>,
    channel: &str,
    in_black: &mut i64,
    in_white: &mut i64,
    gamma: &mut f64,
) -> bool {
    let w = ui.available_width().clamp(180.0, 300.0);
    let (resp, p, r) = frame(ui, vec2(w, 110.0), Sense::click_and_drag());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            true,
            crate::i18n::tr("Levels histogram"),
        )
    });
    let plot = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - 14.0));
    draw_histogram(
        &p,
        plot,
        hist,
        channel,
        ui.visuals().weak_text_color().gamma_multiply(0.6),
    );
    let x_of = |v: f64| r.left() + r.width() * v as f32 / 255.0;
    // The gamma marker sits where the midtone lands: between black and
    // white at 0.5^gamma of the way.
    let mid = |b: i64, wv: i64, g: f64| b as f64 + (wv - b) as f64 * 0.5f64.powf(g);
    let markers = [
        (*in_black as f64, Color32::BLACK),
        (mid(*in_black, *in_white, *gamma), Color32::GRAY),
        (*in_white as f64, Color32::WHITE),
    ];
    let y = r.bottom() - 1.0;
    for (v, c) in markers {
        let x = x_of(v);
        let tri = vec![pos2(x, y - 12.0), pos2(x - 6.0, y), pos2(x + 6.0, y)];
        p.add(egui::Shape::convex_polygon(
            tri,
            c,
            Stroke::new(1.0, Color32::from_gray(120)),
        ));
    }
    let id = resp.id.with("marker");
    let mut which: Option<usize> = ui.data(|d| d.get_temp(id)).flatten();
    let mut changed = false;
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.drag_started() || resp.clicked() {
            which = markers
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    (x_of(a.1.0) - pos.x)
                        .abs()
                        .total_cmp(&(x_of(b.1.0) - pos.x).abs())
                })
                .map(|(k, _)| k);
        }
        if let Some(k) = which {
            let v = (((pos.x - r.left()) / r.width()) * 255.0).clamp(0.0, 255.0) as f64;
            match k {
                0 => *in_black = (v as i64).clamp(0, *in_white - 2),
                2 => *in_white = (v as i64).clamp(*in_black + 2, 255),
                _ => {
                    // The midtone marker at t means 0.5^gamma = t.
                    let t = ((v - *in_black as f64) / (*in_white - *in_black).max(1) as f64)
                        .clamp(0.01, 0.99);
                    *gamma = (t.ln() / 0.5f64.ln()).clamp(0.1, 9.99);
                    *gamma = (*gamma * 100.0).round() / 100.0;
                }
            }
            changed = true;
        }
    }
    if resp.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
        which = None;
    }
    ui.data_mut(|d| d.insert_temp(id, which));
    resp.on_hover_text(crate::i18n::tr("Drag the black, midtone and white markers"));
    changed
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_clipping_overlay_marks_highlights_red_and_shadows_blue() {
        let mut img = Image::new(8, 4, [128, 128, 128]);
        img.px[0] = [255, 255, 255];
        img.px[1] = [0, 0, 0];
        img.px[2] = [254, 254, 254];
        let (w, h, o) = clipping_overlay(&img, 100);
        assert_eq!((w, h), (8, 4));
        assert_eq!(o[0], [255, 40, 40, 210], "a clipped highlight is red");
        assert_eq!(o[1], [60, 90, 255, 210], "a clipped shadow is blue");
        assert_eq!(o[2], [255, 40, 40, 210], "near white counts as clipped");
        assert_eq!(o[3], [0, 0, 0, 0], "mid gray is not marked");
        // Reduced: a lone clipped pixel still marks its block, and the
        // highlight wins over a shadow in one block.
        let mut big = Image::new(40, 20, [128, 128, 128]);
        big.px[5 * 40 + 7] = [255, 255, 255];
        big.px[5 * 40 + 6] = [0, 0, 0];
        let (w, h, o) = clipping_overlay(&big, 10);
        assert_eq!((w, h), (10, 5));
        assert_eq!(o[w + 1], [255, 40, 40, 210]);
        assert!(o.iter().filter(|p| p[3] != 0).count() == 1);
    }

    #[test]
    fn clipped_shares_count_the_ends_of_the_luminance_histogram() {
        let mut img = Image::new(10, 10, [128, 128, 128]);
        for p in img.px.iter_mut().take(5) {
            *p = [255, 255, 255];
        }
        for p in img.px.iter_mut().skip(5).take(10) {
            *p = [0, 0, 0];
        }
        let (lo, hi) = clipped(&histogram(&img));
        assert!(
            (lo - 10.0).abs() < 0.01 && (hi - 5.0).abs() < 0.01,
            "{lo} {hi}"
        );
        assert_eq!(clipped(&[[0; 256]; 4]), (0.0, 0.0));
    }

    use super::*;

    #[test]
    fn auto_levels_points_are_the_extremes() {
        let mut img = Image::new(3, 1, [40, 50, 60]);
        img.set(1, 0, [200, 10, 220]);
        let h = histogram(&img);
        assert_eq!(auto_points(&h, "rgb"), Some((10, 220)));
        assert_eq!(auto_points(&h, "red"), Some((40, 200)));
        assert_eq!(auto_points(&[[0; 256]; 4], "rgb"), None);
        // #674: one black and one white pixel among 10,000 are left out.
        let mut wide = [[0u32; 256]; 4];
        for r in 0..3 {
            wide[r][0] = 1;
            wide[r][255] = 1;
            wide[r][60] = 4999;
            wide[r][190] = 4999;
        }
        assert_eq!(auto_points(&wide, "rgb"), Some((60, 190)));
    }

    #[test]
    fn histogram_counts_every_pixel_of_a_small_image() {
        let mut img = Image::new(10, 10, [0, 128, 255]);
        img.set(0, 0, [255, 255, 255]);
        let h = histogram(&img);
        assert_eq!((h[0][0], h[0][255], h[1][128], h[2][255]), (99, 1, 99, 100));
        assert_eq!(h[3].iter().sum::<u32>(), 100);
    }
}
