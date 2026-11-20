//! OM-19: the on-device models give the same answers on the graphics card as
//! on the processor, and the times are recorded. Needs a build with a
//! graphics-card provider (`--features gpu-cuda`, `gpu-directml` or
//! `gpu-coreml`) and the models downloaded; otherwise skipped. Where the card
//! cannot be used the test still checks that the model runs on the processor;
//! PIXTORIUM_REQUIRE_GPU=1 makes that a failure. A separate file: the device
//! is process-wide.
//!
//! On Linux with CUDA (OM-32): ONNX Runtime 1.26 and the CUDA 12 libraries
//! come from the graphics card pack (`scripts/gpu_pack.sh`, beside the models
//! as `gpu-cuda12/`); a driver for CUDA 12 (525 or later), and some 2 GB
//! free on the card.

#![cfg(not(target_arch = "wasm32"))]

use std::time::Instant;

use pixtorium::ai::{self, device};
use pixtorium::core::{Image, Mask};

fn scene() -> Image {
    let (w, h) = (640, 480);
    let mut img = Image::new(w, h, [0, 0, 0]);
    for y in 0..h {
        for x in 0..w {
            let t = ((x * 7 + y * 13) % 17) as u8;
            img.set(x, y, [40 + t, 120 + 2 * t, 40 + t]);
            let (dx, dy) = (x as f32 - 320.0, y as f32 - 240.0);
            if dx * dx + dy * dy < 120.0 * 120.0 {
                img.set(x, y, [(200.0 - dy / 2.0) as u8, 30, 30]);
            }
        }
    }
    img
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
fn the_card_matches_the_processor() {
    let required = std::env::var_os("PIXTORIUM_REQUIRE_MODELS").is_some();
    if !device::compiled().is_empty() && !ai::ready(&ai::SUBJECT) {
        assert!(!required, "the model is not downloaded");
    }
    if device::compiled().is_empty() || !ai::ready(&ai::SUBJECT) {
        eprintln!(
            "skipped: no graphics-card provider in this build, or the model is not downloaded"
        );
        return;
    }
    let img = scene();

    device::set_wanted(false);
    let t = Instant::now();
    let cpu = ai::subject_mask(&img).unwrap();
    let cpu_first = t.elapsed();
    assert_eq!(device::active(), None);

    // Asking for the card never breaks the model: where the card cannot be
    // used (no runtime, an old driver), it runs on the processor.
    device::set_wanted(true);
    let t = Instant::now();
    let gpu = ai::subject_mask(&img).unwrap();
    let gpu_first = t.elapsed();
    let t = Instant::now();
    ai::subject_mask(&img).unwrap();
    let gpu_again = t.elapsed();
    let on_card = device::active();
    eprintln!(
        "subject: processor {cpu_first:?}; asked for the card ({on_card:?}, {:?}) first {gpu_first:?}, again {gpu_again:?}",
        device::last_failure().map(|f| f.chars().take(200).collect::<String>())
    );
    if std::env::var_os("PIXTORIUM_REQUIRE_GPU").is_some() {
        assert!(
            on_card.is_some(),
            "the card could not be used: {:?}",
            device::last_failure()
        );
    }
    let same = iou(&cpu, &gpu);
    assert!(same > 0.95, "the card and the processor differ: IoU {same}");

    // Turning it off goes back to the processor.
    device::set_wanted(false);
    ai::subject_mask(&img).unwrap();
    assert_eq!(device::active(), None);
}
