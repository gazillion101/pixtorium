//! Every frame on a picture, in one sheet: `cargo run --release --example
//! frames_sheet -- PICTURE OUT.png [SHAPE] [LIGHT]`.
use pixtorium::core::Image;
use pixtorium::engine::catalog;
use serde_json::{Map, Value};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = pixtorium::formats::load(std::path::Path::new(&a[1])).expect("picture");
    let side: usize = std::env::var("SIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(420);
    let src = pixtorium::engine::thumbnail(&src, side);
    let op = catalog::find("frame").unwrap();
    let only = std::env::var("ONLY").unwrap_or_default();
    // Every choice of the operation's Frame list but "none", or ONLY's.
    let names: Vec<&str> = match &catalog::find("frame").unwrap().params[0].kind {
        catalog::Kind::Choice { options, .. } => options
            .iter()
            .copied()
            .filter(|n| *n != "none" && (only.is_empty() || only.split(',').any(|o| o == *n)))
            .collect(),
        _ => unreachable!(),
    };
    let mut tiles = Vec::new();
    for n in &names {
        let mut p = Map::new();
        p.insert("frame".into(), Value::from(*n));
        p.insert(
            "frame_size".into(),
            Value::from(std::env::var("SIZE").unwrap_or("medium".into())),
        );
        p.insert("mat_size".into(), Value::from("none"));
        p.insert(
            "shape".into(),
            Value::from(a.get(3).map_or("round", |s| s.as_str())),
        );
        p.insert(
            "light_from".into(),
            Value::from(a.get(4).map_or("top_left", |s| s.as_str())),
        );
        let t0 = std::time::Instant::now();
        let out = catalog::run(op, &p, &src, None, &catalog::Images::new()).expect(n);
        eprintln!("{n}: {:?}", t0.elapsed());
        tiles.push(out);
    }
    let (tw, th) = (tiles[0].w, tiles[0].h);
    let cols = std::env::var("COLS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let rows = tiles.len().div_ceil(cols);
    let mut sheet = Image::new(cols * (tw + 8), rows * (th + 8), [40, 40, 40]);
    for (i, t) in tiles.iter().enumerate() {
        let (ox, oy) = ((i % cols) * (tw + 8), (i / cols) * (th + 8));
        for y in 0..t.h {
            for x in 0..t.w {
                sheet.set(ox + x, oy + y, t.get(x, y));
            }
        }
    }
    pixtorium::formats::save(std::path::Path::new(&a[2]), &sheet, None).unwrap();
    println!("{}", names.join(", "));
}
