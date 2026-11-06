//! Drawing layer styles (docs/requirements/layer-styles.md, L-140 to
//! L-145): each enabled style becomes a layer of its own, drawn from the
//! styled layer's coverage, below or above it. The shapes are drawn by the
//! same code that draws the styles of imported files.

use super::styles::{LayerStyle, StyleKind};
use crate::core::{Image, Mask, Rgb};
use crate::formats::descriptor::{Descriptor, Value};
use crate::formats::psd_style::{self, EffectLayer, Light};
use serde_json::Value as Json;

fn num(s: &LayerStyle, key: &str, def: f64) -> f64 {
    s.params.get(key).and_then(Json::as_f64).unwrap_or(def)
}

fn text<'a>(s: &'a LayerStyle, key: &str, def: &'a str) -> &'a str {
    s.params.get(key).and_then(Json::as_str).unwrap_or(def)
}

/// `#rrggbb`, or `def` when it is not one.
pub fn parse_color(s: &str, def: Rgb) -> Rgb {
    let h = s.trim_start_matches('#');
    if h.len() != 6 {
        return def;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    match (p(0), p(2), p(4)) {
        (Some(r), Some(g), Some(b)) => [r, g, b],
        _ => def,
    }
}

fn color(s: &LayerStyle, key: &str, def: Rgb) -> Rgb {
    parse_color(text(s, key, ""), def)
}

/// The blend mode code a setting names.
fn blend_code(name: &str) -> &'static str {
    match name {
        "multiply" => "Mltp",
        "screen" => "Scrn",
        "overlay" => "Ovrl",
        "soft_light" => "SftL",
        "hard_light" => "HrdL",
        "color_dodge" => "CDdg",
        "color_burn" => "CBrn",
        "darken" => "Drkn",
        "lighten" => "Lghn",
        "difference" => "Dfrn",
        "exclusion" => "Xclu",
        "hue" => "H   ",
        "saturation" => "Strt",
        "color" => "Clr ",
        "luminosity" => "Lmns",
        _ => "Nrml",
    }
}

fn d(items: Vec<(&str, Value)>) -> Descriptor {
    Descriptor {
        class: String::new(),
        items: items.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
    }
}

fn rgb(c: Rgb) -> Value {
    Value::Obj(d(vec![
        ("Rd  ", Value::Num(c[0] as f64)),
        ("Grn ", Value::Num(c[1] as f64)),
        ("Bl  ", Value::Num(c[2] as f64)),
    ]))
}

fn en(t: &str, v: &str) -> Value {
    Value::Enum(t.into(), v.into())
}

