//! Every pixel operation's output on a fixed photo, as a fingerprint
//! (tests/golden_ops.txt): a faster version of an operation must give the
//! same picture. After a change meant to alter an output, regenerate with
//! `PIXTORIUM_UPDATE_GOLDEN=1 cargo test --test golden_ops` and say why.
use pixtorium::core::{Image, LcgRand};
use pixtorium::engine::catalog::{self, Kind, Reach};
use serde_json::{Map, Value, json};

fn photo(w: usize, h: usize) -> Image {
    let mut rng = LcgRand::new(7);
    let mut img = Image::new(w, h, [0; 3]);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let disc = (((fx - 0.5).powi(2) + (fy - 0.5).powi(2)).sqrt() < 0.25) as u8 as f32;
            let base = [
                60.0 + 120.0 * fx + 50.0 * disc,
                90.0 + 90.0 * fy - 40.0 * disc,
                140.0 - 80.0 * fx * fy + 60.0 * disc,
            ];
            let n = (rng.rand().rem_euclid(17)) as f32 - 8.0;
            img.px[y * w + x] = base.map(|v| (v + n).clamp(0.0, 255.0) as u8);
        }
    }
    img
}

fn defaults(op: &catalog::Operation) -> Map<String, Value> {
    let mut m = Map::new();
    for p in op.params {
        let v = match p.kind {
            Kind::Int { default, .. } => json!(default),
            Kind::Float { default, .. } => json!(default),
            Kind::Color { default } => json!(catalog::to_hex(default)),
            Kind::Choice { default, .. } => json!(default),
            Kind::Bool { default } => json!(default),
            Kind::Image | Kind::Points { .. } => continue,
        };
        m.insert(p.name.into(), v);
    }
    m
}

fn fingerprint(img: &Image) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ ((img.w as u64) << 32 | img.h as u64);
    for p in &img.px {
        let v = (p[0] as u64) | (p[1] as u64) << 8 | (p[2] as u64) << 16;
        h = (h ^ v).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(5);
    }
    h
}

/// (label, operation, parameters): every pixel operation at its defaults,
/// and the ones that do nothing at their defaults, changed.
fn cases() -> Vec<(String, &'static catalog::Operation, Map<String, Value>)> {
    let extra: [(&str, Value); 18] = [
        (
            "brightness_contrast",
            json!({"brightness": 20, "contrast": 30, "saturation": 10}),
        ),
        (
            "levels",
            json!({"in_black": 20, "in_white": 230, "gamma": 1.3}),
        ),
        (
            "light",
            json!({"exposure": 0.5, "highlights": -40, "shadows": 40, "contrast": 20}),
        ),
        ("hue_saturation", json!({"hue": 20, "saturation": 30})),
        ("vibrance", json!({"vibrance": 40})),
        (
            "white_balance",
            json!({"method": "manual", "temperature": 20, "tint": 10}),
        ),
        (
            "color_balance",
            json!({"shadows_red": 20, "highlights_blue": -20}),
        ),
        ("clarity", json!({"amount": 40})),
        ("dehaze", json!({"amount": 70})),
        ("grain", json!({"amount": 30})),
        ("vignette", json!({"amount": 40})),
        ("color_mixer", json!({"red_hue": 20, "blue_saturation": 30})),
        ("black_and_white", json!({})),
        ("blur", json!({"radius": 6})),
        ("unsharp_mask", json!({"amount": 150, "radius": 2.0})),
        ("resize", json!({"width": 150})),
        ("rotate", json!({"degrees": 17})),
        // UX-332: it takes spots now, so it is not at its defaults above.
        ("red_eye", json!({"spots": [[120, 80, 20]], "darkness": 80})),
    ];
    let mut v = Vec::new();
    for op in catalog::all() {
        if op
            .params
            .iter()
            .any(|p| matches!(p.kind, Kind::Image | Kind::Points { .. }))
            || matches!(
                op.name,
                "denoise"
                    | "jpeg_ai"
                    | "colorize_ai"
                    | "line_drawing"
                    | "outline_ai"
                    | "cartoon_portrait"
                    | "styles_ai"
                    | "upscale"
                    | "remove_object"
                    | "remove_text"
                    | "scan_document"
                    | "heal"
                    | "lens_blur"
                    | "beauty"
                    | "reshape_face"
            )
        {
            continue;
        }
        if op.reach == Reach::Pixels || matches!(op.name, "resize" | "rotate") {
            v.push((format!("{} defaults", op.name), op, defaults(op)));
        }
    }
    for (name, p) in extra {
        if let Some(op) = catalog::find(name) {
            let mut m = defaults(op);
            m.extend(p.as_object().unwrap().clone());
            v.push((format!("{name} changed"), op, m));
        }
    }
    v
}

#[test]
fn every_operation_gives_the_same_picture() {
    let img = photo(240, 160);
    let mut got = Vec::new();
    for (label, op, params) in cases() {
        match catalog::run(op, &params, &img, None, &catalog::Images::new()) {
            Ok(out) => got.push(format!("{label}\t{:016x}", fingerprint(&out))),
            Err(e) => got.push(format!(
                "{label}\terror: {}",
                e.chars().take(40).collect::<String>()
            )),
        }
    }
    let text = got.join("\n") + "\n";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden_ops.txt");
    if std::env::var_os("PIXTORIUM_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &text).unwrap();
        return;
    }
    let want =
        std::fs::read_to_string(&path).expect("tests/golden_ops.txt (PIXTORIUM_UPDATE_GOLDEN=1)");
    let (w, g): (Vec<&str>, Vec<&str>) = (want.lines().collect(), text.lines().collect());
    let mut changed = Vec::new();
    for line in &g {
        if !w.contains(line) {
            changed.push(line.split('\t').next().unwrap_or(line).to_string());
        }
    }
    assert!(
        changed.is_empty() && w.len() == g.len(),
        "output changed: {changed:?}"
    );
}
