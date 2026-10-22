//! Times the parts of the float pipeline at 12 MP.
use pixtorium::core::Image;
use pixtorium::ops::develop::{color::Planes, guided, tone};
use std::time::Instant;
fn t<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let s = Instant::now();
    let r = f();
    println!("{what}: {:?}", s.elapsed());
    r
}
fn main() {
    let img = Image::new(4000, 3000, [120, 100, 80]);
    let r = img.rect();
    let mut p = t("from_image", || Planes::from_image(&img, r));
    let lum = t("luminance", || p.luminance());
    t("guided r=80", || {
        guided::guided_self(&lum, 4000, 3000, 80, 0.25)
    });
    t("box_mean", || guided::box_mean(&lum, 4000, 3000, 80));
    t("map", || p.map(|_, c| c));
    let mut out = img.clone();
    t("write", || p.write(&mut out, r));
    t("clone", || img.clone());
    t("light", || {
        tone::light(
            &img,
            r,
            &tone::Light {
                shadows: 50.0,
                ..Default::default()
            },
        )
    });
}
