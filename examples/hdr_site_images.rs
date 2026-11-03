//! Makes the HDR page's pictures (site/img/hdr-*.jpg) from the HDR sample:
//!
//!   hdr-photo.jpg  the sample itself, an Ultra HDR JPEG (its lights shine
//!                  above white on an HDR screen)
//!   hdr-sdr.jpg    its picture alone, an ordinary JPEG with no gain map
//!   hdr-edit-sdr.jpg, hdr-edit-hdr.jpg  the same photo made STOPS darker,
//!                  as an ordinary photo (its lights cut off at white when
//!                  it was saved) and as an HDR photo (its light kept):
//!                  two ordinary JPEGs, to compare on any screen
//!
//!   cargo run --release --example hdr_site_images -- assets/samples/shanghai_night_hdr.jpg site/img 3
//!
//! The HDR page's slider (site/compare.js) puts one over the other.

use pixtorium::core::Image;
use pixtorium::depth::encode;
use pixtorium::engine::layers::Content;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (src, dir) = (&args[1], &args[2]);
    let stops: f32 = args.get(3).map_or(3.0, |s| s.parse().expect("stops"));
    let bytes = std::fs::read(src).expect("read the sample");
    std::fs::write(format!("{dir}/hdr-photo.jpg"), &bytes).unwrap();
    let (stack, _) = pixtorium::formats::open_layers_noted(&bytes, None).expect("open");
    let Content::Pixels { img, .. } = &stack.layers[0].content else {
        panic!("a pixel layer");
    };
    let light = stack.layers[0].light().expect("the sample has light");
    let jpeg = |im: &Image, name: &str| {
        let b = pixtorium::formats::encode_jpeg(im, 86).expect("encode");
        std::fs::write(format!("{dir}/{name}"), &b).unwrap();
        eprintln!("{name}: {} KB", b.len() / 1024);
    };
    jpeg(img, "hdr-sdr.jpg");
    let k = (-stops).exp2();
    let shown = |v: f32| (encode(v.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
    let made = |clip: bool| Image {
        w: img.w,
        h: img.h,
        px: light
            .px
            .iter()
            .map(|p| {
                [0, 1, 2].map(|c| {
                    let v = p[c].to_f32().max(0.0);
                    shown(if clip { v.min(1.0) * k } else { v * k })
                })
            })
            .collect(),
    };
    jpeg(&made(true), "hdr-edit-sdr.jpg");
    jpeg(&made(false), "hdr-edit-hdr.jpg");
}
