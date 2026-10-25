//! Controls for operations whose parameters are lists (UX-53): people
//! choose and drag; agents keep sending the lists.

use eframe::egui::{self, Color32, Sense, Vec2};
use serde_json::{Map, Value, json};

use super::widgets;
use crate::core::Rgb;
use crate::i18n::{n_, tr, tr_args};

/// Selective color's color ranges, in the engine's order.
pub const RANGES: [&str; 9] = [
    n_("Reds"),
    n_("Yellows"),
    n_("Greens"),
    n_("Cyans"),
    n_("Blues"),
    n_("Magentas"),
    n_("Whites"),
    n_("Neutrals"),
    n_("Blacks"),
];
const INKS: [&str; 4] = [n_("Cyan"), n_("Magenta"), n_("Yellow"), n_("Black")];

fn rows(p: &Map<String, Value>, key: &str) -> Vec<Vec<f64>> {
    p.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|r| r.as_array()?.iter().map(Value::as_f64).collect())
                .collect()
        })
        .unwrap_or_default()
}

/// The inks of `range` in a selective color list (zeros when absent).
pub fn inks(ranges: &[Vec<f64>], range: usize) -> [f64; 4] {
    ranges
        .iter()
        .rfind(|r| r.len() == 5 && r[0].round() as usize == range)
        .map(|r| [r[1], r[2], r[3], r[4]])
        .unwrap_or_default()
}

/// `ranges` with `range` set to `inks`: one row per range that changes
/// something, in range order.
pub fn with_inks(ranges: &[Vec<f64>], range: usize, inks: [f64; 4]) -> Vec<Vec<f64>> {
    (0..RANGES.len())
        .filter_map(|k| {
            let v = if k == range {
                inks
            } else {
                self::inks(ranges, k)
            };
            v.iter()
                .any(|&x| x != 0.0)
                .then(|| vec![k as f64, v[0], v[1], v[2], v[3]])
        })
        .collect()
}

/// Selective color: a Colors menu and four ink sliders for the chosen
/// color, as in Photoshop.
pub fn selective_color(ui: &mut egui::Ui, p: &mut Map<String, Value>) {
    let id = egui::Id::new("selective_color_range");
    let mut range = ui.data_mut(|d| *d.get_temp_mut_or(id, 0usize));
    let ranges = rows(p, "ranges");
    let mut v = inks(&ranges, range);
    let mut changed = false;
    egui::Grid::new("selective_color")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr("Colors"));
            egui::ComboBox::from_id_salt("selective_color_colors")
                .selected_text(tr(RANGES[range]))
                .show_ui(ui, |ui| {
                    for (k, name) in RANGES.iter().enumerate() {
                        ui.selectable_value(&mut range, k, tr(name));
                    }
                });
            ui.end_row();
            if range != ui.data(|d| d.get_temp(id).unwrap_or(0usize)) {
                ui.data_mut(|d| d.insert_temp(id, range));
                v = inks(&ranges, range);
            }
            for (ink, name) in v.iter_mut().zip(INKS) {
                // UX-132: each ink's slider is named by its label.
                let l = ui.label(tr(name));
                changed |= ui
                    .add(
                        egui::Slider::new(ink, -100.0..=100.0)
                            .suffix("%")
                            .fixed_decimals(0),
                    )
                    .labelled_by(l.id)
                    .changed();
                ui.end_row();
            }
        });
    if changed || !p.contains_key("ranges") {
        p.insert("ranges".into(), json!(with_inks(&ranges, range, v)));
    }
}

/// The color stops of a gradient map, black to white when none.
pub fn stops(p: &Map<String, Value>) -> Vec<(f64, Rgb)> {
    let s: Vec<(f64, Rgb)> = rows(p, "stops")
        .iter()
        .filter(|r| r.len() == 4)
        .map(|r| {
            (
                r[0].clamp(0.0, 100.0),
                [1, 2, 3].map(|i| r[i].round().clamp(0.0, 255.0) as u8),
            )
        })
        .collect();
    if s.is_empty() {
        vec![(0.0, [0; 3]), (100.0, [255; 3])]
    } else {
        s
    }
}

/// The gradient's color at `t` (0..100), as the engine draws it.
pub fn color_at(stops: &[(f64, Rgb)], t: f64) -> Rgb {
    let mut st = stops.to_vec();
    st.sort_by(|a, b| a.0.total_cmp(&b.0));
    match st.iter().position(|s| s.0 >= t) {
        Some(0) => st[0].1,
        None => st[st.len() - 1].1,
        Some(k) => {
            let (a, b) = (st[k - 1], st[k]);
            let f = if b.0 > a.0 {
                (t - a.0) / (b.0 - a.0)
            } else {
                0.0
            };
            std::array::from_fn(|c| {
                (a.1[c] as f64 + (b.1[c] as f64 - a.1[c] as f64) * f).round() as u8
            })
        }
    }
}

