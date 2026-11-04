//! Makes the pictures of the "Paint with any effect" page's comparison
//! (site/img/paint-before.jpg, paint-after.jpg) from a sample photo: the
//! photo reduced to 1200 pixels across, and the same picture painted with
//! Stroke painting at its defaults.
//!
//!   cargo run --release --example paint_site_images -- assets/samples/bavarian_house.jpg site/img
//!
//! The slider (site/compare.js) puts the second over the first.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (src, dir) = (&args[1], &args[2]);
    let photo = pixtorium::formats::load(std::path::Path::new(src)).expect("open the sample");
    let h = (photo.h as f32 * 1200.0 / photo.w as f32).round() as usize;
    let small = pixtorium::ops::transform::resize(&photo, 1200, h);
    // The brush radii follow the picture's size by themselves (the largest
    // from it, the smallest scaled to the 1200 px picture).
    let params = pixtorium::ops::stroke_paint::Params {
        smallest: 2,
        ..Default::default()
    };
    let painted = pixtorium::ops::stroke_paint::stroke_paint(&small, small.rect(), &params);
    for (im, name) in [(&small, "paint-before.jpg"), (&painted, "paint-after.jpg")] {
        let b = pixtorium::formats::encode_jpeg(im, 84).expect("encode");
        std::fs::write(format!("{dir}/{name}"), &b).unwrap();
        eprintln!("{name}: {}x{}, {} KB", im.w, im.h, b.len() / 1024);
    }
}