/// The descriptor the shared drawing reads, and the key it is filed under.
fn descriptor(s: &LayerStyle) -> Option<(&'static str, Descriptor)> {
    let common = |def: Rgb| -> Vec<(&str, Value)> {
        vec![
            ("enab", Value::Bool(true)),
            ("Md  ", en("BlnM", blend_code(text(s, "blend", "normal")))),
            ("Clr ", rgb(color(s, "color", def))),
            ("Opct", Value::Num(num(s, "opacity", 100.0))),
        ]
    };
    let own_light = |mut v: Vec<(&'static str, Value)>| {
        v.push(("uglg", Value::Bool(false)));
        v.push(("lagl", Value::Num(num(s, "angle", 120.0))));
        v
    };
    Some(match s.kind {
        StyleKind::DropShadow | StyleKind::InnerShadow => {
            let mut v = own_light(common([0, 0, 0]));
            v.push(("Dstn", Value::Num(num(s, "distance", 5.0))));
            v.push(("Ckmt", Value::Num(num(s, "spread", 0.0))));
            v.push(("blur", Value::Num(num(s, "size", 5.0))));
            if s.kind == StyleKind::DropShadow {
                ("DrSh", d(v))
            } else {
                ("IrSh", d(v))
            }
        }
        StyleKind::OuterGlow | StyleKind::InnerGlow => {
            let mut v = common([255, 255, 190]);
            v.push(("Ckmt", Value::Num(num(s, "spread", 0.0))));
            v.push(("blur", Value::Num(num(s, "size", 5.0))));
            if s.kind == StyleKind::OuterGlow {
                ("OrGl", d(v))
            } else {
                let centre = text(s, "source", "edge") == "center";
                v.push(("glwS", en("IGSr", if centre { "SrcC" } else { "SrcE" })));
                ("IrGl", d(v))
            }
        }
        StyleKind::ColorOverlay => ("SoFi", d(common([255, 0, 0]))),
        StyleKind::Satin => {
            let mut v = own_light(common([0, 0, 0]));
            v.push(("Dstn", Value::Num(num(s, "distance", 11.0))));
            v.push(("blur", Value::Num(num(s, "size", 14.0))));
            v.push(("Invr", Value::Bool(num(s, "invert", 1.0) != 0.0)));
            ("ChFX", d(v))
        }
        StyleKind::Stroke => {
            let mut v = common([255, 0, 0]);
            let pos = match text(s, "position", "outside") {
                "inside" => "InsF",
                "center" => "CtrF",
                _ => "OutF",
            };
            v.push(("Sz  ", Value::Num(num(s, "size", 3.0))));
            v.push(("Styl", en("FStl", pos)));
            v.push(("PntT", en("FrFl", "SClr")));
            ("FrFX", d(v))
        }
        StyleKind::Bevel => {
            let style = match text(s, "style", "inner_bevel") {
                "outer_bevel" => "OtrB",
                "emboss" => "Embs",
                "pillow_emboss" => "PlEb",
                _ => "InrB",
            };
            let down = text(s, "direction", "up") == "down";
            (
                "ebbl",
                d(vec![
                    ("enab", Value::Bool(true)),
                    ("bvlS", en("BESl", style)),
                    ("bvlD", en("BESs", if down { "Out " } else { "In  " })),
                    ("srgR", Value::Num(num(s, "depth", 100.0))),
                    ("blur", Value::Num(num(s, "size", 5.0))),
                    ("Sftn", Value::Num(num(s, "soften", 0.0))),
                    ("uglg", Value::Bool(false)),
                    ("lagl", Value::Num(num(s, "angle", 120.0))),
                    ("Lald", Value::Num(num(s, "altitude", 30.0))),
                    ("hglM", en("BlnM", "Scrn")),
                    ("hglC", rgb(color(s, "highlight_color", [255, 255, 255]))),
                    ("hglO", Value::Num(num(s, "highlight_opacity", 75.0))),
                    ("sdwM", en("BlnM", "Mltp")),
                    ("sdwC", rgb(color(s, "shadow_color", [0, 0, 0]))),
                    ("sdwO", Value::Num(num(s, "shadow_opacity", 75.0))),
                ]),
            )
        }
        StyleKind::GradientOverlay => return None,
    })
}

/// The gradient overlay: a ramp from `start` to `end` across the layer's
/// box, at `angle` (linear) or from the center out (radial), `scale`
/// percent of the box.
fn gradient(s: &LayerStyle, a: &[f32], w: usize, h: usize, b: (f32, f32, f32, f32)) -> EffectLayer {
    let (x0, y0, x1, y1) = b;
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (bw, bh) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let scale = (num(s, "scale", 100.0) / 100.0).max(0.01) as f32;
    let ang = (num(s, "angle", 90.0) as f32).to_radians();
    let (dx, dy) = (ang.cos(), -ang.sin());
    let reach = ((bw * dx.abs() + bh * dy.abs()) / 2.0 * scale).max(0.5);
    let radius = (bw.hypot(bh) / 2.0 * scale).max(0.5);
    let radial = text(s, "style", "linear") == "radial";
    let (c0, c1) = (
        color(s, "start", [0, 0, 0]),
        color(s, "end", [255, 255, 255]),
    );
    let mut img = Image::new(w, h, c0);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let t = if radial {
                px.hypot(py) / radius
            } else {
                (px * dx + py * dy) / reach / 2.0 + 0.5
            }
            .clamp(0.0, 1.0);
            let mix = |i: usize| (c0[i] as f32 + (c1[i] as f32 - c0[i] as f32) * t).round() as u8;
            img.set(x, y, [mix(0), mix(1), mix(2)]);
        }
    }
    EffectLayer {
        name: "Gradient overlay",
        img,
        alpha: Mask {
            w,
            h,
            data: a
                .iter()
                .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
                .collect(),
        },
        blend: crate::engine::blend::BlendMode::from_name(text(s, "blend", "normal"))
            .unwrap_or(crate::engine::blend::BlendMode::Normal),
        opacity: (num(s, "opacity", 100.0) / 100.0).clamp(0.0, 1.0) as f32,
        above: true,
        approximated: false,
    }
}

