//! The on-device vision models, on synthetic scenes. They need the models
//! downloaded (to the data folder); without them the tests are skipped,
//! unless PIXTORIUM_REQUIRE_MODELS=1.

#![cfg(not(target_arch = "wasm32"))]

use pixtorium::ai;
use pixtorium::core::{Image, Mask};

fn have(spec: &ai::ModelSpec) -> bool {
    let ok = ai::ready(spec);
    if !ok {
        assert!(
            std::env::var_os("PIXTORIUM_REQUIRE_MODELS").is_none(),
            "{} is not downloaded",
            spec.title
        );
        eprintln!("skipped: {} is not downloaded", spec.title);
    }
    ok
}

/// A red ball on a green, textured lawn; and where the ball is.
fn scene() -> (Image, Mask) {
    let (w, h) = (320, 240);
    let mut img = Image::new(w, h, [0, 0, 0]);
    let mut ball = Mask::empty(w, h);
    for y in 0..h {
        for x in 0..w {
            let t = ((x * 7 + y * 13) % 17) as u8;
            img.set(x, y, [40 + t, 120 + 2 * t, 40 + t]);
            let (dx, dy) = (x as f32 - 160.0, y as f32 - 120.0);
            if dx * dx + dy * dy < 60.0 * 60.0 {
                let shade = (200.0 - dy) as u8;
                img.set(x, y, [shade, 30, 30]);
                ball.data[y * w + x] = 255;
            }
        }
    }
    (img, ball)
}

fn iou(a: &Mask, b: &Mask) -> f32 {
    let (mut i, mut u) = (0, 0);
    for (x, y) in a.data.iter().zip(&b.data) {
        let (x, y) = (*x >= 128, *y >= 128);
        i += (x && y) as u32;
        u += (x || y) as u32;
    }
    i as f32 / u.max(1) as f32
}

#[test]
fn subject_is_the_ball() {
    if !have(&ai::SUBJECT) {
        return;
    }
    let (img, ball) = scene();
    let m = ai::subject_mask(&img).unwrap();
    assert_eq!((m.w, m.h), (img.w, img.h));
    let score = iou(&m, &ball);
    assert!(score > 0.8, "IoU {score}");
}

#[test]
fn a_click_selects_the_object() {
    if !have(&ai::OBJECTS) {
        return;
    }
    let (img, ball) = scene();
    let m = ai::object_mask(&img, &[(160.0, 110.0, true)], None).unwrap();
    let score = iou(&m, &ball);
    assert!(score > 0.8, "IoU {score}");
    assert!(ai::object_mask(&img, &[], None).is_err());
    // A generous box around the ball (AS-11).
    let boxed = pixtorium::core::Rect {
        x: 80,
        y: 40,
        w: 160,
        h: 160,
    };
    let m = ai::object_mask(&img, &[], Some(boxed)).unwrap();
    let score = iou(&m, &ball);
    assert!(score > 0.8, "box IoU {score}");
}

#[test]
fn removing_the_ball_leaves_lawn() {
    if !have(&ai::INPAINT) {
        return;
    }
    let (img, ball) = scene();
    let hole = pixtorium::engine::feather_mask(&ball, 4);
    let hole = Mask {
        w: hole.w,
        h: hole.h,
        data: hole
            .data
            .iter()
            .map(|&v| if v > 8 { 255 } else { 0 })
            .collect(),
    };
    let out = ai::inpaint(&img, &hole).unwrap();
    // Where the ball was, it is now green, like the lawn.
    let (mut red, mut green, mut n) = (0u32, 0u32, 0u32);
    for (p, &b) in out.px.iter().zip(&ball.data) {
        if b == 255 {
            red += p[0] as u32;
            green += p[1] as u32;
            n += 1;
        }
    }
    assert!(
        green / n > red / n + 40,
        "mean red {} green {}",
        red / n,
        green / n
    );
    // Outside the hole nothing changes.
    assert_eq!(out.get(5, 5), img.get(5, 5));
}

/// A lawn of `w` x `h` with a red ball of radius `r` at (`cx`, `cy`).
fn lawn(w: usize, h: usize, cx: f32, cy: f32, r: f32) -> (Image, Mask) {
    let mut img = Image::new(w, h, [0, 0, 0]);
    let mut ball = Mask::empty(w, h);
    for y in 0..h {
        for x in 0..w {
            let t = ((x * 7 + y * 13) % 17) as u8;
            img.set(x, y, [40 + t, 120 + 2 * t, 40 + t]);
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            if dx * dx + dy * dy < r * r {
                img.set(x, y, [200, 30, 30]);
                ball.data[y * w + x] = 255;
            }
        }
    }
    (img, ball)
}

fn grown(m: &Mask) -> Mask {
    let soft = pixtorium::engine::feather_mask(m, 4);
    Mask {
        w: soft.w,
        h: soft.h,
        data: soft
            .data
            .iter()
            .map(|&v| if v > 8 { 255 } else { 0 })
            .collect(),
    }
}

/// Mean (red, green) where `m` is set.
fn mean_rg(img: &Image, m: &Mask) -> (u32, u32) {
    let (mut r, mut g, mut n) = (0u32, 0u32, 0u32);
    for (p, &b) in img.px.iter().zip(&m.data) {
        if b == 255 {
            r += p[0] as u32;
            g += p[1] as u32;
            n += 1;
        }
    }
    (r / n.max(1), g / n.max(1))
}

/// G-4: on a picture of two layers, Fill in fills the bottom layer's empty
/// corners and leaves the upper layer's transparent; both turn together.
#[test]
fn fill_in_fills_only_the_bottom_layer() {
    if !have(&ai::LAMA) {
        return;
    }
    use pixtorium::engine::layers::{Content, Stack};
    let (img, _) = lawn(320, 240, -100.0, -100.0, 1.0);
    let mut st = Stack::new(img);
    let mut alpha = Mask::empty(320, 240);
    for y in 80..160 {
        for x in 100..220 {
            alpha.data[y * 320 + x] = 255;
        }
    }
    assert!(st.paste_layer(Image::new(320, 240, [200, 30, 30]), alpha));
    let op = pixtorium::engine::catalog::find("straighten").unwrap();
    let p = serde_json::json!({"angle": 6.0, "corners": "fill_in"});
    st.transform(op, p.as_object().unwrap(), None).unwrap();
    let (w, h) = (st.w, st.h);
    assert!(w > 320 && h > 240, "the canvas grew");
    let alpha_of = |k: usize| match &st.layers[k].content {
        Content::Pixels { alpha, .. } => alpha.clone(),
        _ => panic!("pixels"),
    };
    let (bottom, top) = (alpha_of(0), alpha_of(1));
    for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
        assert_eq!(
            bottom.data[y * w + x],
            255,
            "the bottom layer's corner ({x}, {y}) is filled"
        );
        assert_eq!(
            top.data[y * w + x],
            0,
            "the upper layer's corner ({x}, {y}) stays clear"
        );
    }
    // The upper layer's square turned with the picture, still in the middle.
    assert_eq!(top.data[(h / 2) * w + w / 2], 255);
    if let Content::Pixels { img, .. } = &st.layers[0].content {
        let [r, g, _] = img.get(1, 1);
        assert!(g > r, "the bottom corner is lawn: {r} {g}");
    }
}

/// I-6: a hole along the bottom edge of a wide picture (the area the
/// model sees is padded below it) is filled from the lawn, not from the
/// red that was in it.
#[test]
fn lama_fills_a_hole_at_the_bottom_edge() {
    if !have(&ai::LAMA) {
        return;
    }
    let (mut img, _) = lawn(1280, 480, -100.0, -100.0, 1.0);
    let mut hole = pixtorium::core::Mask {
        w: 1280,
        h: 480,
        data: vec![0; 1280 * 480],
    };
    for y in 455..480 {
        for x in 0..640 {
            hole.data[y * 1280 + x] = 255;
            img.set(x, y, [255, 0, 0]);
        }
    }
    let out = ai::inpaint_lama(&img, &hole).unwrap();
    let (red, green) = mean_rg(&out, &hole);
    assert!(green > red + 30, "mean red {red} green {green}");
}

/// G-4: Straighten with Fill corners keeps the whole picture (the canvas
/// grows) and paints the corners a turn leaves empty from the lawn around
/// them, not the background color.
#[test]
fn straighten_fills_the_corners_in() {
    if !have(&ai::LAMA) {
        return;
    }
    let (img, _) = lawn(640, 480, -100.0, -100.0, 1.0);
    let op = pixtorium::engine::catalog::find("straighten").unwrap();
    let p = serde_json::json!({"angle": 6.0, "corners": "fill_in", "background": "#ff0000"});
    let out = pixtorium::engine::catalog::run(
        op,
        p.as_object().unwrap(),
        &img,
        None,
        &pixtorium::engine::catalog::Images::new(),
    )
    .unwrap();
    let (ow, oh) = pixtorium::ops::develop::geometry::turned_size(640, 480, 6.0);
    assert_eq!(
        (out.w, out.h),
        (ow, oh),
        "the canvas grows: nothing is cut away"
    );
    for (x, y) in [(1, 1), (ow - 2, 1), (1, oh - 2), (ow - 2, oh - 2)] {
        let [r, g, _] = out.get(x, y);
        assert!(
            g > r,
            "corner ({x}, {y}) is lawn, not the red background: {r} {g}"
        );
    }
}

