//! Makes the HDR page's split picture (site/img/hdr-split.jpg) from the HDR
//! sample: an Ultra HDR JPEG whose left half has no HDR light (it shows as
//! an ordinary screen shows the sample) and whose right half has all of it,
//! with a thin dark line between. On an HDR screen only the right half
//! shines above the page's white; on every other screen both look alike.
//!
//!   cargo run --release --example hdr_split -- assets/samples/shanghai_night_hdr.jpg site/img/hdr-split.jpg

use pixtorium::depth::{RgbLight, decode};
use pixtorium::engine::layers::Content;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).expect("read the sample");
    let (stack, _) = pixtorium::formats::open_layers_noted(&bytes, None).expect("open");
    let Content::Pixels { img, .. } = &stack.layers[0].content else {
        panic!("a pixel layer");
    };
    let light = stack.layers[0].light().expect("the sample has light");
    let (w, h) = (img.w, img.h);
    let mut sdr = img.clone();
    let mut hdr: Vec<RgbLight> = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let p = if x < w / 2 {
                // The picture as an ordinary screen shows it: no light of its own.
                img.px[i].map(|v| half::f16::from_f32(decode(f32::from(v) / 255.0)))
            } else {
                light.px[i]
            };
            hdr.push(p);
            if (w / 2 - 2..w / 2 + 2).contains(&x) {
                sdr.px[i] = [0, 0, 0];
                *hdr.last_mut().unwrap() = [half::f16::ZERO; 3];
            }
        }
    }
    let jpeg = pixtorium::formats::gainmap::encode_ultra_hdr(&sdr, &hdr, 88, None, None)
        .expect("light above white");
    std::fs::write(&args[2], &jpeg).unwrap();
    eprintln!("{w} x {h}, {} KB", jpeg.len() / 1024);
}
