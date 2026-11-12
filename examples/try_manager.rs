//! The assistant and the picture generator taking turns on one card, as the
//! program does (OM-27), with what the card holds printed at each step. Run it
//! next to `hold_vram` to try a small card on a big one:
//!   PIXTORIUM_SD_SERVER=.../sd-server cargo run --release --example try_manager
use pixtorium::assistant::{generator, local, picture::Generator, provider::BuiltInPictures};
use pixtorium::{hardware, resources};

fn show(step: &str) {
    let held: Vec<String> = resources::shared()
        .lock()
        .unwrap()
        .loaded_mib()
        .iter()
        .map(|(id, mib)| format!("{id} {mib} MiB"))
        .collect();
    let note = resources::last_note()
        .lock()
        .unwrap()
        .map(resources::words)
        .unwrap_or_default();
    println!(
        "{step:34} free {:>6} MiB | manager holds [{}] | assistant up: {} generator up: {}\n    note: {note}",
        hardware::best_free_mib().unwrap_or(0),
        held.join(", "),
        local::shared().lock().unwrap().is_some(),
        generator::running(),
    );
}

fn main() {
    let hw = hardware::detect();
    println!(
        "device {:?}, tier {}",
        hw.best().map(|d| (&d.name, d.total_mib, d.free_mib)),
        hw.tier().letter()
    );
    show("start");
    match local::ensure_running() {
        Ok(p) => println!("assistant on port {p}"),
        Err(e) => println!("assistant error: {e}"),
    }
    show("after the assistant starts");
    let img = pixtorium::core::Image::new(512, 512, [128, 128, 128]);
    let mut raw = Vec::new();
    for p in &img.px {
        raw.extend_from_slice(p);
    }
    let mut png = Vec::new();
    {
        use image::ImageEncoder;
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&raw, 512, 512, image::ExtendedColorType::Rgb8)
            .unwrap();
    }
    let b64 = b64(&png);
    let t = std::time::Instant::now();
    match BuiltInPictures.generate("a red boat on a calm lake", &b64, &b64) {
        Ok(b) => println!(
            "picture: {} bytes in {:.1} s",
            b.len(),
            t.elapsed().as_secs_f32()
        ),
        Err(e) => println!("picture error: {e}"),
    }
    show("after a picture");
    match local::ensure_running() {
        Ok(p) => println!("assistant again on port {p}"),
        Err(e) => println!("assistant error: {e}"),
    }
    show("after the assistant is asked again");
    generator::stop();
    local::shutdown();
}

fn b64(b: &[u8]) -> String {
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