#[test]
fn lama_removes_balls_small_and_large_anywhere() {
    if !have(&ai::LAMA) {
        return;
    }
    // A picture smaller than the model's square, a large one with the ball
    // near a corner, and a big ball.
    for (w, h, cx, cy, r) in [
        (320, 240, 160.0, 120.0, 60.0),
        (1600, 1000, 1500.0, 80.0, 40.0),
        (900, 700, 450.0, 350.0, 220.0),
    ] {
        let (img, ball) = lawn(w, h, cx, cy, r);
        let t = std::time::Instant::now();
        let out = ai::inpaint_lama(&img, &grown(&ball)).unwrap();
        eprintln!("{w}x{h}, radius {r}: {:?}", t.elapsed());
        let (red, green) = mean_rg(&out, &ball);
        assert!(green > red + 50, "{w}x{h}: mean red {red} green {green}");
        assert_eq!(out.get(0, h - 1), img.get(0, h - 1), "outside the hole");
        // I-3: as much fine texture inside as in a ring around the hole.
        use pixtorium::ops::develop::detail::texture;
        let d = |x: usize, y: usize| ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
        let inside = texture(&out, &|x, y| d(x, y) < r - 8.0);
        let ring = texture(&img, &|x, y| d(x, y) > r + 12.0 && d(x, y) < r + 60.0);
        // (Holes that fit the model's square are filled as before, I-1.)
        if r > 128.0 {
            assert!(
                (inside - ring).abs() <= ring * 0.25,
                "{w}x{h}: texture {inside} vs {ring}"
            );
        }
    }
}

/// The app with the scene open, settings in a scratch folder.
fn app_with_scene() -> (
    egui_kittest::Harness<'static, pixtorium::ui::App>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ball.png");
    pixtorium::formats::save(&path, &scene().0, None).unwrap();
    let ini = dir.path().join("pixtorium.ini");
    std::fs::write(&ini, "").unwrap();
    // SAFETY: set before the app starts; the tests here share it.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &ini) };
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| pixtorium::ui::App::new(cc, vec![path], false));
    h.run_steps(4);
    (h, dir)
}

