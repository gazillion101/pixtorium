//! Where an operation spends its time: samples the running program and
//! prints the functions with the most samples (their own time, then with
//! their callees): `cargo run --release --example profile_op -- name [seconds] [mp]`
//! (build with CARGO_PROFILE_RELEASE_DEBUG=1 for names; RAYON_NUM_THREADS=1 for one thread).
use pixtorium::core::{Image, LcgRand};
use pixtorium::engine::catalog::{self, Kind};
use std::collections::HashMap;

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

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let op = catalog::find(&a[1]).expect("operation");
    let secs: f64 = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(4.0);
    let mp: f64 = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(2.0);
    let w = ((mp * 1e6 * 1.5).sqrt()) as usize;
    let img = photo(w, (w as f64 / 1.5) as usize);
    let mut params = serde_json::Map::new();
    for p in op.params {
        use serde_json::json;
        let v = match p.kind {
            Kind::Int { default, .. } => json!(default),
            Kind::Float { default, .. } => json!(default),
            Kind::Color { default } => json!(catalog::to_hex(default)),
            Kind::Choice { default, .. } => json!(default),
            Kind::Bool { default } => json!(default),
            _ => continue,
        };
        params.insert(p.name.into(), v);
    }
    if let Some(extra) = a.get(4) {
        let e: serde_json::Value = serde_json::from_str(extra).unwrap();
        params.extend(e.as_object().unwrap().clone());
    }
    let guard = pprof::ProfilerGuardBuilder::default()
        .frequency(1000)
        .blocklist(&["libc", "libgcc", "pthread", "vdso"])
        .build()
        .unwrap();
    let t = std::time::Instant::now();
    let mut runs = 0;
    while t.elapsed().as_secs_f64() < secs {
        catalog::run(op, &params, &img, None, &catalog::Images::new()).unwrap();
        runs += 1;
    }
    println!(
        "{} runs, {:.0} ms each",
        runs,
        t.elapsed().as_secs_f64() * 1000.0 / runs as f64
    );
    let report = guard.report().build().unwrap();
    let (mut own, mut total): (HashMap<String, isize>, HashMap<String, isize>) = Default::default();
    let mut n = 0;
    for (frames, count) in &report.data {
        n += count;
        let names: Vec<String> = frames
            .frames
            .iter()
            .map(|f| f.first().map(|s| s.name()).unwrap_or_default())
            .collect();
        if let Some(leaf) = names.first() {
            *own.entry(leaf.clone()).or_default() += count;
        }
        let mut seen = std::collections::HashSet::new();
        for nm in names {
            if seen.insert(nm.clone()) {
                *total.entry(nm).or_default() += count;
            }
        }
    }
    let show = |title: &str, m: &HashMap<String, isize>| {
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by_key(|x| -*x.1);
        println!("-- {title} ({n} samples)");
        for (k, c) in v.into_iter().take(12) {
            let name: String = k.chars().take(110).collect();
            println!("{:5.1}%  {name}", *c as f64 * 100.0 / n.max(1) as f64);
        }
    };
    show("own time", &own);
    show("with callees", &total);
}
