//! The built-in picture generator end to end (OM-29): starts sd-server within
//! the card's budget, asks for a picture, says what the manager decided.
//!   PIXTORIUM_SD_SERVER=path/to/sd-server PIXTORIUM_DATA=folder-with-models/ \
//!     cargo run --release --example try_generate -- "a red boat" out.png
use pixtorium::assistant::picture::Generator;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let prompt = a
        .get(1)
        .cloned()
        .unwrap_or("a red boat on a calm lake".into());
    let out = a.get(2).cloned().unwrap_or("try_generate.png".into());
    // A plain gray area, all of it to be repainted.
    let img = pixtorium::core::Image::new(512, 512, [128, 128, 128]);
    let mut png = Vec::new();
    {
        use image::ImageEncoder;
        let mut raw = Vec::new();
        for p in &img.px {
            raw.extend_from_slice(p);
        }
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&raw, 512, 512, image::ExtendedColorType::Rgb8)
            .unwrap();
    }
    let b64 = base64(&png);
    let t = std::time::Instant::now();
    let g = pixtorium::assistant::provider::BuiltInPictures;
    match g.generate(&prompt, &b64, &b64) {
        Ok(bytes) => {
            std::fs::write(&out, &bytes).unwrap();
            println!(
                "{} bytes in {:.1} s -> {out}",
                bytes.len(),
                t.elapsed().as_secs_f32()
            );
        }
        Err(e) => println!("error: {e}"),
    }
    if let Some(n) = pixtorium::resources::last_note().lock().unwrap().as_ref() {
        println!("note: {}", pixtorium::resources::words(*n));
    }
    pixtorium::assistant::generator::stop();
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}
