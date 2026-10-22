//! Subject mask before and after edge refinement, over gray: `-- in out`
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = pixtorium::formats::load(std::path::Path::new(&a[1])).unwrap();
    let m = pixtorium::ai::subject_mask(&img).unwrap();
    let hard = pixtorium::core::Mask {
        w: m.w,
        h: m.h,
        data: m
            .data
            .iter()
            .map(|&v| if v >= 128 { 255 } else { 0 })
            .collect(),
    };
    let t = std::time::Instant::now();
    let r = pixtorium::ops::develop::guided::refine_mask(&img, &hard, 10);
    println!("refine: {:?}", t.elapsed());
    let over = |m: &pixtorium::core::Mask| {
        let mut o = img.clone();
        for (p, &a) in o.px.iter_mut().zip(&m.data) {
            *p = p.map(|v| ((v as u32 * a as u32 + 128 * (255 - a as u32)) / 255) as u8);
        }
        o
    };
    let (x, y, w, h) = (img.w / 4, 0, img.w / 2, img.h / 2);
    let crop = |i: &pixtorium::core::Image| {
        pixtorium::ops::transform::clip(i, pixtorium::core::Rect { x, y, w, h }).unwrap()
    };
    let (l, rr) = (crop(&over(&hard)), crop(&over(&r)));
    let mut sheet = pixtorium::core::Image::new(w * 2, h, [0, 0, 0]);
    for yy in 0..h {
        for xx in 0..w {
            sheet.set(xx, yy, l.get(xx, yy));
            sheet.set(w + xx, yy, rr.get(xx, yy));
        }
    }
    pixtorium::formats::save(std::path::Path::new(&a[2]), &sheet, None).unwrap();
}
