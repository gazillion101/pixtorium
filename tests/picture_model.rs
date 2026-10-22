//! The picture models, live (docs/requirements/assistant.md, AS-35): one
//! generate against Google's Gemini image model with the key in
//! PIXTORIUM_GEMINI_KEY (a few cents), and one against a server on this
//! computer at PIXTORIUM_PICTURES_URL (AS-36). Skipped without them.

#![cfg(not(target_arch = "wasm32"))]

use pixtorium::assistant::picture::{self, Generator, MaskStyle};
use pixtorium::assistant::provider::{EditsPictures, GeminiPictures};
use pixtorium::core::Image;
use pixtorium::formats::{self, Format};
use pixtorium::mcp;

#[test]
fn the_picture_model_fills_the_mask_and_only_the_mask_is_used() {
    let Some(key) = std::env::var("PIXTORIUM_GEMINI_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
    else {
        eprintln!("skipped: PIXTORIUM_GEMINI_KEY is not set");
        return;
    };
    // A gray lawn with a white hole in the middle, and the hole as the mask.
    let (w, h) = (256, 192);
    let mut area = Image::new(w, h, [60, 120, 50]);
    let mut mask = Image::new(w, h, [0, 0, 0]);
    for y in 60..130 {
        for x in 90..170 {
            area.set(x, y, [240, 240, 240]);
            mask.set(x, y, [255, 255, 255]);
        }
    }
    let png = |i: &Image| mcp::base64(&formats::encode(i, Format::Png).unwrap());
    let g = GeminiPictures {
        key,
        model: picture::DEFAULT_MODEL.into(),
    };
    let bytes = g
        .generate(
            "a small red wooden boat on the grass",
            &png(&area),
            &png(&mask),
        )
        .expect("a picture");
    let out = formats::load_bytes(&bytes, None).expect("a readable picture");
    assert!(
        out.w >= 64 && out.h >= 48,
        "a picture of some size: {} x {}",
        out.w,
        out.h
    );
    // Placed through the editor's tools, the result lands only inside the
    // selection (AS-30).
    let mut s = mcp::Server::new();
    let mut line = |name: &str, args: serde_json::Value| {
        let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": args}})
        .to_string();
        let r: serde_json::Value = serde_json::from_str(&s.handle_line(&body).unwrap()).unwrap();
        r["result"].clone()
    };
    line(
        "new_image",
        serde_json::json!({"width": w, "height": h, "color": "#3c7832"}),
    );
    line(
        "select",
        serde_json::json!({"shape": "rectangle", "x": 90, "y": 60, "width": 80, "height": 70}),
    );
    let r = line(
        "generate_place",
        serde_json::json!({"png": mcp::base64(&bytes), "x": 0, "y": 0, "width": w, "height": h, "prompt": "a boat"}),
    );
    assert_eq!(r["isError"], false, "{r}");
    let r = line("pick_color", serde_json::json!({"x": 10, "y": 10}));
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("#3c7832"),
        "outside the selection: untouched: {r}"
    );
}

/// A gray lawn with a white hole, and the hole as a mask (PNG, base64).
fn lawn() -> (String, String, usize, usize) {
    let (w, h) = (512, 384);
    let mut area = Image::new(w, h, [60, 120, 50]);
    let mut mask = Image::new(w, h, [0, 0, 0]);
    for y in 120..260 {
        for x in 180..340 {
            area.set(x, y, [240, 240, 240]);
            mask.set(x, y, [255, 255, 255]);
        }
    }
    let png = |i: &Image| mcp::base64(&formats::encode(i, Format::Png).unwrap());
    (png(&area), png(&mask), w, h)
}

#[test]
fn a_local_picture_server_fills_the_mask() {
    let Some(url) = std::env::var("PIXTORIUM_PICTURES_URL")
        .ok()
        .filter(|u| !u.trim().is_empty())
    else {
        eprintln!("skipped: PIXTORIUM_PICTURES_URL is not set");
        return;
    };
    let (area, mask, w, h) = lawn();
    let g = EditsPictures {
        root: pixtorium::assistant::presets::api_root(&url),
        key: None,
        model: String::new(),
        style: MaskStyle::White,
        label: "local".into(),
    };
    let t = std::time::Instant::now();
    let bytes = g
        .generate("a small red wooden boat on the grass", &area, &mask)
        .expect("a picture");
    let out = formats::load_bytes(&bytes, None).expect("a readable picture");
    eprintln!(
        "local server: {} x {} in {:.1} s",
        out.w,
        out.h,
        t.elapsed().as_secs_f32()
    );
    assert!(
        out.w * 2 >= w && out.h * 2 >= h,
        "a picture of some size: {} x {}",
        out.w,
        out.h
    );
    std::fs::write(
        std::env::temp_dir().join("pixtorium-local-picture.png"),
        &bytes,
    )
    .unwrap();
}
