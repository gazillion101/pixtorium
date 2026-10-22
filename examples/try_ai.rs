//! Tries the vision models on a photo: `-- in.png out.png x y` (x, y: a
//! click for object selection).
use pixtorium::core::{Image, Mask};
use std::time::Instant;

fn tint(img: &Image, m: &Mask, c: [u8; 3]) -> Image {
    let mut o = img.clone();
    for (p, &a) in o.px.iter_mut().zip(&m.data) {
        for k in 0..3 {
            p[k] =
                ((p[k] as u32 * (255 - a as u32 / 2) + c[k] as u32 * (a as u32 / 2)) / 255) as u8;
        }
    }
    o
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = pixtorium::formats::load(std::path::Path::new(&a[1])).unwrap();
    let (x, y): (f32, f32) = (a[3].parse().unwrap(), a[4].parse().unwrap());
    let t = Instant::now();
    let subject = pixtorium::ai::subject_mask(&img).unwrap();
    println!("subject: {:?}", t.elapsed());
    let t = Instant::now();
    let object = pixtorium::ai::object_mask(&img, &[(x, y, true)], None).unwrap();
    println!("object: {:?}", t.elapsed());
    let mut hole = Mask::empty(img.w, img.h);
    for (i, v) in object.data.iter().enumerate() {
        hole.data[i] = if *v > 128 { 255 } else { 0 };
    }
    // Grow the hole a little, as removal tools do.
    let hole = pixtorium::engine::feather_mask(&hole, 4);
    let hole = Mask {
        w: hole.w,
        h: hole.h,
        data: hole
            .data
            .iter()
            .map(|&v| if v > 20 { 255 } else { 0 })
            .collect(),
    };
    let t = Instant::now();
    let filled = pixtorium::ai::inpaint(&img, &hole).unwrap();
    println!("inpaint: {:?}", t.elapsed());
    let tiles = [
        img.clone(),
        tint(&img, &subject, [255, 0, 255]),
        tint(&img, &object, [0, 255, 0]),
        filled,
    ];
    let mut sheet = Image::new(img.w * 4, img.h, [0, 0, 0]);
    for (k, t) in tiles.iter().enumerate() {
        for yy in 0..img.h {
            for xx in 0..img.w {
                sheet.set(k * img.w + xx, yy, t.get(xx, yy));
            }
        }
    }
    pixtorium::formats::save(std::path::Path::new(&a[2]), &sheet, None).unwrap();
}
