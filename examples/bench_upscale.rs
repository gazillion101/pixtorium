//! Times Enlarge (AI): `bench_upscale PICTURE FACTOR [SIDE]` (the picture
//! cut to SIDE pixels first).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut img = pixtorium::formats::load(std::path::Path::new(&a[1])).unwrap();
    let factor: usize = a[2].parse().unwrap();
    if let Some(side) = a.get(3).and_then(|s| s.parse::<usize>().ok()) {
        img = img.crop(pixtorium::core::Rect {
            x: 0,
            y: 0,
            w: side.min(img.w),
            h: side.min(img.h),
        });
    }
    for k in 0..2 {
        let t = std::time::Instant::now();
        let big = pixtorium::ai::upscale(&img, factor).unwrap();
        println!(
            "run {k}: {}x{} -> {}x{} in {:?}",
            img.w,
            img.h,
            big.w,
            big.h,
            t.elapsed()
        );
    }
}
