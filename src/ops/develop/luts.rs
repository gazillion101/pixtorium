//! The color lookup tables Pixtorium comes with (UX-331): made here, as 33³
//! tables (red changing fastest) from simple color rules on the sRGB-coded
//! values, so none of them is anyone's film data or grade.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// The built-in tables, as the Preset choice names them.
pub const NAMES: &[&str] = &[
    "teal_and_orange",
    "warm_film",
    "cool_film",
    "faded",
    "bleach_bypass",
    "cross_process",
    "moody_blue",
    "golden_hour",
    "black_and_white",
    "high_contrast_black_and_white",
    "sepia",
    "vivid",
];

/// The size of the tables made here.
pub const SIZE: usize = 33;

/// The tables made so far, by name.
type Made = Mutex<HashMap<&'static str, Vec<[f32; 3]>>>;

type C = [f32; 3];

fn luma(c: C) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Saturation scaled by `k` (1 leaves it, 0 is gray).
fn sat(c: C, k: f32) -> C {
    let l = luma(c);
    c.map(|v| l + (v - l) * k)
}

/// An S-shaped curve mixed in by `k` (0 leaves it).
fn contrast(c: C, k: f32) -> C {
    c.map(|v| {
        let v = v.clamp(0.0, 1.0);
        v + (v * v * (3.0 - 2.0 * v) - v) * k
    })
}

/// Black raised to `black` and white lowered to `white`.
fn lift(c: C, black: f32, white: f32) -> C {
    c.map(|v| black + v * (white - black))
}

/// Each channel times its own factor.
fn gain(c: C, g: C) -> C {
    [c[0] * g[0], c[1] * g[1], c[2] * g[2]]
}

/// Color added in the shadows and in the highlights, more toward each end.
fn split_tone(c: C, shadows: C, highlights: C) -> C {
    let l = luma(c).clamp(0.0, 1.0);
    let (ws, wh) = ((1.0 - l) * (1.0 - l), l * l);
    [0, 1, 2].map(|i| c[i] + shadows[i] * ws + highlights[i] * wh)
}

