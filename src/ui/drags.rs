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
        "warp"
            | "rubber"
            | "lens_blur"
            | "liquify"
            | "picture_hose"
            | "heal"
            | "red_eye"
            | "control_points"
            | "path_blur"
            | "perspective"
    )
}

/// UX-425: Perspective's frame as it opens on a picture `w` × `h`: a tenth
/// in from each side, its corners clockwise from the top left, for the
/// person to drag onto the corners of what should be flat.
pub fn starting_corners(w: usize, h: usize) -> Value {
    let (w, h) = (w as f64, h as f64);
    let (l, t, r, b) = (
        (w * 0.1).round(),
        (h * 0.1).round(),
        (w * 0.9).round(),
        (h * 0.9).round(),
    );
    json!([[l, t], [r, t], [r, b], [l, b]])
}

/// Perspective's corners in the parameters.
fn corners(p: &Map<String, Value>) -> Vec<Pos2> {
    p.get("corners")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let v = c.as_array()?;
            Some(pos2(
                v.first()?.as_f64()? as f32,
                v.get(1)?.as_f64()? as f32,
            ))
        })
        .collect()
}

/// UX-425: the closed outline drawn on the picture (Perspective's frame).
pub fn outline(op: &str, p: &Map<String, Value>) -> Vec<Pos2> {
    match op {
        "perspective" => corners(p),
        _ => Vec::new(),
    }
}

/// UX-209: does `op` take the path a drag traces (not just its ends)?
pub fn takes_path(op: &str) -> bool {
    matches!(
        op,
        "picture_hose" | "heal" | "red_eye" | "control_points" | "path_blur"
    )
}

/// The most spots Heal spots takes (the operation's own limit).
const MAX_SPOTS: usize = 200;

/// UX-330: lays spots of radius `radius` along a drag's path (or at a
/// click), no two closer than the radius, up to the limit. Returns how many
/// were added (for Undo last).
fn add_spots(p: &mut Map<String, Value>, points: &[Pos2], radius: f64) -> usize {
    let mut spots = p
        .get("spots")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let before = spots.len();
    let mut last: Option<Pos2> = None;
    for q in points {
        if spots.len() >= MAX_SPOTS {
            break;
        }
        if last.is_some_and(|l| l.distance(*q) < radius as f32) {
            continue;
        }
        last = Some(*q);
        spots.push(json!([q.x.round(), q.y.round(), radius]));
    }
    let added = spots.len() - before;
    p.insert("spots".into(), Value::Array(spots));
    added
}

/// UX-330: takes back the last paint stroke of Heal spots (`groups` holds
/// how many spots each stroke added); when the list was changed by other
/// means (an agent), the last spot.
pub fn undo_heal(p: &mut Map<String, Value>, groups: &mut Vec<usize>) {
    let Some(Value::Array(spots)) = p.get_mut("spots") else {
        groups.clear();
        return;
    };
    let n = if groups.iter().sum::<usize>() == spots.len() {
        groups.pop().unwrap_or(0)
    } else {
        groups.clear();
        1
    };
    spots.truncate(spots.len().saturating_sub(n));
    // The control points' own settings go with their points.
    let kept = spots.len();
    if let Some(Value::Array(a)) = p.get_mut("adjustments") {
        a.truncate(kept);
    }
}

/// The control points' own settings as the step's sliders have them:
/// `[brightness, contrast, color richness, structure]`.
fn shared_adjustment(p: &Map<String, Value>) -> Value {
    json!([
        int(p, "brightness", 0),
        int(p, "contrast", 0),
        int(p, "saturation", 0),
        int(p, "structure", 0)
    ])
}

