//! Writes a sample layered OpenRaster file (for checking other programs).
use pixtorium::core::{Image, Mask};
use pixtorium::engine::blend::BlendMode;
use pixtorium::engine::layers::{Content, Stack};

fn main() {
    let out = std::env::args().nth(1).expect("output .ora");
    let mut s = Stack::new(Image::new(64, 48, [30, 60, 200]));
    s.new_layer();
    if let Content::Pixels { img, alpha } = &mut s.layers[1].content {
        for y in 10..30 {
            for x in 10..40 {
                img.set(x, y, [255, 128, 0]);
                alpha.data[y * 64 + x] = 255;
            }
        }
    }
    s.layers[1].name = "Orange box".into();
    s.layers[1].opacity = 60;
    s.layers[1].blend = BlendMode::Multiply;
    let mut m = Mask::full(64, 48);
    m.data[..64 * 20].fill(0);
    s.layers[1].mask = Some(m);
    std::fs::write(out, pixtorium::formats::ora::encode(&s).unwrap()).unwrap();
}
