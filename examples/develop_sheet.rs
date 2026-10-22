//! A sheet of the develop adjustments at telling settings:
//! `cargo run --release --example develop_sheet -- in.png out.png`
use pixtorium::engine::catalog;
use pixtorium::formats;
use serde_json::{Value, json};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = formats::load(std::path::Path::new(&a[1])).unwrap();
    let cases: &[(&str, Value)] = &[
        ("original", json!({})),
        ("auto_enhance", json!({})),
        (
            "light",
            json!({"exposure": 0.7, "highlights": -60, "shadows": 60}),
        ),
        (
            "light",
            json!({"contrast": 60, "whites": 30, "blacks": -40}),
        ),
        ("clarity", json!({"amount": 80})),
        (
            "white_balance",
            json!({"method": "manual", "temperature": 60}),
        ),
        ("white_balance", json!({"method": "auto"})),
        ("vibrance", json!({"vibrance": 80})),
        ("black_and_white", json!({"preset": "red filter"})),
        ("black_and_white", json!({"tint": true})),
        (
            "levels",
            json!({"in_black": 30, "in_white": 220, "gamma": 1.3}),
        ),
        (
            "curves",
            json!({"points": [[64, 40], [192, 215]], "channel": "luminosity"}),
        ),
        ("keystone", json!({"vertical": 60})),
        ("keystone", json!({"horizontal": -60})),
        (
            "perspective",
            json!({"corners": [[200, 100], [600, 60], [640, 560], [160, 500]]}),
        ),
        ("heal", json!({"spots": [[400, 300, 40], [300, 200, 30]]})),
    ];
    let (tw, th) = (src.w / 2, src.h / 2);
    let cols = 4;
    let rows = cases.len().div_ceil(cols);
    let mut sheet = pixtorium::core::Image::new(tw * cols, th * rows, [30, 30, 30]);
    for (k, (name, p)) in cases.iter().enumerate() {
        let t = std::time::Instant::now();
        let out = if *name == "original" {
            src.clone()
        } else {
            let op = catalog::find(name).unwrap();
            catalog::run(
                op,
                p.as_object().unwrap(),
                &src,
                None,
                &catalog::Images::new(),
            )
            .unwrap()
        };
        eprintln!("{name} {p}: {:?}", t.elapsed());
        let small = pixtorium::ops::transform::resize(&out, tw, th);
        let (ox, oy) = ((k % cols) * tw, (k / cols) * th);
        for y in 0..th {
            for x in 0..tw {
                sheet.set(ox + x, oy + y, small.get(x, y));
            }
        }
    }
    formats::save(std::path::Path::new(&a[2]), &sheet, None).unwrap();
}
