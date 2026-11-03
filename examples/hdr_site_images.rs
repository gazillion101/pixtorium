//! Makes the HDR page's pictures (site/img/hdr-*.jpg) from the HDR sample:
//!
//!   hdr-photo.jpg  the sample itself, an Ultra HDR JPEG (its lights shine
//!                  above white on an HDR screen)
//!   hdr-sdr.jpg    its picture alone, an ordinary JPEG with no gain map
//!
//!   cargo run --release --example hdr_site_images -- assets/samples/shanghai_night_hdr.jpg site/img
//!
//! The HDR page's slider (site/compare.js) puts the second over the first.

use pixtorium::engine::layers::Content;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (src, dir) = (&args[1], &args[2]);
    let bytes = std::fs::read(src).expect("read the sample");
    std::fs::write(format!("{dir}/hdr-photo.jpg"), &bytes).unwrap();
    let (stack, _) = pixtorium::formats::open_layers_noted(&bytes, None).expect("open");
    let Content::Pixels { img, .. } = &stack.layers[0].content else {
        panic!("a pixel layer");
    };
    let jpeg = |im: &pixtorium::core::Image, name: &str| {
        let b = pixtorium::formats::encode_jpeg(im, 86).expect("encode");
        std::fs::write(format!("{dir}/{name}"), &b).unwrap();
        eprintln!("{name}: {} KB", b.len() / 1024);
    };
    jpeg(img, "hdr-sdr.jpg");
}
