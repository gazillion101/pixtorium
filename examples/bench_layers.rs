//! Times compositing a layered 12-megapixel image.
use pixtorium::core::{Image, Rect};
use pixtorium::engine::layers::Stack;
use serde_json::{Map, Value};
use std::time::Instant;

fn time(what: &str, f: impl Fn()) {
    f();
    let t = Instant::now();
    for _ in 0..5 {
        f();
    }
    println!("{what}: {:?}", t.elapsed() / 5);
}

fn main() {
    let (w, h) = (4000, 3000);
    let mut s = Stack::new(Image::new(w, h, [120, 90, 60]));
    s.new_layer();
    s.raise_test_alpha();
    time("2 pixel layers", || {
        s.display(None);
    });
    let dab = Rect {
        x: 1000,
        y: 1000,
        w: 100,
        h: 100,
    };
    time("2 pixel layers, a 100 px dab", || {
        s.display_region(None, dab);
    });
    let mut p = Map::new();
    p.insert("saturation".into(), Value::from(-120));
    s.new_adjustment("hue_saturation", "H/S", p);
    time("+ adjustment layer", || {
        s.display(None);
    });
    time("+ adjustment layer, a 100 px dab", || {
        s.display_region(None, dab);
    });
}