fn mix(a: C, b: C, t: f32) -> C {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// What the table named `name` makes of one color (values 0 to 1).
fn look(name: &str, c: C) -> C {
    let out = match name {
        "teal_and_orange" => {
            let c = contrast(c, 0.35);
            let c = split_tone(c, [-0.11, 0.04, 0.11], [0.11, 0.03, -0.11]);
            sat(c, 1.12)
        }
        "warm_film" => {
            let c = lift(c, 0.02, 0.98);
            let c = gain(c, [1.09, 1.0, 0.85]);
            sat(contrast(c, 0.2), 0.95)
        }
        "cool_film" => {
            let c = lift(c, 0.02, 1.0);
            let c = split_tone(c, [-0.06, 0.03, 0.08], [-0.04, 0.0, 0.05]);
            let c = gain(c, [0.92, 1.0, 1.09]);
            sat(contrast(c, 0.15), 0.95)
        }
        "faded" => {
            let c = lift(c, 0.09, 0.94);
            sat(gain(c, [1.02, 1.0, 0.96]), 0.8)
        }
        "bleach_bypass" => {
            // The picture laid over its own luminance, with most of the
            // color gone.
            let l = luma(c);
            let overlay = c.map(|v| {
                if l < 0.5 {
                    2.0 * v * l
                } else {
                    1.0 - 2.0 * (1.0 - v) * (1.0 - l)
                }
            });
            sat(contrast(mix(c, overlay, 0.55), 0.2), 0.65)
        }
        "cross_process" => {
            // Each channel on its own curve: red steep, green lifted, blue
            // flat and raised.
            let r = contrast([c[0]; 3], 0.8)[0];
            let g = c[1].clamp(0.0, 1.0).powf(0.9);
            let b = 0.12 + 0.72 * c[2].clamp(0.0, 1.0);
            sat([r, g, b], 1.15)
        }
        "moody_blue" => {
            let c = split_tone(c, [-0.05, 0.0, 0.10], [-0.02, 0.0, 0.03]);
            let c = gain(c, [0.9, 0.9, 0.92]);
            sat(contrast(c, 0.3), 0.55)
        }
        "golden_hour" => {
            let c = gain(c, [1.08, 1.01, 0.86]);
            let c = split_tone(c, [0.0; 3], [0.03, 0.01, -0.03]);
            sat(contrast(c, 0.1), 1.08)
        }
        "black_and_white" => {
            let l = contrast([luma(c); 3], 0.1)[0];
            [l; 3]
        }
        "high_contrast_black_and_white" => {
            let l = contrast(contrast([luma(c); 3], 0.8), 0.5)[0];
            [l; 3]
        }
        "sepia" => {
            let l = contrast([luma(c); 3], 0.1)[0];
            [l * 1.08 + 0.03, l * 0.95, l * 0.74]
        }
        "vivid" => sat(contrast(c, 0.2), 1.35),
        _ => c,
    };
    out.map(|v| v.clamp(0.0, 1.0))
}

/// The table named `name` (one of [`NAMES`]): [`SIZE`]³ colors, red
/// changing fastest. `None` for any other name.
pub fn table(name: &str) -> Option<Vec<[f32; 3]>> {
    static MADE: OnceLock<Made> = OnceLock::new();
    let key = *NAMES.iter().find(|n| **n == name)?;
    let mut made = MADE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    Some(
        made.entry(key)
            .or_insert_with(|| {
                let step = 1.0 / (SIZE - 1) as f32;
                let mut t = Vec::with_capacity(SIZE * SIZE * SIZE);
                for b in 0..SIZE {
                    for g in 0..SIZE {
                        for r in 0..SIZE {
                            t.push(look(
                                key,
                                [r as f32 * step, g as f32 * step, b as f32 * step],
                            ));
                        }
                    }
                }
                t
            })
            .clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t: &[[f32; 3]], c: C) -> C {
        let p = c.map(|v| (v * (SIZE - 1) as f32).round() as usize);
        t[p[0] + SIZE * (p[1] + SIZE * p[2])]
    }

    /// Every table is the right size, inside 0 to 1, and not the identity.
    #[test]
    fn every_table_is_whole_and_changes_something() {
        for name in NAMES {
            let t = table(name).expect(name);
            assert_eq!(t.len(), SIZE * SIZE * SIZE, "{name}");
            assert!(
                t.iter().flatten().all(|v| (0.0..=1.0).contains(v)),
                "{name}"
            );
            let step = 1.0 / (SIZE - 1) as f32;
            let mut moved = 0.0;
            for (i, c) in t.iter().enumerate() {
                let id = [
                    (i % SIZE) as f32 * step,
                    ((i / SIZE) % SIZE) as f32 * step,
                    (i / (SIZE * SIZE)) as f32 * step,
                ];
                moved += (0..3).map(|k| (c[k] - id[k]).abs()).sum::<f32>();
            }
            assert!(
                moved / (t.len() * 3) as f32 > 0.01,
                "{name} is the identity"
            );
        }
        assert!(table("nothing").is_none());
    }

    /// Light stays above dark: along the gray ramp no table reverses the
    /// order of lightness.
    #[test]
    fn no_table_reverses_lightness() {
        for name in NAMES {
            let t = table(name).unwrap();
            let mut last = -1.0;
            for i in 0..=32 {
                let v = i as f32 / 32.0;
                let l = luma(at(&t, [v; 3]));
                assert!(l >= last - 1e-4, "{name} at {v}: {l} after {last}");
                last = l;
            }
        }
    }

    /// The tables do what their names say.
    #[test]
    fn the_tables_do_what_their_names_say() {
        let bw = table("black_and_white").unwrap();
        let hc = table("high_contrast_black_and_white").unwrap();
        for c in [[0.9, 0.2, 0.1], [0.1, 0.5, 0.8], [0.4, 0.4, 0.2]] {
            for t in [&bw, &hc] {
                let o = at(t, c);
                assert!(
                    (o[0] - o[1]).abs() < 1e-4 && (o[1] - o[2]).abs() < 1e-4,
                    "{o:?}"
                );
            }
        }
        // High contrast: darker darks and lighter lights than plain.
        assert!(at(&hc, [0.25; 3])[0] < at(&bw, [0.25; 3])[0]);
        assert!(at(&hc, [0.75; 3])[0] > at(&bw, [0.75; 3])[0]);
        // Sepia: warm, red over green over blue.
        let s = at(&table("sepia").unwrap(), [0.5; 3]);
        assert!(s[0] > s[1] && s[1] > s[2], "{s:?}");
        // Teal and orange: teal shadows, orange highlights.
        let t = table("teal_and_orange").unwrap();
        let (dark, light) = (at(&t, [0.15; 3]), at(&t, [0.85; 3]));
        assert!(dark[2] > dark[0], "{dark:?}");
        assert!(light[0] > light[2], "{light:?}");
        // Warm film and golden hour are warm; cool film is cool; moody is blue.
        for (name, warm) in [
            ("warm_film", true),
            ("golden_hour", true),
            ("cool_film", false),
            ("moody_blue", false),
        ] {
            let o = at(&table(name).unwrap(), [0.5; 3]);
            assert_eq!(o[0] > o[2], warm, "{name} {o:?}");
        }
        // Vivid is more colorful, faded less contrasty with lifted blacks.
        let v = at(&table("vivid").unwrap(), [0.7, 0.4, 0.3]);
        assert!(v[0] - v[2] > 0.7 - 0.3, "{v:?}");
        assert!(at(&table("faded").unwrap(), [0.0; 3])[0] > 0.05);
    }
    /// UX-331: the operation with a preset makes the table's colors; without
    /// one (and without a table) it changes nothing; the preset wins over a
    /// loaded table.
    #[test]
    fn the_operation_takes_a_preset() {
        use crate::engine::catalog;
        let img = crate::core::Image::new(8, 8, [200, 120, 60]);
        let run = |params: serde_json::Value| {
            let op = catalog::find("color_lookup").unwrap();
            catalog::run(
                op,
                params.as_object().unwrap(),
                &img,
                None,
                &catalog::Images::new(),
            )
            .unwrap()
        };
        assert_eq!(run(serde_json::json!({})).get(3, 3), [200, 120, 60]);
        assert_eq!(
            run(serde_json::json!({"preset": "none"})).get(3, 3),
            [200, 120, 60]
        );
        let sepia = run(serde_json::json!({"preset": "sepia"})).get(3, 3);
        assert!(sepia[0] > sepia[1] && sepia[1] > sepia[2], "{sepia:?}");
        // A table loaded as well: the preset wins.
        let invert = vec![
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
            [1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
        ];
        let both = run(serde_json::json!({"preset": "sepia", "size": 2, "table": invert}));
        assert_eq!(both.get(3, 3), sepia);
        assert!(
            catalog::run(
                catalog::find("color_lookup").unwrap(),
                serde_json::json!({"preset": "nonsense"})
                    .as_object()
                    .unwrap(),
                &img,
                None,
                &catalog::Images::new(),
            )
            .is_err()
        );
    }
}