/// UX-363: a control point's own settings are listed in the order of the
/// points; when an agent gave points without them, the points get the
/// sliders' settings, so the two lists stay in step.
pub fn keep_adjustments_in_step(p: &mut Map<String, Value>) {
    let n = p.get("spots").and_then(Value::as_array).map_or(0, Vec::len);
    let own = shared_adjustment(p);
    let mut a = p
        .get("adjustments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    a.truncate(n);
    while a.len() < n {
        a.push(own.clone());
    }
    p.insert("adjustments".into(), Value::Array(a));
}

/// UX-209: records the path of one drag (or a click) as the next stroke.
/// For Heal spots (UX-330) the path becomes spots of radius `radius`;
/// returns how many spots that added.
pub fn apply_path(op: &str, p: &mut Map<String, Value>, points: &[Pos2], radius: f64) -> usize {
    if op == "control_points" {
        // A point is a click, not a path: the first place of the drag. It
        // takes the settings the sliders have now, as its own.
        keep_adjustments_in_step(p);
        let added = add_spots(p, &points[..points.len().min(1)], radius);
        if added > 0 {
            let own = shared_adjustment(p);
            if let Some(Value::Array(a)) = p.get_mut("adjustments") {
                a.push(own);
            }
        }
        return added;
    }
    if matches!(op, "heal" | "red_eye") {
        return add_spots(p, points, radius);
    }
    if !takes_path(op) {
        return 0;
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
    0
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
        // UX-370: the paths, as arrows from point to point.
        "path_blur" => {
            let pts: Vec<(f32, f32, f64)> = p
                .get("strokes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|s| {
                    let v = s.as_array()?;
                    Some((
                        v.first()?.as_f64()? as f32,
                        v.get(1)?.as_f64()? as f32,
                        v.get(2)?.as_f64()?,
                    ))
                })
                .collect();
            let arrows = pts
                .windows(2)
                .filter(|w| w[0].2 == w[1].2)
                .map(|w| (pos2(w[0].0, w[0].1), pos2(w[1].0, w[1].1)))
                .collect();
            (arrows, Vec::new())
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
        // UX-330, UX-332: the spots, as dots.
        "heal" | "red_eye" | "control_points" => {
            let dots = p
                .get("spots")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|s| {
                    let v = s.as_array()?;
                    Some(pos2(
                        v.first()?.as_f64()? as f32,
                        v.get(1)?.as_f64()? as f32,
                    ))
                })
                .collect();
            (Vec::new(), dots)
        }
        // UX-425: the frame's corners, as handles.
        "perspective" => (Vec::new(), corners(p)),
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
    // Warp, Rubber and a corner move something: a click moves nothing.
    if a.distance(b) < 1.0
        && (matches!(op, "warp" | "rubber" | "perspective") || (op == "liquify" && tool == 0))
    {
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
        // UX-425: the corner nearest where the drag starts goes where it
        // ends.
        "perspective" => {
            let mut c = corners(p);
            if let Some(i) =
                (0..c.len()).min_by(|&i, &j| a.distance(c[i]).total_cmp(&a.distance(c[j])))
            {
                c[i] = pos2(b.x.max(0.0), b.y.max(0.0));
                let v: Vec<Value> = c
                    .iter()
                    .map(|q| json!([q.x.round(), q.y.round()]))
                    .collect();
                p.insert("corners".into(), Value::Array(v));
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
        "picture_hose" | "path_blur" => {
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
        "heal" | "red_eye" | "control_points" => {
            p.insert("spots".into(), json!([]));
            if op == "control_points" {
                p.insert("adjustments".into(), json!([]));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UX-363: a click (or the start of a drag) places one control point
    /// with the area's radius; the dots are drawn and Undo takes it back.
    #[test]
    fn control_points_are_placed_by_clicks_one_each() {
        assert!(on_canvas("control_points") && takes_path("control_points"));
        let mut p = Map::new();
        // The sliders say what a new point gets as its own settings.
        p.insert("brightness".into(), json!(40));
        p.insert("saturation".into(), json!(-10));
        let n = apply_path(
            "control_points",
            &mut p,
            &[pos2(10.0, 20.0), pos2(80.0, 90.0)],
            25.0,
        );
        assert_eq!(n, 1, "a drag places one point, where it starts");
        assert_eq!(p["spots"], json!([[10.0, 20.0, 25.0]]));
        assert_eq!(p["adjustments"], json!([[40, 0, -10, 0]]));
        // The sliders change; the placed point keeps its own, the next gets the new.
        p.insert("brightness".into(), json!(-30));
        apply_path("control_points", &mut p, &[pos2(50.0, 40.0)], 30.0);
        assert_eq!(p["adjustments"], json!([[40, 0, -10, 0], [-30, 0, -10, 0]]));
        assert_eq!(p["spots"].as_array().unwrap().len(), 2);
        let roi = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        };
        let (arrows, dots) = overlay("control_points", &p, roi);
        assert!(arrows.is_empty());
        assert_eq!(dots, vec![pos2(10.0, 20.0), pos2(50.0, 40.0)]);
        let mut groups = vec![1, 1];
        undo_heal(&mut p, &mut groups);
        assert_eq!(p["spots"].as_array().unwrap().len(), 1);
        assert_eq!(
            p["adjustments"].as_array().unwrap().len(),
            1,
            "settings go with the point"
        );
        undo_drag("control_points", &mut p);
        assert_eq!(p["spots"], json!([]));
    }

    /// UX-363: points an agent gave without settings get the sliders' when a
    /// click adds the next, so the two lists stay in step.
    #[test]
    fn points_without_settings_are_given_the_sliders() {
        let mut p = Map::new();
        p.insert("spots".into(), json!([[5, 5, 20], [9, 9, 20]]));
        p.insert("brightness".into(), json!(25));
        apply_path("control_points", &mut p, &[pos2(30.0, 30.0)], 20.0);
        assert_eq!(p["spots"].as_array().unwrap().len(), 3);
        assert_eq!(
            p["adjustments"],
            json!([[25, 0, 0, 0], [25, 0, 0, 0], [25, 0, 0, 0]])
        );
    }

    /// UX-370: a drag is a path of points with its own number, drawn as
    /// arrows from point to point, and Undo last takes back the last path.
    #[test]
    fn path_blur_paths_are_drawn_numbered_and_undone() {
        assert!(on_canvas("path_blur") && takes_path("path_blur"));
        let mut p = Map::new();
        apply_path(
            "path_blur",
            &mut p,
            &[pos2(10.0, 10.0), pos2(40.0, 12.0), pos2(80.0, 30.0)],
            1.0,
        );
        apply_path(
            "path_blur",
            &mut p,
            &[pos2(5.0, 70.0), pos2(60.0, 75.0)],
            1.0,
        );
        let strokes = p["strokes"].as_array().unwrap();
        assert_eq!(strokes.len(), 5);
        assert_eq!(strokes[0][2], 1.0);
        assert_eq!(strokes[3][2], 2.0, "the second drag is its own path");
        let roi = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        };
        let (arrows, dots) = overlay("path_blur", &p, roi);
        assert_eq!(arrows.len(), 3, "two segments, then one: {arrows:?}");
        assert!(dots.is_empty());
        undo_drag("path_blur", &mut p);
        assert_eq!(p["strokes"].as_array().unwrap().len(), 3);
    }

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

    /// UX-330: a click or a drag lays spots of the chosen size, spaced by
    /// their radius; Undo last takes back one stroke.
    #[test]
    fn heal_strokes_become_spaced_spots_and_undo_by_stroke() {
        let mut p = Map::new();
        let mut groups = Vec::new();
        groups.push(apply_path("heal", &mut p, &[pos2(10.0, 10.0)], 8.0));
        let drag: Vec<Pos2> = (0..40).map(|i| pos2(20.0 + i as f32, 30.0)).collect();
        groups.push(apply_path("heal", &mut p, &drag, 8.0));
        assert_eq!(groups[0], 1);
        // 40 pixels at a spacing of 8: 20, 28, 36, 44, 52.
        assert_eq!(groups[1], 5);
        let spots = p["spots"].as_array().unwrap();
        assert_eq!(spots[0], json!([10.0, 10.0, 8.0]));
        assert_eq!(spots[2], json!([28.0, 30.0, 8.0]));
        let roi = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 80,
        };
        assert_eq!(overlay("heal", &p, roi).1.len(), 6);
        undo_heal(&mut p, &mut groups);
        assert_eq!(p["spots"].as_array().unwrap().len(), 1);
        undo_heal(&mut p, &mut groups);
        assert!(p["spots"].as_array().unwrap().is_empty());
        // An agent's list: one spot at a time.
        p.insert("spots".into(), json!([[1, 1, 3], [2, 2, 3]]));
        undo_heal(&mut p, &mut groups);
        assert_eq!(p["spots"].as_array().unwrap().len(), 1);
    }

    /// UX-330: the list never passes the operation's limit.
    #[test]
    fn heal_spots_stop_at_the_limit() {
        let mut p = Map::new();
        let drag: Vec<Pos2> = (0..400).map(|i| pos2(i as f32 * 5.0, 0.0)).collect();
        assert_eq!(apply_path("heal", &mut p, &drag, 2.0), MAX_SPOTS);
        assert_eq!(apply_path("heal", &mut p, &[pos2(0.0, 99.0)], 2.0), 0);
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

    /// UX-425: Perspective's frame starts a tenth in from each side; a drag
    /// moves the corner nearest where it starts, and a click moves none.
    #[test]
    fn a_perspective_corner_is_dragged_into_place() {
        let mut p = Map::new();
        p.insert("corners".into(), starting_corners(1000, 500));
        assert_eq!(
            outline("perspective", &p),
            vec![
                pos2(100.0, 50.0),
                pos2(900.0, 50.0),
                pos2(900.0, 450.0),
                pos2(100.0, 450.0)
            ]
        );
        apply_drag("perspective", &mut p, pos2(880.0, 70.0), pos2(950.0, 20.0));
        assert_eq!(outline("perspective", &p)[1], pos2(950.0, 20.0));
        assert_eq!(outline("perspective", &p)[0], pos2(100.0, 50.0));
        let before = p.clone();
        apply_drag(
            "perspective",
            &mut p,
            pos2(500.0, 250.0),
            pos2(500.0, 250.0),
        );
        assert_eq!(p, before, "a click moves nothing");
        assert_eq!(
            overlay(
                "perspective",
                &p,
                Rect {
                    x: 0,
                    y: 0,
                    w: 1000,
                    h: 500
                }
            )
            .1
            .len(),
            4
        );
    }
}
