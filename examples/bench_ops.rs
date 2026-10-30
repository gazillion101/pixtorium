//! Times every pixel operation at its default settings on a synthetic
//! photo: `cargo run --release --example bench_ops -- [--mp 2] [--only name,name] [--runs 3]`
//! One line per operation: name, milliseconds (best of the runs), ns per pixel.
use pixtorium::core::{Image, LcgRand};
use pixtorium::engine::catalog::{self, Kind, Reach};
use std::time::Instant;

fn photo(w: usize, h: usize) -> Image {
    // Smooth gradients, edges and noise, a bit like a photograph.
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

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| {
        a.iter()
            .position(|x| x == k)
            .and_then(|i| a.get(i + 1))
            .cloned()
    };
    let mp: f64 = arg("--mp").and_then(|v| v.parse().ok()).unwrap_or(2.0);
    let runs: usize = arg("--runs").and_then(|v| v.parse().ok()).unwrap_or(3);
    let only: Vec<String> = arg("--only")
        .map(|v| v.split(',').map(String::from).collect())
        .unwrap_or_default();
    let w = ((mp * 1e6 * 1.5).sqrt()) as usize;
    let h = (w as f64 / 1.5) as usize;
    let img = photo(w, h);
    println!(
        "# {w} x {h} = {:.1} MP, {} threads",
        (w * h) as f64 / 1e6,
        rayon::current_num_threads()
    );
    for op in catalog::all() {
        if op.reach != Reach::Pixels
            || (!only.is_empty() && !only.iter().any(|n| n == op.name))
            || op
                .params
                .iter()
                .any(|p| matches!(p.kind, Kind::Image | Kind::Points { .. }))
            || matches!(
                op.name,
                "denoise" | "upscale" | "remove_object" | "heal" | "lens_blur"
            )
        {
            continue;
        }
        let params = catalog_defaults(op);
        let mut best = f64::MAX;
        let mut failed = None;
        for _ in 0..runs {
            let t = Instant::now();
            match catalog::run(op, &params, &img, None, &catalog::Images::new()) {
                Ok(_) => best = best.min(t.elapsed().as_secs_f64() * 1000.0),
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        match failed {
            Some(e) => println!(
                "{}\tERR\t{}",
                op.name,
                e.chars().take(40).collect::<String>()
            ),
            None => println!(
                "{}\t{:.1}\t{:.1}",
                op.name,
                best,
                best * 1e6 / (w * h) as f64
            ),
        }
    }
}

fn catalog_defaults(op: &catalog::Operation) -> serde_json::Map<String, serde_json::Value> {
    use serde_json::json;
    let mut m = serde_json::Map::new();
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
