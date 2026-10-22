//! Plain 4x resize next to AI 4x enlargement: `-- in.png out.png`
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = pixtorium::formats::load(std::path::Path::new(&a[1])).unwrap();
    let t = std::time::Instant::now();
    let ai = pixtorium::ai::upscale(&img, 4).unwrap();
    println!("AI 4x of {}x{}: {:?}", img.w, img.h, t.elapsed());
    let plain = pixtorium::ops::transform::resize(&img, img.w * 4, img.h * 4);
    let mut sheet = pixtorium::core::Image::new(ai.w * 2, ai.h, [0, 0, 0]);
    for y in 0..ai.h {
        for x in 0..ai.w {
            sheet.set(x, y, plain.get(x, y));
            sheet.set(ai.w + x, y, ai.get(x, y));
        }
    }
    pixtorium::formats::save(std::path::Path::new(&a[2]), &sheet, None).unwrap();
}