fn settle(h: &mut egui_kittest::Harness<'static, pixtorium::ui::App>) {
    let t = std::time::Instant::now();
    loop {
        h.step();
        if !h.state().observe().busy {
            h.run_steps(2);
            return;
        }
        assert!(t.elapsed().as_secs() < 300, "still busy");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn object_tool_and_remove_background_in_the_app() {
    use egui_kittest::kittest::Queryable;
    if !have(&ai::OBJECTS) || !have(&ai::SUBJECT) {
        return;
    }
    let (mut h, _dir) = app_with_scene();
    h.key_press(egui::Key::O);
    h.run_steps(2);
    assert_eq!(h.state().observe().tool, "Object selection");
    let canvas = h.get_by_label("Canvas").rect();
    let at = canvas.min + egui::vec2(160.0, 110.0) * (canvas.width() / 320.0);
    h.hover_at(at);
    h.run_steps(1);
    h.drag_at(at);
    h.run_steps(1);
    h.drop_at(at);
    settle(&mut h);
    let o = h.state().observe();
    assert_eq!(o.history, vec!["Select object".to_string()], "{o:?}");
    // AS-11: through the tools, a found selection shows itself.
    {
        let mut s = pixtorium::mcp::Server::new();
        let call = |s: &mut pixtorium::mcp::Server, name: &str, args: serde_json::Value| {
            let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": name, "arguments": args}})
            .to_string();
            let r: serde_json::Value =
                serde_json::from_str(&s.handle_line(&body).unwrap()).unwrap();
            r["result"].clone()
        };
        let (img, _) = scene();
        let p = _dir.path().join("scene.png");
        pixtorium::formats::save(&p, &img, None).unwrap();
        call(
            &mut s,
            "open_image",
            serde_json::json!({"path": p.display().to_string()}),
        );
        let r = call(
            &mut s,
            "select",
            serde_json::json!({"shape": "object", "box": [80, 40, 160, 160]}),
        );
        assert_eq!(r["isError"], false, "{r}");
        assert_eq!(r["content"][1]["type"], "image", "{r}");
        assert!(
            r["content"][2]["text"]
                .as_str()
                .unwrap()
                .contains("The selection, dimmed")
        );
    }
    let (x, y, w, hh) = o.selection.expect("a selection");
    assert!(
        (95..=105).contains(&x)
            && (55..=65).contains(&y)
            && (115..=125).contains(&w)
            && (115..=125).contains(&hh),
        "{:?}",
        o.selection
    );
    // Remove background: a layer mask hides the lawn; the ball stays.
    h.state_mut().remove_background_for_test();
    settle(&mut h);
    let o = h.state().observe();
    assert_eq!(
        o.history.last().map(String::as_str),
        Some("Remove background"),
        "{o:?}"
    );
    let lawn = h.state().pixel(10, 10).unwrap();
    assert_eq!(lawn, [255, 255, 255], "hidden: the white behind shows");
    assert_ne!(h.state().pixel(160, 120).unwrap(), [255, 255, 255]);
}

#[test]
fn enlarging_keeps_the_picture_and_its_size_rules() {
    if !have(&ai::UPSCALE) || !have(&ai::UPSCALE_2X) {
        return;
    }
    let (img, _) = scene();
    let small = pixtorium::ops::transform::resize(&img, 100, 75);
    // OM-7: 2 times from x2plus, 3 and 4 times from the compact model.
    for f in [2, 3, 4] {
        let big = ai::upscale(&small, f).unwrap();
        assert_eq!((big.w, big.h), (100 * f, 75 * f));
        // Same picture: close to a plain enlargement on average, with no
        // seams (tiles are 112 source pixels apart).
        let plain = pixtorium::ops::transform::resize(&small, big.w, big.h);
        let diff: u64 = big
            .px
            .iter()
            .zip(&plain.px)
            .map(|(a, b)| {
                a.iter()
                    .zip(b)
                    .map(|(x, y)| x.abs_diff(*y) as u64)
                    .sum::<u64>()
            })
            .sum();
        let mean = diff as f64 / (big.px.len() * 3) as f64;
        assert!(mean < 12.0, "x{f}: mean difference {mean}");
    }
    assert!(
        ai::upscale(&pixtorium::core::Image::new(9000, 9000, [0, 0, 0]), 4).is_err(),
        "too large"
    );
}

/// A checkered floor receding to a horizon, under a plain sky.
fn floor() -> Image {
    let (w, h) = (320, 240);
    let mut img = Image::new(w, h, [150, 190, 230]);
    let horizon = 80.0;
    for y in (horizon as usize + 1)..h {
        // Distance along the floor grows toward the horizon.
        let z = 4000.0 / (y as f32 - horizon);
        for x in 0..w {
            let u = (x as f32 - w as f32 / 2.0) * z / 200.0;
            let dark = ((u.floor() as i32 + (z / 10.0).floor() as i32) & 1) == 0;
            img.set(x, y, if dark { [60, 50, 40] } else { [200, 190, 170] });
        }
    }
    img
}

#[test]
fn depth_sees_the_floor_come_nearer() {
    if !have(&ai::DEPTH) {
        return;
    }
    let img = floor();
    let d = ai::depth(&img).unwrap();
    assert_eq!(d.len(), img.w * img.h);
    let at = |x: usize, y: usize| d[y * img.w + x];
    assert!(
        at(160, 230) > at(160, 120) + 0.2,
        "{} vs {}",
        at(160, 230),
        at(160, 120)
    );
    assert!(at(160, 120) > at(160, 20), "the sky is farthest");
    let (lo, hi) = d
        .iter()
        .fold((1f32, 0f32), |(a, b), &v| (a.min(v), b.max(v)));
    assert!(lo >= 0.0 && hi <= 1.0 && hi - lo > 0.9);
}

/// UX-361: Depth blur with the model as its depth source keeps the near
/// floor sharp and blurs the far floor.
#[test]
fn depth_blur_can_use_the_depth_model() {
    use pixtorium::engine::catalog::{self, Images};
    if !have(&ai::DEPTH) {
        return;
    }
    let img = floor();
    let op = catalog::find("depth_blur").unwrap();
    let params =
        serde_json::json!({"depth": "model", "focus": 0, "range": 10, "amount": 80, "bokeh": 0});
    let out = catalog::run(op, params.as_object().unwrap(), &img, None, &Images::new()).unwrap();
    // The checker's contrast along a row, before and after.
    let contrast = |im: &Image, y: usize| {
        let v: Vec<i32> = (60..260).map(|x| im.get(x, y)[0] as i32).collect();
        v.iter().max().unwrap() - v.iter().min().unwrap()
    };
    let (near, far) = (235, 110);
    let kept = |y: usize| contrast(&out, y) as f32 / contrast(&img, y).max(1) as f32;
    assert!(
        kept(near) > kept(far) + 0.2,
        "near {} far {}",
        kept(near),
        kept(far)
    );
}

/// UX-367: Relight with the depth model lights the receding floor from the
/// side: the picture changes, with no light it does not, and a light from
/// the left and one from the right differ.
#[test]
fn relight_uses_the_depth_model() {
    use pixtorium::engine::catalog::{self, Images};
    if !have(&ai::DEPTH) {
        return;
    }
    let img = floor();
    let op = catalog::find("relight").unwrap();
    let run = |v: serde_json::Value| {
        catalog::run(op, v.as_object().unwrap(), &img, None, &Images::new()).unwrap()
    };
    assert_eq!(run(serde_json::json!({"strength": 0})), img);
    let left = run(serde_json::json!({"angle": -90, "strength": 100}));
    let right = run(serde_json::json!({"angle": 90, "strength": 100}));
    assert_ne!(left, img);
    assert_ne!(left, right, "the light's side matters");
}

#[test]
fn lens_blur_focuses_where_you_click() {
    use egui_kittest::kittest::Queryable;
    if !have(&ai::DEPTH) {
        return;
    }
    let (mut h, _dir) = app_with_scene();
    let before = h.state().pixel(160, 120).unwrap();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(2);
    h.event(egui::Event::Text("Lens blur".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(h.state().observe().operation.as_deref(), Some("Lens blur"));
    // A click focuses where it is: first on the lawn, then on the ball.
    let canvas = h.get_by_label("Canvas").rect();
    let at = canvas.min + egui::vec2(40.0, 200.0) * (canvas.width() / 320.0);
    h.hover_at(at);
    h.run_steps(1);
    h.drag_at(at);
    h.run_steps(1);
    h.drop_at(at);
    settle(&mut h);
    let p = h.state().observe().parameters.unwrap();
    assert!(p.contains(r#""focus":[[40.0,200.0]]"#), "{p}");
    let at = canvas.min + egui::vec2(160.0, 120.0) * (canvas.width() / 320.0);
    h.hover_at(at);
    h.run_steps(1);
    h.drag_at(at);
    h.run_steps(1);
    h.drop_at(at);
    settle(&mut h);
    h.get_by_label("Apply").click();
    settle(&mut h);
    let o = h.state().observe();
    assert_eq!(o.history, vec!["Lens blur".to_string()], "{o:?}");
    assert_eq!(h.state().pixel(160, 120).unwrap(), before, "in focus");
    // Far from the ball, the lawn's texture is smoothed.
    let (img, _) = scene();
    let rough = |f: &dyn Fn(usize, usize) -> [u8; 3]| {
        (1..60)
            .map(|x| (f(x, 10)[1] as i32 - f(x - 1, 10)[1] as i32).abs())
            .sum::<i32>()
    };
    let after = rough(&|x, y| h.state().pixel(x, y).unwrap());
    assert!(after * 2 < rough(&|x, y| img.get(x, y)), "{after}");
}

/// A smooth picture with a few edges, and the same with noise added.
fn noisy_pair() -> (Image, Image) {
    let (w, h) = (300, 220);
    let mut clean = Image::new(w, h, [0, 0, 0]);
    for y in 0..h {
        for x in 0..w {
            let g = (60 + x * 120 / w + y * 40 / h) as u8;
            let v = if (100..200).contains(&x) && (60..160).contains(&y) {
                g.saturating_add(60)
            } else {
                g
            };
            clean.set(x, y, [v, v.saturating_sub(10), v.saturating_sub(30)]);
        }
    }
    let mut noisy = clean.clone();
    let mut s = 7u32;
    for p in noisy.px.iter_mut() {
        for c in p.iter_mut() {
            // About ±18 levels, roughly bell-shaped (a sum of three draws).
            let mut n = 0i32;
            for _ in 0..3 {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                n += (s >> 24) as i32 - 128;
            }
            *c = (*c as i32 + n / 7).clamp(0, 255) as u8;
        }
    }
    (clean, noisy)
}

fn mean_error(a: &Image, b: &Image) -> f32 {
    let sum: u64 = a
        .px
        .iter()
        .zip(&b.px)
        .flat_map(|(p, q)| (0..3).map(move |c| (p[c] as i32 - q[c] as i32).unsigned_abs() as u64))
        .sum();
    sum as f32 / (a.px.len() * 3) as f32
}

/// AE-12: the model removes noise and keeps the picture.
#[test]
fn denoise_removes_noise() {
    if !have(&ai::DENOISE) {
        return;
    }
    let (clean, noisy) = noisy_pair();
    let out = ai::denoise(&noisy).unwrap();
    assert_eq!((out.w, out.h), (noisy.w, noisy.h));
    let (before, after) = (mean_error(&noisy, &clean), mean_error(&out, &clean));
    assert!(
        after < before * 0.6,
        "error to the clean picture: {before} before, {after} after"
    );
}

/// AE-8: strength 0 leaves the picture as it was without running the
/// model; a selection's strength 100 changes only inside it.
#[test]
fn denoise_strength_and_selection() {
    use pixtorium::engine::catalog;
    let (_, noisy) = noisy_pair();
    let op = catalog::find("denoise").unwrap();
    let run = |strength: i64, selection: Option<&Mask>| {
        let mut p = serde_json::Map::new();
        p.insert("strength".into(), strength.into());
        catalog::run(op, &p, &noisy, selection, &catalog::Images::new())
    };
    assert_eq!(run(0, None).unwrap().px, noisy.px);
    if !have(&ai::DENOISE) {
        return;
    }
    let mut part = Mask::empty(noisy.w, noisy.h);
    for y in 80..130 {
        for x in 100..160 {
            part.data[y * noisy.w + x] = 255;
        }
    }
    let out = run(100, Some(&part)).unwrap();
    assert_ne!(out.get(130, 100), noisy.get(130, 100), "inside changes");
    assert_eq!(out.get(10, 10), noisy.get(10, 10), "outside is untouched");
    assert_eq!(
        out.get(99, 100),
        noisy.get(99, 100),
        "the area ends at its edge"
    );
}

/// OM-17: FBCNN reads how damaged a JPEG is from its pixels, and cleans
/// it: the error to the picture before it was compressed falls, for two
/// qualities, and a selection is cleaned alone.
#[test]
fn jpeg_artifacts_are_removed() {
    use pixtorium::engine::catalog;
    if !have(&ai::JPEG) {
        return;
    }
    let bytes = std::fs::read(format!(
        "{}/assets/samples/campfire.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let whole = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let original = whole.crop(pixtorium::core::Rect {
        x: 400,
        y: 300,
        w: 512,
        h: 384,
    });
    let op = catalog::find("jpeg_ai").unwrap();
    let mut p = serde_json::Map::new();
    p.insert("strength".into(), 100.into());
    let mut guesses = Vec::new();
    for quality in [10u8, 30] {
        let damaged = pixtorium::formats::load_bytes(
            &pixtorium::formats::encode_jpeg(&original, quality).unwrap(),
            None,
        )
        .unwrap();
        guesses.push(ai::jpeg::damage(&damaged).unwrap());
        let out = catalog::run(op, &p, &damaged, None, &catalog::Images::new()).unwrap();
        assert_eq!((out.w, out.h), (damaged.w, damaged.h));
        let (before, after) = (mean_error(&damaged, &original), mean_error(&out, &original));
        assert!(
            after < before,
            "quality {quality}: error to the original {before} before, {after} after"
        );
    }
    // The model's own reading: worse damage reads higher.
    assert!(guesses[0] > guesses[1], "damage read {guesses:?}");
    // Strength 0 leaves the picture alone; a selection is cleaned alone.
    let damaged = pixtorium::formats::load_bytes(
        &pixtorium::formats::encode_jpeg(&original, 10).unwrap(),
        None,
    )
    .unwrap();
    let mut zero = p.clone();
    zero.insert("strength".into(), 0.into());
    let same = catalog::run(op, &zero, &damaged, None, &catalog::Images::new()).unwrap();
    assert_eq!(same.px, damaged.px);
    let mut part = Mask::empty(damaged.w, damaged.h);
    for y in 80..200 {
        for x in 100..260 {
            part.data[y * damaged.w + x] = 255;
        }
    }
    let out = catalog::run(op, &p, &damaged, Some(&part), &catalog::Images::new()).unwrap();
    assert_ne!(out.get(180, 140), damaged.get(180, 140), "inside changes");
    assert_eq!(out.get(10, 10), damaged.get(10, 10), "outside is untouched");
}

/// OM-17: Remove JPEG artifacts (AI) gives every tiny picture back at its
/// size, whole or through a selection (the model reads 512-pixel tiles and
/// the picture is mirrored into them).
#[test]
fn jpeg_artifacts_ai_survives_tiny_pictures() {
    use pixtorium::engine::catalog;
    if !have(&ai::JPEG) {
        return;
    }
    let op = catalog::find("jpeg_ai").unwrap();
    let mut p = serde_json::Map::new();
    p.insert("strength".into(), 100.into());
    for (w, h) in [
        (1usize, 1usize),
        (2, 3),
        (5, 3),
        (9, 9),
        (33, 17),
        (64, 200),
    ] {
        let mut img = Image::new(w, h, [90, 120, 200]);
        for (i, px) in img.px.iter_mut().enumerate() {
            px[0] = (i * 37 % 256) as u8;
        }
        let out = catalog::run(op, &p, &img, None, &catalog::Images::new())
            .unwrap_or_else(|e| panic!("{w}x{h}: {e}"));
        assert_eq!((out.w, out.h), (w, h), "{w}x{h}");
        let mut sel = Mask::empty(w, h);
        sel.data[(h / 2) * w + w / 2] = 255;
        let part = catalog::run(op, &p, &img, Some(&sel), &catalog::Images::new())
            .unwrap_or_else(|e| panic!("{w}x{h} selected: {e}"));
        assert_eq!((part.w, part.h), (w, h), "{w}x{h} selected");
    }
}

/// BE-1: the sample portraits each have one face, its eyes where they are
/// (within 3 % of the face's width; measured once and checked by eye), and
/// Beauty and Reshape face change the face, not the background.
#[test]
fn faces_are_found_and_retouched() {
    if !have(&ai::FACES) {
        return;
    }
    use pixtorium::ops::develop::face;
    // A group: the faces of the people around the fire 40 pixels wide or
    // more are found too (the detector looks at tiles of the picture),
    // each face once.
    let bytes = std::fs::read(format!(
        "{}/assets/samples/campfire.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let group = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let t = std::time::Instant::now();
    let faces = ai::faces::find(&group).unwrap();
    eprintln!("{} faces in the group in {:?}", faces.len(), t.elapsed());
    // Three are 40 pixels wide or more (YuNet, before, found two); a shirt
    // the detector took for a face on a small tile is not confirmed.
    assert!(faces.len() >= 3, "{} faces", faces.len());
    for (i, a) in faces.iter().enumerate() {
        for b in &faces[i + 1..] {
            let d = |f: &face::Face| f.eye(false);
            assert!(
                (d(a)[0] - d(b)[0]).hypot(d(a)[1] - d(b)[1]) > 0.3 * a.width(),
                "a face found twice"
            );
        }
    }
    for (file, right, left) in [
        ("portrait_1.jpg", [298.6, 664.1], [558.3, 633.9]),
        ("portrait_2.jpg", [500.5, 463.0], [689.3, 508.1]),
    ] {
        let bytes = std::fs::read(format!(
            "{}/assets/samples/{file}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let img = pixtorium::formats::load_bytes(&bytes, None).unwrap();
        let faces = ai::faces::find(&img).unwrap();
        assert_eq!(faces.len(), 1, "{file}");
        let f = &faces[0];
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.03 * f.width();
        assert!(
            near(f.eye(false), right),
            "{file}: right eye at {:?}",
            f.eye(false)
        );
        assert!(
            near(f.eye(true), left),
            "{file}: left eye at {:?}",
            f.eye(true)
        );
        let all = pixtorium::core::Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        };
        let b = face::Beauty {
            skin: 0.35,
            tone: 0.2,
            eyes: 0.2,
            teeth: 0.2,
        };
        let r = face::Reshape {
            width: -0.5,
            eyes: 0.5,
            ..Default::default()
        };
        for out in [
            face::beauty(&img, all, &faces, &b).unwrap(),
            face::reshape(&img, all, &faces, &r).unwrap(),
        ] {
            let c = f.eye(true);
            let changed = (0..40).any(|d| {
                out.get(c[0] as usize + d, c[1] as usize + 60)
                    != img.get(c[0] as usize + d, c[1] as usize + 60)
            });
            assert!(changed, "{file}: the cheek changes");
            for (x, y) in [(5, 5), (img.w - 5, 5), (5, img.h - 5)] {
                assert_eq!(
                    out.get(x, y),
                    img.get(x, y),
                    "{file}: background at {x},{y}"
                );
            }
        }
    }
}

/// OM-1: on the sample portrait, a click on the hair with the face
/// excluded selects the hair and not the headband or the face; a click on
/// the face selects skin, not the red top; the next click on the same
/// picture does not read it again.
#[test]
fn sam_selects_hair_and_skin_on_the_portrait() {
    if !have(&ai::OBJECTS) {
        return;
    }
    let bytes = std::fs::read(format!(
        "{}/assets/samples/portrait_1.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let img = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let on = |m: &Mask, x: usize, y: usize| m.data[y * m.w + x] > 127;
    let hair = ai::object_mask(&img, &[(450.0, 250.0, true), (450.0, 700.0, false)], None).unwrap();
    assert!(on(&hair, 450, 150) && on(&hair, 120, 600), "the hair");
    assert!(!on(&hair, 450, 700), "not the face");
    assert!(!on(&hair, 560, 360), "not the headband");
    // The picture's reading was kept from the first click: the next click
    // gets the same one (a time would measure the model tests running
    // beside this one).
    let first = ai::sam_embeddings(&img).unwrap();
    let face = ai::object_mask(&img, &[(450.0, 700.0, true)], None).unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&first, &ai::sam_embeddings(&img).unwrap()),
        "the picture was read again"
    );
    assert!(on(&face, 450, 700) && on(&face, 560, 800), "the face");
    assert!(
        !on(&face, 40, 1200) && !on(&face, 600, 1560),
        "not the red top"
    );
}

/// OM-2: the tokenizer gives Florence-2's own ids (as Hugging Face's
/// tokenizers library gives them for the same file).
#[test]
fn florence_tokenizer_matches_the_reference() {
    if !have(&ai::VISION) {
        return;
    }
    let dir = pixtorium::assistant::local::models_dir().unwrap();
    let text = std::fs::read_to_string(dir.join("florence-2-base-ft/tokenizer.json")).unwrap();
    let t = ai::bpe::Bpe::from_json(&text).unwrap();
    for (s, ids) in [
        (
            "Locate the phrases in the caption: the person on the left",
            &[
                0, 574, 22486, 5, 22810, 11, 5, 3747, 35, 5, 621, 15, 5, 314, 2,
            ][..],
        ),
        (
            "What is the text in the image, with regions?",
            &[0, 2264, 16, 5, 2788, 11, 5, 2274, 6, 19, 3806, 116, 2],
        ),
        (
            "it's 2 cars!  ok",
            &[0, 405, 18, 132, 1677, 328, 1437, 15983, 2],
        ),
        (
            "Ünïcödé café — naïve",
            &[
                0, 3849, 48, 282, 29667, 438, 3671, 417, 1140, 26059, 93, 39300, 2,
            ],
        ),
        ("<loc_5> hair", &[0, 50274, 2549, 2]),
    ] {
        assert_eq!(t.encode(s), ids, "{s:?}");
        assert_eq!(t.decode(&t.encode(s)), format!("<s>{s}</s>"), "{s:?}");
    }
}

/// OM-2: on the sample photos Florence-2 finds and describes what is
/// there (as the reference run found it), and the words select it.
#[test]
fn florence_finds_and_describes() {
    if !have(&ai::VISION) || !have(&ai::OBJECTS) {
        return;
    }
    use ai::florence::{Task, ask, words_mask};
    let load = |f: &str| {
        let bytes =
            std::fs::read(format!("{}/assets/samples/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        pixtorium::formats::load_bytes(&bytes, None).unwrap()
    };
    let house = load("bavarian_house.jpg");
    let t = std::time::Instant::now();
    let windows = ask(&house, Task::Ground("window")).unwrap().found;
    eprintln!("window: {windows:?} in {:?}", t.elapsed());
    assert!(windows.len() >= 3, "{windows:?}");
    let fire = load("campfire.jpg");
    let caption = ask(&fire, Task::Caption).unwrap().text;
    assert!(caption.to_lowercase().contains("fire"), "{caption}");
    let left = ask(&fire, Task::Ground("the person on the left"))
        .unwrap()
        .found;
    assert!(
        !left.is_empty() && left[0].rect[0] < fire.w as f32 * 0.1,
        "{left:?}"
    );
    let portrait = load("portrait_1.jpg");
    let earring = ask(&portrait, Task::Ground("earring")).unwrap().found;
    assert!(earring.iter().any(|f| f.rect[0] > 600.0), "{earring:?}");
    // The words select it: the earring on the right, not the face.
    let m = words_mask(&portrait, "the earring on the right").unwrap();
    let on = |x: usize, y: usize| m.data[y * m.w + x] > 127;
    assert!(!on(450, 700), "not the face");
    let selected = m.data.iter().filter(|v| **v > 127).count();
    assert!(
        selected > 2000 && selected < portrait.w * portrait.h / 10,
        "{selected} pixels"
    );
}

/// OM-3: on the sample portrait, Hair is the hair and not the face, Face
/// skin the face and not the hair, Clothes the red top; on the campfire
/// photo every person counts; a part that is not there is said.
#[test]
fn person_parts_select_hair_skin_and_clothes() {
    if !have(&ai::PARTS) {
        return;
    }
    use ai::parts::{Part, part_mask};
    let load = |f: &str| {
        let bytes =
            std::fs::read(format!("{}/assets/samples/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        pixtorium::formats::load_bytes(&bytes, None).unwrap()
    };
    let p = load("portrait_1.jpg");
    let on = |m: &Mask, x: usize, y: usize| m.data[y * m.w + x] > 127;
    let hair = part_mask(&p, Part::Hair).unwrap();
    assert!(on(&hair, 450, 150) && on(&hair, 120, 600) && !on(&hair, 450, 700));
    let face = part_mask(&p, Part::FaceSkin).unwrap();
    assert!(on(&face, 450, 700) && !on(&face, 450, 150));
    let top = part_mask(&p, Part::Clothes).unwrap();
    assert!(on(&top, 40, 1200) && !on(&top, 450, 700));
    let fire = load("campfire.jpg");
    let people = part_mask(&fire, Part::Person).unwrap();
    let share = people.data.iter().filter(|v| **v > 127).count() as f32 / (fire.w * fire.h) as f32;
    assert!(share > 0.15 && share < 0.8, "people cover {share}");
    // A picture with no one in it.
    let lawn = Image::new(200, 150, [60, 140, 60]);
    let e = part_mask(&lawn, Part::Hair).unwrap_err();
    assert!(e.contains("No hair found"), "{e}");
}

/// AS-101, AS-102: a model that does not take pictures is told them in
/// words by the finding models (the picture with its things and boxes, the
/// selection's area in a caption), and the removal of a thing selected by
/// words is checked by finding it again.
#[test]
fn a_model_that_does_not_see_is_told_the_pictures_in_words() {
    if !have(&ai::VISION) || !have(&ai::OBJECTS) || !have(&ai::INPAINT) {
        return;
    }
    use pixtorium::assistant::eyes::{IN_WORDS, has_pictures};
    use pixtorium::assistant::provider::{Provider, Reply, ToolCall, ToolDef, Turn};
    use serde_json::json;
    struct TextOnly {
        replies: Vec<Reply>,
        last: Vec<Turn>,
    }
    impl Provider for TextOnly {
        fn chat(&mut self, turns: &[Turn], _: &[ToolDef]) -> Result<Reply, String> {
            if has_pictures(turns) {
                return Err("500: image input is not supported".into());
            }
            self.last = turns.to_vec();
            Ok(if self.replies.is_empty() {
                Reply {
                    text: "Removed.".into(),
                    calls: vec![],
                    ..Default::default()
                }
            } else {
                self.replies.remove(0)
            })
        }
        fn describe(&self) -> String {
            "text only".into()
        }
    }
    let call = |name: &str, arguments: serde_json::Value| Reply {
        text: String::new(),
        calls: vec![ToolCall {
            id: format!("id-{name}"),
            name: name.into(),
            arguments,
        }],
        ..Default::default()
    };
    let bytes = std::fs::read(format!(
        "{}/assets/samples/campfire.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let fire = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let mut session = pixtorium::engine::Session::default();
    session.add(pixtorium::engine::Document::new(fire, None));
    let mut model = TextOnly {
        replies: vec![
            call("view_image", json!({"max_size": 800})),
            call(
                "select",
                json!({"shape": "words", "words": "the person on the left"}),
            ),
            call("apply", json!({"operation": "remove_object"})),
        ],
        last: vec![],
    };
    let mut history = Vec::new();
    let mut mcp = |body: &str| pixtorium::mcp::handle(&mut session, body);
    pixtorium::assistant::run(
        &mut model,
        &mut history,
        "remove the person on the left",
        &mut mcp,
        &mut |_| {},
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let words: Vec<&String> = model
        .last
        .iter()
        .filter_map(|t| match t {
            Turn::User(u) if u.contains(IN_WORDS) => Some(u),
            _ => None,
        })
        .collect();
    eprintln!("{words:#?}");
    assert!(words.len() >= 3, "the view, the selection, the check");
    let view = words[0].to_lowercase();
    assert!(view.contains("people") && view.contains("man ["), "{view}");
    assert!(words[1].contains("The selected area"), "{}", words[1]);
    assert!(
        words.iter().any(|w| w.contains("Finding it again")),
        "the check finds the person again"
    );
}

/// OM-4: a black-and-white copy of the sample portrait and of the mountain
/// lake are colored back: the face warm, the sky blue, the lightness the
/// photo's own.
#[test]
fn colorize_puts_back_natural_color() {
    if !have(&ai::COLORIZE) {
        return;
    }
    use ai::colorize::{apply, colors, lab};
    let load = |f: &str| {
        let bytes = std::fs::read(format!("{}/assets/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        pixtorium::formats::load_bytes(&bytes, None).unwrap()
    };
    let gray = |img: &Image| {
        let mut g = img.clone();
        for p in &mut g.px {
            let l = lab(*p)[0];
            *p = ai::colorize::srgb([l, 0.0, 0.0]);
        }
        g
    };
    // The mean a and b of a box.
    let mean_ab = |img: &Image, x0: usize, y0: usize, x1: usize, y1: usize| {
        let (mut a, mut b, mut n) = (0f32, 0f32, 0f32);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = lab(img.px[y * img.w + x]);
                a += c[1];
                b += c[2];
                n += 1.0;
            }
        }
        (a / n, b / n)
    };
    let portrait = gray(&load("samples/portrait_1.jpg"));
    let t = std::time::Instant::now();
    let c = colors(&portrait).unwrap();
    eprintln!("colors in {:?}", t.elapsed());
    let out = apply(&portrait, &c, 1.0, 1.0);
    let (a, b) = mean_ab(&out, 400, 650, 500, 750);
    assert!(a > 4.0 && b > 6.0, "the face is warm: a {a}, b {b}");
    // The lightness is the photo's own.
    for i in (0..out.px.len()).step_by(997) {
        assert!((lab(out.px[i])[0] - lab(portrait.px[i])[0]).abs() < 2.5);
    }
    let lake = gray(&load("sample.jpg"));
    let out = apply(&lake, &colors(&lake).unwrap(), 1.0, 1.0);
    let (_, b) = mean_ab(&out, lake.w / 4, 10, lake.w * 3 / 4, 60);
    assert!(b < -4.0, "the sky is blue: b {b}");
}

/// OM-5: the text on a photo (three lines drawn on the mountain lake, one
/// of them slanted) is found, read, and made a selection.
#[test]
fn text_is_found_read_and_selected() {
    if !have(&ai::TEXT) {
        return;
    }
    let bytes = std::fs::read(format!(
        "{}/tests/data/text_sign.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let img = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let t = std::time::Instant::now();
    let lines = ai::ocr::read(&img).unwrap();
    eprintln!("{} lines in {:?}", lines.len(), t.elapsed());
    // Within a few letters (the spaces count): ligatures like "ff" are
    // what it gets wrong.
    let close = |a: &str, b: &str| {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() {
            let mut prev = row[0];
            row[0] = i;
            for j in 1..=b.len() {
                let cur = row[j];
                row[j] = (prev + (a[i - 1] != b[j - 1]) as usize)
                    .min(row[j] + 1)
                    .min(row[j - 1] + 1);
                prev = cur;
            }
        }
        row[b.len()] <= 3
    };
    assert_eq!(lines.len(), 3, "{lines:?}");
    // In reading order.
    for (line, want) in lines.iter().zip([
        "OPEN 24 HOURS",
        "Fresh coffee and bread, 3.50",
        "Hello world 2026",
    ]) {
        assert!(close(&line.text, want), "{:?} for {want:?}", line.text);
        // The words are told apart (a space where the gap is a word's).
        let words = |t: &str| t.split_whitespace().count();
        assert!(
            words(&line.text) + 1 >= words(want),
            "{:?} for {want:?}",
            line.text
        );
        assert!(words(&line.text) > 1, "{:?} has spaces", line.text);
        assert!(line.score > 0.7, "{line:?}");
    }
    // Where they are: the first at the top left, the slanted one lower right.
    let [x, y, w, h] = lines[0].bounds();
    assert!(
        x < 120 && y < 140 && w > 300 && h < 140,
        "{:?}",
        lines[0].bounds()
    );
    assert!(lines[2].bounds()[0] > 600, "{:?}", lines[2].bounds());
    // The selection covers the letters and not the lake.
    let m = ai::ocr::text_mask(&img).unwrap();
    let on = |x: usize, y: usize| m.data[y * m.w + x] > 127;
    let [x, y, w, h] = lines[1].bounds();
    assert!(on(x as usize + w as usize / 2, y as usize + h as usize / 2));
    assert!(!on(700, 850) && !on(1300, 100));
    let share = m.data.iter().filter(|v| **v > 127).count() as f32 / m.data.len() as f32;
    assert!(share > 0.02 && share < 0.25, "{share}");
    // A picture with no text says so.
    let none = Image::new(200, 150, [90, 120, 160]);
    assert!(ai::ocr::text_mask(&none).unwrap_err().contains("No text"));
}

/// OM-5: Remove text takes the three lines off the photo (the lake behind
/// them filled in), leaves the rest as it was, and a selection limits it.
#[test]
fn remove_text_takes_the_text_out() {
    if !have(&ai::TEXT) || !have(&ai::LAMA) {
        return;
    }
    use pixtorium::engine::catalog::{Images, find, run};
    let bytes = std::fs::read(format!(
        "{}/tests/data/text_sign.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let img = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let op = find("remove_text").unwrap();
    // With a selection around the first line alone, only that line goes.
    let lines = ai::ocr::read(&img).unwrap();
    let [x, y, w, h] = lines[0].bounds();
    let mut sel = Mask::empty(img.w, img.h);
    for yy in (y - 20).max(0) as usize..((y + h + 20) as usize).min(img.h) {
        for xx in (x - 20).max(0) as usize..((x + w + 20) as usize).min(img.w) {
            sel.data[yy * img.w + xx] = 255;
        }
    }
    let t = std::time::Instant::now();
    let one = run(op, &Default::default(), &img, Some(&sel), &Images::new()).unwrap();
    eprintln!("one line removed in {:?}", t.elapsed());
    let left = ai::ocr::read(&one).unwrap();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.iter().all(|l| l.bounds()[1] > 150));
    // Everywhere: the text is gone, and the pictures far from it are as
    // they were.
    let all = run(op, &Default::default(), &img, None, &Images::new()).unwrap();
    assert!(ai::ocr::read(&all).unwrap().is_empty());
    let far = |p: (usize, usize)| img.get(p.0, p.1) == all.get(p.0, p.1);
    assert!(far((1300, 850)) && far((200, 800)) && far((900, 300)));
    // A picture with no text says so instead of changing.
    let none = Image::new(200, 150, [90, 120, 160]);
    let e = run(op, &Default::default(), &none, None, &Images::new()).unwrap_err();
    assert!(e.contains("No text"), "{e}");
}

/// OM-6: a curved page (lines of text bent by the paper) comes back flat:
/// its lines are rows again, so the rows' darkness profile is twice as
/// sharp; the result is at the size asked and keeps the page's shape.
#[test]
fn scan_document_flattens_a_curved_page() {
    if !have(&ai::UVDOC) {
        return;
    }
    use pixtorium::engine::catalog::{Images, find, run};
    let bytes = std::fs::read(format!(
        "{}/tests/data/warped_page.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let img = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    // How sharply the lines stand out: the spread of the rows' mean
    // darkness over its mean, in the middle columns.
    let sharpness = |im: &Image| {
        let (x0, x1) = (im.w / 4, im.w * 3 / 4);
        let rows: Vec<f32> = (im.h * 8 / 100..im.h * 92 / 100)
            .map(|y| {
                (x0..x1)
                    .map(|x| 255.0 - im.get(x, y).iter().map(|&v| v as f32).sum::<f32>() / 3.0)
                    .sum::<f32>()
                    / (x1 - x0) as f32
            })
            .collect();
        let mean = rows.iter().sum::<f32>() / rows.len() as f32;
        let var = rows.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / rows.len() as f32;
        var.sqrt() / mean
    };
    let t = std::time::Instant::now();
    let op = find("scan_document").unwrap();
    let flat = run(op, &Default::default(), &img, None, &Images::new()).unwrap();
    eprintln!("scanned in {:?}", t.elapsed());
    let (before, after) = (sharpness(&img), sharpness(&flat));
    eprintln!("sharpness {before} -> {after}");
    assert!(after > 1.6 * before, "{before} -> {after}");
    assert_eq!((flat.w, flat.h), (img.w, img.h), "no larger than the photo");
    // The longest side asked for.
    let mut p = serde_json::Map::new();
    p.insert("long_side".into(), 600.into());
    let small = run(op, &p, &img, None, &Images::new()).unwrap();
    assert_eq!(small.h, 600);
    assert!(small.w > 400 && small.w < 600, "{}", small.w);
    assert!(sharpness(&small) > 1.6 * before);
}

/// OM-6: through the engine, Scan document merges the layers into one
/// flattened page, one History step, and undo brings the layers back.
#[test]
fn scan_document_merges_the_layers_and_undoes() {
    if !have(&ai::UVDOC) {
        return;
    }
    use pixtorium::engine::Document;
    use pixtorium::engine::catalog::Images;
    let bytes = std::fs::read(format!(
        "{}/tests/data/warped_page.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let img = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let mut d = Document::new(img.clone(), None);
    d.apply(
        "scan_document",
        &Default::default(),
        &Images::new(),
        Default::default(),
    )
    .unwrap();
    assert_eq!(d.history.len(), 1);
    assert_eq!(d.history[0], "Scan document");
    assert_eq!(d.stack.layers.len(), 1);
    assert_ne!(d.stack.flattened(), img, "the page was flattened");
    d.undo();
    assert_eq!(d.stack.flattened(), img);
}

/// OM-13: Line drawing (AI) draws the portrait as lines on paper in both
/// styles (mostly paper, some real lines, at the picture's size), in the
/// colors asked, strength 0 changes nothing, and a selection is drawn alone.
#[test]
fn line_drawing_draws_the_portrait() {
    use pixtorium::engine::catalog;
    let bytes = std::fs::read(format!(
        "{}/assets/samples/portrait_1.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let photo = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let op = catalog::find("line_drawing").unwrap();
    let run = |style: &str, strength: i64, selection: Option<&Mask>| {
        let mut p = serde_json::Map::new();
        p.insert("style".into(), style.into());
        p.insert("strength".into(), strength.into());
        catalog::run(op, &p, &photo, selection, &catalog::Images::new())
    };
    assert_eq!(run("fine", 0, None).unwrap().px, photo.px);
    if !have(&ai::LINEART) {
        return;
    }
    let dark = |img: &Image| {
        let n = img.px.len();
        let lines = img.px.iter().filter(|p| p[0] < 160).count();
        let paper = img.px.iter().filter(|p| p[0] > 230).count();
        (lines as f32 / n as f32, paper as f32 / n as f32)
    };
    let mut share = vec![];
    for style in ["fine", "bold"] {
        let t = std::time::Instant::now();
        let out = run(style, 100, None).unwrap();
        eprintln!("{style} drawing in {:?}", t.elapsed());
        assert_eq!((out.w, out.h), (photo.w, photo.h));
        let (lines, paper) = dark(&out);
        assert!(paper > 0.6, "{style}: mostly paper ({paper})");
        assert!(lines > 0.01, "{style}: there are lines ({lines})");
        share.push(lines);
    }
    assert!(share[1] > share[0], "bold has heavier lines: {share:?}");
    // The colors asked for.
    let mut p = serde_json::Map::new();
    p.insert("ink".into(), serde_json::json!("#ffffff"));
    p.insert("paper".into(), serde_json::json!("#0000ff"));
    let blue = catalog::run(op, &p, &photo, None, &catalog::Images::new()).unwrap();
    let blues = blue.px.iter().filter(|p| p[2] > 200 && p[0] < 60).count();
    assert!(blues * 2 > blue.px.len(), "blue paper");
    // A selection is drawn alone.
    let mut part = Mask::empty(photo.w, photo.h);
    for y in 200..400 {
        for x in 200..400 {
            part.data[y * photo.w + x] = 255;
        }
    }
    let out = run("fine", 100, Some(&part)).unwrap();
    assert_ne!(out.get(300, 300), photo.get(300, 300), "inside is drawn");
    assert_eq!(out.get(10, 10), photo.get(10, 10), "outside is untouched");
}

/// OM-14: the local effects (Denoise, the fine Line drawing) made for a
/// square only give what the whole picture's run gives there, up to the
/// model's own edge effects.
#[test]
fn a_local_effect_made_for_a_square_matches_the_whole_picture() {
    use pixtorium::core::Rect;
    use pixtorium::engine::catalog;
    if !have(&ai::DENOISE) || !have(&ai::LINEART) {
        return;
    }
    let bytes = std::fs::read(format!(
        "{}/assets/samples/portrait_1.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let photo = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let square = Rect {
        x: 256,
        y: 512,
        w: 256,
        h: 256,
    };
    for (name, tolerance) in [("denoise", 3.0), ("line_drawing", 12.0)] {
        let op = catalog::find(name).unwrap();
        let mut p = serde_json::Map::new();
        p.insert("strength".into(), 100.into());
        assert!(catalog::is_local(op, &p), "{name}");
        let t = std::time::Instant::now();
        let part = catalog::local_region(op, &p, &photo, square).unwrap();
        eprintln!("{name}: one square in {:?}", t.elapsed());
        assert_eq!((part.w, part.h), (256, 256));
        let whole = catalog::run(op, &p, &photo, None, &catalog::Images::new()).unwrap();
        let mut diff = 0u64;
        for y in 0..square.h {
            for x in 0..square.w {
                let (a, b) = (part.get(x, y), whole.get(square.x + x, square.y + y));
                diff += (0..3).map(|c| a[c].abs_diff(b[c]) as u64).sum::<u64>();
            }
        }
        let mean = diff as f64 / (square.w * square.h * 3) as f64;
        assert!(mean < tolerance, "{name}: mean difference {mean}");
    }
    // The bold style and Colorize are global: not made a square at a time.
    let mut bold = serde_json::Map::new();
    bold.insert("style".into(), "bold".into());
    assert!(!catalog::is_local(
        catalog::find("line_drawing").unwrap(),
        &bold
    ));
    assert!(!catalog::is_local(
        catalog::find("colorize_ai").unwrap(),
        &serde_json::Map::new()
    ));
}

/// OM-21: Outline (AI) draws a ball on a lawn as a ring of ink on paper
/// (no lines on the flat parts, none along the picture's borders), more
/// detail draws more, a larger thickness draws thicker lines, strength 0
/// changes nothing, and a selection is drawn alone.
#[test]
fn outline_draws_the_edges() {
    use pixtorium::engine::catalog;
    let (img, ball) = scene();
    // A flat picture with one square: the square's border and nothing else.
    let mut square = Image::new(200, 160, [230, 230, 230]);
    for y in 50..110 {
        for x in 60..140 {
            square.set(x, y, [30, 60, 140]);
        }
    }
    let op = catalog::find("outline_ai").unwrap();
    let run = |img: &Image, k: &str, v: i64, selection: Option<&Mask>| {
        let mut p = serde_json::Map::new();
        p.insert(k.into(), v.into());
        catalog::run(op, &p, img, selection, &catalog::Images::new())
    };
    assert_eq!(run(&img, "strength", 0, None).unwrap().px, img.px);
    if !have(&ai::OUTLINE) {
        return;
    }
    let dark = |img: &Image| img.px.iter().filter(|p| p[0] < 128).count();
    let t = std::time::Instant::now();
    let out = run(&square, "detail", 50, None).unwrap();
    eprintln!("outline of 0.03 megapixel in {:?}", t.elapsed());
    assert_eq!((out.w, out.h), (square.w, square.h));
    let ink = dark(&out);
    assert!(ink > 100 && ink < 1500, "a ring of ink ({ink})");
    assert!(
        out.row(0).iter().all(|p| p[0] > 200),
        "no line along the picture's border"
    );
    assert!(out.get(100, 80)[0] > 200, "the flat inside is paper");
    // The line is near the square's border.
    let near = |x: usize, y: usize| {
        let (dx, dy) = (
            (x as f32 - 100.0).abs() - 40.0,
            (y as f32 - 80.0).abs() - 30.0,
        );
        dx.max(dy).abs() < 8.0
    };
    let off = (0..out.h)
        .flat_map(|y| (0..out.w).map(move |x| (x, y)))
        .filter(|&(x, y)| out.get(x, y)[0] < 128 && !near(x, y))
        .count();
    assert!(off * 20 < ink, "ink away from the border: {off} of {ink}");
    // More thickness draws thicker lines.
    let thick = dark(&run(&square, "thickness", 100, None).unwrap());
    assert!(thick > ink * 2, "thicker: {thick} against {ink}");
    // More detail draws at least as much on a textured picture.
    let few = dark(&run(&img, "detail", 10, None).unwrap());
    let many = dark(&run(&img, "detail", 90, None).unwrap());
    assert!(many >= few && many > 0, "detail: {few} then {many}");
    // The colors asked for.
    let mut p = serde_json::Map::new();
    p.insert("ink".into(), serde_json::json!("#ffffff"));
    p.insert("paper".into(), serde_json::json!("#0000ff"));
    let blue = catalog::run(op, &p, &square, None, &catalog::Images::new()).unwrap();
    let blues = blue.px.iter().filter(|p| p[2] > 200 && p[0] < 60).count();
    assert!(blues * 2 > blue.px.len(), "blue paper");
    // A selection is drawn alone; the rest is the picture.
    let mut part = Mask::empty(square.w, square.h);
    for y in 0..square.h {
        for x in 0..100 {
            part.data[y * square.w + x] = 255;
        }
    }
    let half = run(&square, "detail", 50, Some(&part)).unwrap();
    assert_eq!(half.get(150, 80), square.get(150, 80));
    assert_eq!(half.get(120, 50), square.get(120, 50));
    let inside = (0..square.h)
        .flat_map(|y| (0..100).map(move |x| (x, y)))
        .filter(|&(x, y)| half.get(x, y)[0] < 128 && square.get(x, y)[0] > 128)
        .count();
    assert!(inside > 50, "the selection has its lines ({inside})");
    // The ball's own ring is found in the lawn scene.
    let full = run(&img, "detail", 50, None).unwrap();
    let ring = (0..full.h)
        .flat_map(|y| (0..full.w).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let d = ((x as f32 - 160.0).powi(2) + (y as f32 - 120.0).powi(2)).sqrt();
            full.get(x, y)[0] < 128 && (d - 60.0).abs() < 6.0
        })
        .count();
    assert!(ring > 150, "the ball's ring: {ring}");
    let _ = ball;
}

/// OM-21: the same outline made in squares equals the whole picture's in
/// the middle of each (the brush and a selection read context).
#[test]
fn outline_in_a_region_matches_the_whole() {
    use pixtorium::core::Rect;
    use pixtorium::engine::develop;
    let (img, _) = scene();
    if !have(&ai::OUTLINE) {
        return;
    }
    let whole =
        develop::outline_region(&img, img.rect(), 0.5, 0.0, [0, 0, 0], [255, 255, 255], 1.0)
            .unwrap();
    let roi = Rect {
        x: 100,
        y: 40,
        w: 120,
        h: 120,
    };
    let part =
        develop::outline_region(&img, roi, 0.5, 0.0, [0, 0, 0], [255, 255, 255], 1.0).unwrap();
    // Lines may sit a pixel or two apart (the region is read at its own
    // grid); each line pixel of one has a line pixel of the other near it.
    let near = |ax: usize, ay: usize, b: &Image| {
        (ay.saturating_sub(3)..(ay + 4).min(b.h))
            .any(|y| (ax.saturating_sub(3)..(ax + 4).min(b.w)).any(|x| b.get(x, y)[0] < 128))
    };
    let (mut ink, mut lost) = (0, 0);
    for y in 0..roi.h {
        for x in 0..roi.w {
            if part.get(x, y)[0] < 128 {
                ink += 1;
                let (wx, wy) = (roi.x + x, roi.y + y);
                if !near(wx, wy, &whole) {
                    lost += 1;
                }
            }
        }
    }
    assert!(ink > 50, "the region has lines ({ink})");
    assert!(
        lost * 10 < ink,
        "{lost} of {ink} line pixels are not in the whole"
    );
}

/// OM-22: Cartoon portrait (AI) draws the sample portraits in each style
/// (the face with the head network, one face each), a picture with no face
/// whole, mixes by strength and draws a selection alone.
#[test]
fn cartoon_portrait_draws_each_style() {
    use pixtorium::engine::catalog;
    let load = |f: &str| {
        let bytes = std::fs::read(format!(
            "{}/assets/samples/{f}.jpg",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        pixtorium::formats::load_bytes(&bytes, None).unwrap()
    };
    let op = catalog::find("cartoon_portrait").unwrap();
    let run = |img: &Image, style: &str, strength: i64, selection: Option<&Mask>| {
        let mut p = serde_json::Map::new();
        p.insert("style".into(), style.into());
        p.insert("strength".into(), strength.into());
        catalog::run(op, &p, img, selection, &catalog::Images::new())
    };
    let portrait = load("portrait_1");
    assert_eq!(run(&portrait, "anime", 0, None).unwrap().px, portrait.px);
    let mean_diff = |a: &Image, b: &Image| {
        let s: u64 =
            a.px.iter()
                .zip(&b.px)
                .map(|(p, q)| (0..3).map(|c| p[c].abs_diff(q[c]) as u64).sum::<u64>())
                .sum();
        s as f64 / (a.px.len() * 3) as f64
    };
    for style in ai::cartoon::STYLES.iter() {
        if !have(style.spec) {
            continue;
        }
        for pic in ["portrait_1", "portrait_2"] {
            let img = load(pic);
            let t = std::time::Instant::now();
            let (out, report) = ai::cartoon::draw_reported(&img, style).unwrap();
            eprintln!(
                "{pic} {}: {:?}, {} face",
                style.id,
                t.elapsed(),
                report.faces
            );
            assert_eq!((out.w, out.h), (img.w, img.h));
            assert_eq!(report.faces, 1, "{pic} {}", style.id);
            let d = mean_diff(&out, &img);
            assert!(d > 6.0, "{pic} {}: drawn, not copied ({d})", style.id);
            if style.id == "sketch" {
                // Pencil on paper: nearly no color.
                let tint: u64 = out.px.iter().map(|p| p[0].abs_diff(p[2]) as u64).sum();
                assert!(
                    (tint as f64 / out.px.len() as f64) < 12.0,
                    "{pic}: sketch is gray"
                );
            }
        }
    }
    if !have(&ai::CARTOON_ANIME) {
        return;
    }
    // A picture with no face is drawn whole.
    let house = load("bavarian_house");
    let (out, report) =
        ai::cartoon::draw_reported(&house, ai::cartoon::style("anime").unwrap()).unwrap();
    assert_eq!(report.faces, 0);
    assert_eq!((out.w, out.h), (house.w, house.h));
    assert!(mean_diff(&out, &house) > 6.0);
    // Strength mixes: halfway is between the picture and the drawing.
    let full = run(&portrait, "anime", 100, None).unwrap();
    let half = run(&portrait, "anime", 50, None).unwrap();
    let (a, b) = (mean_diff(&half, &portrait), mean_diff(&full, &portrait));
    assert!(a > b * 0.35 && a < b * 0.65, "half {a} of full {b}");
    // A selection is drawn alone.
    let mut part = Mask::empty(portrait.w, portrait.h);
    for y in 600..900 {
        for x in 300..600 {
            part.data[y * portrait.w + x] = 255;
        }
    }
    let some = run(&portrait, "anime", 100, Some(&part)).unwrap();
    assert_eq!(some.get(10, 10), portrait.get(10, 10));
    assert_ne!(some.get(450, 700), portrait.get(450, 700));
    assert_eq!(some.get(450, 700), full.get(450, 700));
}

/// UX-392: the passport photo of a portrait has the standard's exact size,
/// is white around the person, and the face finder finds the head where the
/// plan put it: centered, eyes level, the chin at its place.
#[test]
fn a_passport_photo_puts_the_head_where_the_standard_asks() {
    use pixtorium::ai::passport;
    if !have(&ai::FACES) || !have(&ai::SUBJECT) {
        return;
    }
    let bytes = std::fs::read(format!(
        "{}/assets/samples/portrait_2.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let shot = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    // The portrait smaller, on a gray wall with room around it: a snapshot,
    // not a close-up.
    let small = pixtorium::ops::transform::resize(&shot, shot.w * 6 / 10, shot.h * 6 / 10);
    let mut img = Image::new(shot.w * 2, shot.h * 2, [120, 130, 140]);
    let (ox, oy) = ((img.w - small.w) / 2, img.h - small.h - shot.h / 10);
    for y in 0..small.h {
        for x in 0..small.w {
            img.set(ox + x, oy + y, small.get(x, y));
        }
    }
    let (w, h) = (600usize, 771usize);
    let out = passport::make(&img, 1, (w, h), true).unwrap();
    if let Some(dir) = std::env::var_os("PIXTORIUM_DUMP") {
        let p = std::path::Path::new(&dir).join("passport.png");
        pixtorium::formats::save(&p, &out, None).unwrap();
    }
    assert_eq!((out.w, out.h), (w, h));
    // White around the person: beside the neck, where the sample has its
    // old backdrop.
    for (x, y) in [(w - 20, 600), (w - 40, 540)] {
        let p = out.get(x, y);
        assert!(p.iter().all(|&v| v > 235), "white at ({x}, {y}): {p:?}");
    }
    // And the person stays: the middle of the face is not white.
    assert!(out.get(w / 2, 400).iter().any(|&v| v < 235));
    // The face in the result.
    let faces = pixtorium::ai::faces::find(&out).unwrap();
    assert_eq!(faces.len(), 1, "one face in the passport photo");
    let f = &faces[0];
    let (re, le) = (f.eye(false), f.eye(true));
    assert!(
        ((re[0] + le[0]) / 2.0 - w as f32 / 2.0).abs() < 0.03 * w as f32,
        "centered: {re:?} {le:?}"
    );
    assert!((re[1] - le[1]).abs() < 0.02 * h as f32, "eyes level");
    // The chin where the plan puts it: 46 % + half the head's 74 % down.
    let chin = f.at(152)[1] / h as f32;
    assert!((chin - 0.83).abs() < 0.05, "chin at {chin}");
    // Without white, no mask is used: the picture's own surroundings stay.
    let plain = passport::make(&img, 1, (w, h), false).unwrap();
    assert_eq!((plain.w, plain.h), (w, h));
}

/// #530: Fine edges keep hair as soft alpha (more in-between values on a
/// portrait) and find every person in a group, where the usual model finds
/// the two in front.
#[test]
fn fine_edges_cut_out_soft_hair_and_every_person() {
    use pixtorium::ai::{subject_mask, subject_mask_fine};
    if !have(&ai::SUBJECT) || !have(&ai::MATTING) {
        return;
    }
    let load = |f: &str| {
        let bytes = std::fs::read(format!(
            "{}/assets/samples/{f}.jpg",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        pixtorium::formats::load_bytes(&bytes, None).unwrap()
    };
    let soft = |m: &Mask| m.data.iter().filter(|&&v| (16..240).contains(&v)).count();
    let area = |m: &Mask| m.data.iter().filter(|&&v| v > 128).count();
    let p = load("portrait_1");
    let (lite, fine) = (subject_mask(&p).unwrap(), subject_mask_fine(&p).unwrap());
    assert_eq!((fine.w, fine.h), (p.w, p.h));
    assert!(
        soft(&fine) > soft(&lite),
        "soft hair: {} vs {}",
        soft(&fine),
        soft(&lite)
    );
    let g = load("campfire");
    let (lite, fine) = (subject_mask(&g).unwrap(), subject_mask_fine(&g).unwrap());
    assert!(
        area(&fine) * 10 > area(&lite) * 13,
        "everyone: {} vs {}",
        area(&fine),
        area(&lite)
    );
}

/// OM-23: every style that is downloaded paints the portrait in its own
/// look: the picture's size, its shapes kept (lightness correlates with the
/// photograph's), its colors changed, a selection painted alone, strength 0
/// leaves the picture, and the styles differ from each other.
#[test]
fn every_style_paints_the_portrait() {
    use pixtorium::engine::catalog;
    let bytes = std::fs::read(format!(
        "{}/assets/samples/portrait_1.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let photo = pixtorium::formats::load_bytes(&bytes, None).unwrap();
    let op = catalog::find("styles_ai").unwrap();
    let run = |style: &str, strength: i64, selection: Option<&Mask>| {
        let mut p = serde_json::Map::new();
        p.insert("style".into(), style.into());
        p.insert("strength".into(), strength.into());
        catalog::run(op, &p, &photo, selection, &catalog::Images::new())
    };
    assert_eq!(run("hokusai", 0, None).unwrap().px, photo.px);
    let luma = |p: &[u8; 3]| 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
    // The correlation of two pictures' lightness at a coarse grid.
    let correlation = |a: &Image, b: &Image| {
        let (mut sa, mut sb, mut saa, mut sbb, mut sab, mut n) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for y in (0..a.h).step_by(8) {
            for x in (0..a.w).step_by(8) {
                let (u, v) = (luma(&a.get(x, y)), luma(&b.get(x, y)));
                sa += u;
                sb += v;
                saa += u * u;
                sbb += v * v;
                sab += u * v;
                n += 1.0;
            }
        }
        let (ma, mb) = (sa / n, sb / n);
        (sab / n - ma * mb) / ((saa / n - ma * ma).sqrt() * (sbb / n - mb * mb).sqrt())
    };
    let mut made: Vec<(&str, Image)> = vec![];
    for style in pixtorium::ai::styles::STYLES {
        if !have(style.spec) {
            continue;
        }
        let t = std::time::Instant::now();
        let out = run(style.id, 100, None).unwrap();
        eprintln!("{}: painted in {:?}", style.id, t.elapsed());
        assert_eq!((out.w, out.h), (photo.w, photo.h));
        let c = correlation(&photo, &out);
        assert!(c > 0.3, "{}: the picture's shapes are kept ({c})", style.id);
        let changed = out
            .px
            .iter()
            .zip(&photo.px)
            .filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 24))
            .count();
        assert!(changed * 2 > out.px.len(), "{}: it is painted", style.id);
        made.push((style.id, out));
    }
    for (i, (a, x)) in made.iter().enumerate() {
        for (b, y) in &made[i + 1..] {
            let diff: u64 =
                x.px.iter()
                    .zip(&y.px)
                    .step_by(7)
                    .map(|(p, q)| (0..3).map(|k| p[k].abs_diff(q[k]) as u64).sum::<u64>())
                    .sum();
            assert!(diff > 0, "{a} and {b} look alike");
        }
    }
    // A selection is painted alone, and half strength is in between.
    let Some(style) = pixtorium::ai::styles::STYLES
        .iter()
        .find(|s| ai::ready(s.spec))
    else {
        return;
    };
    let mut part = Mask::empty(photo.w, photo.h);
    for y in 200..400 {
        for x in 200..400 {
            part.data[y * photo.w + x] = 255;
        }
    }
    let out = run(style.id, 100, Some(&part)).unwrap();
    assert_ne!(out.get(300, 300), photo.get(300, 300), "inside is painted");
    assert_eq!(out.get(10, 10), photo.get(10, 10), "outside is untouched");
    let full = run(style.id, 100, None).unwrap().get(300, 300);
    let half = run(style.id, 50, None).unwrap().get(300, 300);
    let own = photo.get(300, 300);
    for k in 0..3 {
        let mid = (own[k] as i32 + full[k] as i32) / 2;
        assert!(
            (half[k] as i32 - mid).abs() <= 1,
            "half way: {own:?} {half:?} {full:?}"
        );
    }
}

/// OM-23: a large picture is painted at the network's size and the painting
/// enlarged, so the result has the picture's size and the time does not
/// grow with it.
#[test]
fn a_large_picture_is_painted_at_the_networks_size() {
    use pixtorium::ai::styles;
    let Some(style) = styles::STYLES.iter().find(|s| ai::ready(s.spec)) else {
        if std::env::var_os("PIXTORIUM_REQUIRE_MODELS").is_some() {
            panic!("no style is downloaded");
        }
        eprintln!("skipped: no style is downloaded");
        return;
    };
    let (w, h) = (3000, 2000);
    let mut img = Image::new(w, h, [0, 0, 0]);
    for y in 0..h {
        for x in 0..w {
            img.set(x, y, [(x * 255 / w) as u8, (y * 255 / h) as u8, 128]);
        }
    }
    let t = std::time::Instant::now();
    let out = styles::paint(&img, style.id).unwrap();
    eprintln!("{} MP painted in {:?}", w * h / 1_000_000, t.elapsed());
    assert_eq!((out.w, out.h), (w, h));
}
