//! Operations edited by dragging on the picture: Warp (each drag moves the
//! grid node nearest to where it starts) and Rubber (a drag from the
//! grabbed point to where it goes); Lens blur's focus is where a click (or
//! a drag) ends.

use eframe::egui::{Pos2, pos2};
use serde_json::{Map, Value, json};

use crate::core::Rect;

/// Is `op` edited on the picture?
pub fn on_canvas(op: &str) -> bool {
    matches!(
        op,
        "warp" | "rubber" | "lens_blur" | "liquify" | "picture_hose"
    )
}

/// UX-209: does `op` take the path a drag traces (not just its ends)?
pub fn takes_path(op: &str) -> bool {
    op == "picture_hose"
}

/// UX-209: records the path of one drag (or a click) as the next stroke.
pub fn apply_path(op: &str, p: &mut Map<String, Value>, points: &[Pos2]) {
    if !takes_path(op) {
        return;
    }
    let mut strokes = p
        .get("strokes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let next = strokes
        .iter()
        .filter_map(|s| s.get(2).and_then(Value::as_f64))
        .fold(0.0, f64::max)
        + 1.0;
    for q in points {
        if strokes.len() >= 8192 {
            break;
        }
        strokes.push(json!([q.x.round(), q.y.round(), next]));
    }
    p.insert("strokes".into(), Value::Array(strokes));
}

fn int(p: &Map<String, Value>, k: &str, default: i64) -> i64 {
    p.get(k).and_then(Value::as_i64).unwrap_or(default)
}

/// The arrows to draw and, for Warp, the grid's inner nodes, for the
/// region `roi` the operation works in.
pub fn overlay(op: &str, p: &Map<String, Value>, roi: Rect) -> (Vec<(Pos2, Pos2)>, Vec<Pos2>) {
    match op {
        // UX-182, UX-204: Liquify's pushes and strokes, as arrows (a click
        // of Pucker, Bloat or Twirl as a dot).
        "liquify" => {
            let nums = |m: &Value| -> Vec<f32> {
                m.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_f64().map(|x| x as f32))
                    .collect()
            };
            let list = |k: &str| {
                p.get(k)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            };
            let mut arrows: Vec<(Pos2, Pos2)> = list("pushes")
                .iter()
                .map(nums)
                .filter(|v| v.len() == 4)
                .map(|v| (pos2(v[0], v[1]), pos2(v[0] + v[2], v[1] + v[3])))
                .collect();
            let mut dots = Vec::new();
            for v in list("strokes").iter().map(nums).filter(|v| v.len() == 5) {
                let (a, b) = (pos2(v[1], v[2]), pos2(v[1] + v[3], v[2] + v[4]));
                if a.distance(b) < 1.0 {
                    dots.push(a);
                } else {
                    arrows.push((a, b));
                }
            }
            (arrows, dots)
        }
        "warp" => {
            let arrows = p
                .get("moves")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|m| {
                    let v: Vec<f32> = m
                        .as_array()?
                        .iter()
                        .filter_map(|x| x.as_f64().map(|x| x as f32))
                        .collect();
                    (v.len() == 4).then(|| (pos2(v[0], v[1]), pos2(v[0] + v[2], v[1] + v[3])))
                })
                .collect();
            let (gx, gy) = (int(p, "grid_x", 3).max(1), int(p, "grid_y", 3).max(1));
            let mut nodes = Vec::new();
            for j in 1..=gy {
                for i in 1..=gx {
                    nodes.push(pos2(
                        roi.x as f32 + roi.w as f32 * i as f32 / (gx + 1) as f32,
                        roi.y as f32 + roi.h as f32 * j as f32 / (gy + 1) as f32,
                    ));
                }
            }
            (arrows, nodes)
        }
        "rubber" => {
            let (fx, fy, tx, ty) = (
                int(p, "from_x", 0),
                int(p, "from_y", 0),
                int(p, "to_x", 0),
                int(p, "to_y", 0),
            );
            let arrows = if (fx, fy) == (tx, ty) {
                Vec::new()
            } else {
                vec![(pos2(fx as f32, fy as f32), pos2(tx as f32, ty as f32))]
            };
            (arrows, Vec::new())
        }
        "lens_blur" => {
            let focus = p
                .get("focus")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_array)
                .and_then(|v| {
                    Some(pos2(
                        v.first()?.as_f64()? as f32,
                        v.get(1)?.as_f64()? as f32,
                    ))
                });
            (Vec::new(), focus.into_iter().collect())
        }
        _ => (Vec::new(), Vec::new()),
    }
}

