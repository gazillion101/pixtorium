//! Makes the HDR sample (UX-229): a view of a CC0 HDR panorama, cut out
//! and scaled by `scripts/hdr_view.py` to linear light (1.0 is the
//! picture's white, saved as a float32 .npy), written as an Ultra HDR JPEG:
//! the picture tone-mapped for an ordinary screen, and a gain map that
//! brings the light back on an HDR screen.
//!
//!   python3 scripts/hdr_view.py shanghai_bund_8k.hdr view 37 4 68 1620 1080 92
//!   cargo run --release --example hdr_sample -- view.npy assets/samples/shanghai_night_hdr.jpg

use pixtorium::core::Image;
use pixtorium::depth::RgbLight;

/// A float32 .npy of shape (h, w, 3).
fn read_npy(path: &str) -> (usize, usize, Vec<f32>) {
    let b = std::fs::read(path).expect("read .npy");
    let hlen = u16::from_le_bytes([b[8], b[9]]) as usize;
    let header = std::str::from_utf8(&b[10..10 + hlen]).unwrap();
    assert!(header.contains("'<f4'"), "float32 only: {header}");
    let shape = &header[header.find("'shape': (").unwrap() + 10..];
    let dims: Vec<usize> = shape[..shape.find(')').unwrap()]
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let data = b[10 + hlen..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
        .collect();
    (dims[1], dims[0], data)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (w, h, v) = read_npy(&args[1]);
    // Light above 32 times white is more than any screen shows; the gain
    // map's 8 bits are kept for the range that is.
    let light: Vec<RgbLight> = v
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| [0, 1, 2].map(|c| half::f16::from_f32(p[c].clamp(0.0, 32.0))))
        .collect();
    // The ordinary screen's picture: a gentle shoulder, so the lights are
    // bright, not cut flat at white.
    let encode = |x: f32| {
        let t = x / (1.0 + x / 8.0);
        let s = if t <= 0.0031308 {
            12.92 * t
        } else {
            1.055 * t.powf(1.0 / 2.4) - 0.055
        };
        (s.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    };
    let sdr = Image {
        w,
        h,
        px: v
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| [encode(p[0]), encode(p[1]), encode(p[2])])
            .collect(),
    };
    let jpeg = pixtorium::formats::gainmap::encode_ultra_hdr(&sdr, &light, 88, None, None)
        .expect("light above white");
    std::fs::write(&args[2], &jpeg).unwrap();
    eprintln!("{} x {}, {} KB", w, h, jpeg.len() / 1024);
}
