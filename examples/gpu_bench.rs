//! The picture kept on the card against the processor: blur at 2 and 24
//! megapixels, with the picture resident (compute only) and with the trip
//! there and back: `cargo run --release --example gpu_bench`.
use pixtorium::core::{Image, Rect};
use pixtorium::gpu::compute::Compute;
use std::time::Instant;

fn photo(w: usize, h: usize) -> Image {
    let mut img = Image::new(w, h, [0; 3]);
    for (i, p) in img.px.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let n = ((x * 7 + y * 13) % 17) as u8;
        *p = [(x * 255 / w) as u8 ^ n, (y * 255 / h) as u8, n * 9];
    }
    img
}

fn main() {
    let Some(gpu) = Compute::headless() else {
        println!("no graphics card that computes");
        return;
    };
    for mp in [2.0f64, 24.0] {
        let w = ((mp * 1e6 * 1.5).sqrt()) as usize;
        let h = (w as f64 / 1.5) as usize;
        if !gpu.fits(w, h) {
            println!("{mp} MP does not fit on the card");
            continue;
        }
        let img = photo(w, h);
        let rect = Rect { x: 0, y: 0, w, h };
        for sigma in [3.0f32, 12.0] {
            let t = Instant::now();
            let cpu = pixtorium::ops::filters::gaussian_blur(&img, rect, sigma);
            let cpu_ms = t.elapsed().as_secs_f64() * 1e3;
            drop(cpu);
            let resident = gpu.upload(&img);
            gpu.finish(); // warm up
            let mut best = f64::MAX;
            for _ in 0..5 {
                let t = Instant::now();
                let out = gpu.gaussian_blur(&resident, sigma);
                gpu.finish();
                std::hint::black_box(out);
                best = best.min(t.elapsed().as_secs_f64() * 1e3);
            }
            let t = Instant::now();
            let up = gpu.upload(&img);
            let out = gpu.gaussian_blur(&up, sigma);
            let back = gpu.download(&out);
            let trip = t.elapsed().as_secs_f64() * 1e3;
            std::hint::black_box(back);
            println!(
                "{mp} MP sigma {sigma}: processor {cpu_ms:.1} ms | card, resident {best:.2} ms | with upload and download {trip:.1} ms"
            );
        }
    }
}