/// Records a drag from `a` to `b` (image coordinates) in the parameters.
pub fn apply_drag(op: &str, p: &mut Map<String, Value>, a: Pos2, b: Pos2) {
    // UX-204: Liquify's tool for this drag (a click pushes nothing, but
    // puckers, bloats, twirls, reconstructs or freezes where it is).
    let tool = crate::ops::develop::geometry::LiquifyTool::ALL
        .into_iter()
        .position(|t| p.get("tool").and_then(Value::as_str) == Some(t.name()))
        .unwrap_or(0);
    // Warp and Rubber move something: a click moves nothing.
    if a.distance(b) < 1.0 && (matches!(op, "warp" | "rubber") || (op == "liquify" && tool == 0)) {
        return;
    }
    match op {
        "liquify" => {
            let mut strokes = p
                .get("strokes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if strokes.len() < 512 {
                strokes.push(json!([
                    tool,
                    a.x.round(),
                    a.y.round(),
                    (b.x - a.x).round(),
                    (b.y - a.y).round()
                ]));
            }
            p.insert("strokes".into(), Value::Array(strokes));
        }
        "warp" => {
            let mut moves = p
                .get("moves")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if moves.len() < 256 {
                moves.push(json!([
                    a.x.round(),
                    a.y.round(),
                    (b.x - a.x).round(),
                    (b.y - a.y).round()
                ]));
            }
            p.insert("moves".into(), Value::Array(moves));
        }
        "rubber" => {
            for (k, v) in [
                ("from_x", a.x),
                ("from_y", a.y),
                ("to_x", b.x),
                ("to_y", b.y),
            ] {
                p.insert(k.into(), json!(v.round().max(0.0) as i64));
            }
        }
        "lens_blur" => {
            p.insert(
                "focus".into(),
                json!([[b.x.round().max(0.0), b.y.round().max(0.0)]]),
            );
        }
        _ => {}
    }
}

/// Takes back the last drag (Warp); for Rubber, starts over.
pub fn undo_drag(op: &str, p: &mut Map<String, Value>) {
    match op {
        "warp" => {
            if let Some(Value::Array(m)) = p.get_mut("moves") {
                m.pop();
            }
        }
        "picture_hose" => {
            // The last stroke, all of its points.
            if let Some(Value::Array(m)) = p.get_mut("strokes") {
                let last = m.last().and_then(|s| s.get(2)).and_then(Value::as_f64);
                m.retain(|s| s.get(2).and_then(Value::as_f64) != last);
            }
        }
        "liquify" => {
            // The last stroke, else the last of the older pushes.
            match p.get_mut("strokes") {
                Some(Value::Array(m)) if !m.is_empty() => {
                    m.pop();
                }
                _ => {
                    if let Some(Value::Array(m)) = p.get_mut("pushes") {
                        m.pop();
                    }
                }
            }
        }
        "rubber" => {
            for k in ["from_x", "from_y", "to_x", "to_y"] {
                p.insert(k.into(), json!(0));
            }
        }
        "lens_blur" => {
            p.insert("focus".into(), json!([]));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warp_drags_become_moves_and_arrows() {
        let mut p = Map::new();
        apply_drag("warp", &mut p, pos2(10.0, 20.0), pos2(15.0, 18.0));
        apply_drag("warp", &mut p, pos2(50.0, 50.0), pos2(40.0, 60.0));
        assert_eq!(
            p["moves"],
            json!([[10.0, 20.0, 5.0, -2.0], [50.0, 50.0, -10.0, 10.0]])
        );
        let roi = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 80,
        };
        let (arrows, nodes) = overlay("warp", &p, roi);
        assert_eq!(arrows[0], (pos2(10.0, 20.0), pos2(15.0, 18.0)));
        assert_eq!(nodes.len(), 9, "3 x 3 inner nodes");
        assert_eq!(nodes[0], pos2(25.0, 20.0));
        undo_drag("warp", &mut p);
        assert_eq!(p["moves"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_rubber_drag_sets_both_points() {
        let mut p = Map::new();
        apply_drag("rubber", &mut p, pos2(30.2, 40.0), pos2(60.0, 45.7));
        assert_eq!(
            (p["from_x"].clone(), p["to_y"].clone()),
            (json!(30), json!(46))
        );
        assert_eq!(
            overlay(
                "rubber",
                &p,
                Rect {
                    x: 0,
                    y: 0,
                    w: 1,
                    h: 1
                }
            )
            .0
            .len(),
            1
        );
        assert!(on_canvas("warp") && !on_canvas("invert"));
        let mut w = Map::new();
        apply_drag("warp", &mut w, pos2(5.0, 5.0), pos2(5.2, 5.0));
        assert!(w.is_empty(), "a click is not a warp");
        let mut p = Map::new();
        apply_drag("lens_blur", &mut p, pos2(3.0, 4.0), pos2(20.4, 30.6));
        assert_eq!(p["focus"], json!([[20.0, 31.0]]));
        let roi = Rect {
            x: 0,
            y: 0,
            w: 50,
            h: 50,
        };
        assert_eq!(overlay("lens_blur", &p, roi).1, vec![pos2(20.0, 31.0)]);
        undo_drag("lens_blur", &mut p);
        assert!(overlay("lens_blur", &p, roi).1.is_empty());
    }
}