/// Gradient map: the gradient as a bar, then a row per stop.
pub fn gradient_map(ui: &mut egui::Ui, p: &mut Map<String, Value>) {
    let mut st = stops(p);
    let reverse = p.get("reverse").and_then(Value::as_bool).unwrap_or(false);
    let width = ui.available_width().min(300.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
    // One quad per step, colored at its ends: smooth, with no seams.
    let mut mesh = egui::Mesh::default();
    let n = 64;
    for i in 0..=n {
        let t = i as f64 / n as f64 * 100.0;
        let c = color_at(&st, if reverse { 100.0 - t } else { t });
        let c = Color32::from_rgb(c[0], c[1], c[2]);
        let x = rect.left() + rect.width() * i as f32 / n as f32;
        mesh.colored_vertex(egui::pos2(x, rect.top()), c);
        mesh.colored_vertex(egui::pos2(x, rect.bottom()), c);
        if i > 0 {
            let k = 2 * i as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    ui.painter().add(mesh);
    ui.add_space(6.0);
    let mut changed = !p.contains_key("stops");
    let mut remove = None;
    egui::Grid::new("gradient_stops")
        .num_columns(3)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            let many = st.len() > 2;
            for (k, (pos, c)) in st.iter_mut().enumerate() {
                changed |= widgets::swatch(ui, c, 22.0, false).changed();
                // UX-132: named by its place in the list.
                let r = ui.add(
                    egui::Slider::new(pos, 0.0..=100.0)
                        .suffix("%")
                        .fixed_decimals(0),
                );
                let at = *pos;
                r.widget_info(|| {
                    egui::WidgetInfo::slider(
                        true,
                        at,
                        tr_args("Color {n} position", &[("n", &(k + 1))]),
                    )
                });
                changed |= r.changed();
                let x = ui.add_enabled(many, egui::Button::new(egui_phosphor::regular::X));
                if widgets::named(x, tr("Remove this color"))
                    .on_hover_text(tr("Remove this color"))
                    .clicked()
                {
                    remove = Some(k);
                }
                ui.end_row();
            }
        });
    if let Some(k) = remove {
        st.remove(k);
        changed = true;
    }
    if ui.button(tr("Add color")).clicked() {
        // Midway along the widest gap, in the gradient's color there.
        let mut pos: Vec<f64> = st.iter().map(|s| s.0).collect();
        pos.sort_by(f64::total_cmp);
        let (a, b) = pos
            .windows(2)
            .map(|w| (w[0], w[1]))
            .max_by(|x, y| (x.1 - x.0).total_cmp(&(y.1 - y.0)))
            .unwrap_or((0.0, 100.0));
        let t = (a + b) / 2.0;
        st.push((t, color_at(&st, t)));
        changed = true;
    }
    if changed {
        let list: Vec<Value> = st
            .iter()
            .map(|(t, c)| json!([t.round(), c[0], c[1], c[2]]))
            .collect();
        p.insert("stops".into(), Value::Array(list));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_color_keeps_its_own_inks() {
        let r = with_inks(&[], 4, [10.0, 0.0, -20.0, 0.0]);
        assert_eq!(r, vec![vec![4.0, 10.0, 0.0, -20.0, 0.0]]);
        let r = with_inks(&r, 0, [0.0, 30.0, 0.0, 5.0]);
        assert_eq!(inks(&r, 4), [10.0, 0.0, -20.0, 0.0], "blues kept");
        assert_eq!(inks(&r, 0), [0.0, 30.0, 0.0, 5.0]);
        assert_eq!(r[0][0], 0.0, "in range order");
        // Back to zero: the row goes.
        let r = with_inks(&r, 4, [0.0; 4]);
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn the_gradient_starts_black_to_white_and_adds_between() {
        let p = Map::new();
        let s = stops(&p);
        assert_eq!(s, vec![(0.0, [0; 3]), (100.0, [255; 3])]);
        assert_eq!(color_at(&s, 50.0), [128; 3]);
        let s = vec![(100.0, [255, 0, 0]), (0.0, [0, 0, 255])];
        assert_eq!(color_at(&s, 0.0), [0, 0, 255], "unsorted stops sort");
    }
}