/// The styles drawn: the enabled ones, from `a` (the layer's coverage,
/// 0..1, image-sized) inside `bounds`; those below the layer first, then
/// those above it, each lowest first (L-141).
pub fn render(
    styles: &[LayerStyle],
    a: &[f32],
    solid: Option<&[f32]>,
    w: usize,
    h: usize,
    bounds: (f32, f32, f32, f32),
) -> Vec<EffectLayer> {
    let mut below = Vec::new();
    let mut above = Vec::new();
    for s in styles.iter().filter(|s| s.enabled) {
        let drawn = match descriptor(s) {
            Some((key, desc)) => {
                let fx = d(vec![(key, Value::Obj(desc))]);
                let light = Light {
                    angle: 120.0,
                    altitude: 30.0,
                };
                psd_style::render(&fx, a, solid, w, h, bounds, &light, &[])
            }
            None => vec![gradient(s, a, w, h, bounds)],
        };
        for e in drawn {
            if e.above {
                above.push(e)
            } else {
                below.push(e)
            }
        }
    }
    below.extend(above);
    below
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A 30x30 square in the middle of a 60x60 picture.
    fn square() -> (Vec<f32>, usize, usize) {
        let (w, h) = (60, 60);
        let a = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                if (15..45).contains(&x) && (15..45).contains(&y) {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        (a, w, h)
    }

    const BOX: (f32, f32, f32, f32) = (15.0, 15.0, 45.0, 45.0);

    fn style(kind: StyleKind, set: &[(&str, Json)]) -> LayerStyle {
        let mut s = LayerStyle::new(kind);
        for (k, v) in set {
            s.params.insert((*k).into(), v.clone());
        }
        s
    }

    fn cover(e: &EffectLayer, x: usize, y: usize) -> u8 {
        e.alpha.data[y * e.alpha.w + x]
    }

    #[test]
    fn colors_parse() {
        assert_eq!(parse_color("#ff8000", [0; 3]), [255, 128, 0]);
        assert_eq!(parse_color("zzz", [1, 2, 3]), [1, 2, 3]);
        assert_eq!(parse_color("#12345", [9; 3]), [9; 3]);
    }

    /// A drop shadow lies below the layer, offset away from the light, and
    /// is not drawn on the layer itself beyond its edge toward the light.
    #[test]
    fn the_drop_shadow_falls_down_and_right_from_the_default_light() {
        let (a, w, h) = square();
        let s = style(
            StyleKind::DropShadow,
            &[
                ("angle", json!(135)),
                ("distance", json!(8)),
                ("size", json!(0)),
            ],
        );
        let out = render(&[s], &a, None, w, h, BOX);
        assert_eq!(out.len(), 1);
        assert!(!out[0].above, "below the layer");
        assert!(
            cover(&out[0], 50, 50) > 200,
            "shadow past the lower right corner"
        );
        assert_eq!(cover(&out[0], 10, 10), 0, "none at the upper left");
    }

    /// Off styles are not drawn; each kind draws, in the order below then
    /// above (L-141).
    #[test]
    fn every_kind_draws_and_off_ones_do_not() {
        let (a, w, h) = square();
        let all: Vec<LayerStyle> = StyleKind::ALL.into_iter().map(LayerStyle::new).collect();
        let out = render(&all, &a, None, w, h, BOX);
        assert!(out.len() >= 8, "bevel draws two: {}", out.len());
        let first_above = out.iter().position(|e| e.above).unwrap();
        assert!(out[..first_above].iter().all(|e| !e.above));
        assert!(
            out[first_above..].iter().all(|e| e.above),
            "below first, then above"
        );
        let mut off = all.clone();
        for s in &mut off {
            s.enabled = false;
        }
        assert!(render(&off, &a, None, w, h, BOX).is_empty());
    }

    /// The color overlay covers exactly the shape in its color.
    #[test]
    fn a_color_overlay_is_the_shape_in_its_color() {
        let (a, w, h) = square();
        let s = style(
            StyleKind::ColorOverlay,
            &[("color", json!("#00ff00")), ("opacity", json!(50))],
        );
        let out = render(&[s], &a, None, w, h, BOX);
        assert_eq!(out[0].img.get(30, 30), [0, 255, 0]);
        assert_eq!(cover(&out[0], 30, 30), 255);
        assert_eq!(cover(&out[0], 5, 5), 0);
        assert!((out[0].opacity - 0.5).abs() < 1e-6);
    }

    /// The gradient runs from the start color to the end across the box.
    #[test]
    fn a_linear_gradient_runs_across_the_box() {
        let (a, w, h) = square();
        // 0 degrees: left (start) to right (end).
        let s = style(
            StyleKind::GradientOverlay,
            &[
                ("angle", json!(0)),
                ("start", json!("#000000")),
                ("end", json!("#ffffff")),
            ],
        );
        let out = render(&[s], &a, None, w, h, BOX);
        let (l, r) = (out[0].img.get(16, 30), out[0].img.get(43, 30));
        assert!(l[0] < 40 && r[0] > 215, "{l:?} {r:?}");
        assert_eq!(
            out[0].img.get(30, 16),
            out[0].img.get(30, 43),
            "constant along the other axis"
        );
    }

    /// A stroke outside lies around the shape and under it (#593: the
    /// shape's own see-through pixels show it, as in Photoshop); inside, only
    /// inside.
    #[test]
    fn a_stroke_lies_on_the_chosen_side() {
        let (a, w, h) = square();
        let out = render(
            &[style(
                StyleKind::Stroke,
                &[("size", json!(4)), ("position", json!("outside"))],
            )],
            &a,
            None,
            w,
            h,
            BOX,
        );
        assert!(
            cover(&out[0], 13, 30) > 100 && !out[0].above,
            "around, under"
        );
        assert_eq!(cover(&out[0], 20, 30), 0, "not under its opaque pixels");
        assert_eq!(cover(&out[0], 9, 30), 0, "no further than its size");
        let out = render(
            &[style(
                StyleKind::Stroke,
                &[("size", json!(4)), ("position", json!("inside"))],
            )],
            &a,
            None,
            w,
            h,
            BOX,
        );
        assert!(cover(&out[0], 16, 30) > 100 && cover(&out[0], 13, 30) == 0);
    }

    /// Satin shades the inside of the shape, above the layer, in a color of
    /// its own, and only inside.
    #[test]
    fn satin_shades_the_inside_only() {
        let (a, w, h) = square();
        let s = style(
            StyleKind::Satin,
            &[
                ("size", json!(6)),
                ("distance", json!(5)),
                ("invert", json!(0)),
            ],
        );
        let out = render(&[s], &a, None, w, h, BOX);
        assert_eq!(out.len(), 1);
        assert!(out[0].above);
        assert_eq!(cover(&out[0], 5, 5), 0, "nothing outside");
        assert!(
            (0..60).any(|x| cover(&out[0], x, 30) > 20),
            "something inside"
        );
        // Inverted, the shading is the other way round.
        let inv = style(
            StyleKind::Satin,
            &[
                ("size", json!(6)),
                ("distance", json!(5)),
                ("invert", json!(1)),
            ],
        );
        let flipped = render(&[inv], &a, None, w, h, BOX);
        assert_ne!(out[0].alpha, flipped[0].alpha);
    }

    /// An inner shadow is inside the shape only; an outer glow outside only.
    #[test]
    fn inner_effects_stay_in_and_outer_ones_stay_out() {
        let (a, w, h) = square();
        let inner = render(
            &[style(
                StyleKind::InnerShadow,
                &[("distance", json!(4)), ("size", json!(2))],
            )],
            &a,
            None,
            w,
            h,
            BOX,
        );
        assert!(inner[0].above);
        assert_eq!(cover(&inner[0], 5, 5), 0, "nothing outside");
        assert!(
            (0..60).any(|x| cover(&inner[0], x, 30) > 0),
            "something inside"
        );
        let glow = render(
            &[style(StyleKind::OuterGlow, &[("size", json!(6))])],
            &a,
            None,
            w,
            h,
            BOX,
        );
        assert!(!glow[0].above);
        assert!(cover(&glow[0], 12, 30) > 0, "outside the edge");
    }
}
