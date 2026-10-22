//! `cargo run --example try_op -- in.png out.png operation '{"param":1}'`
use pixtorium::{engine::catalog, formats};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = formats::load(a[1].as_ref()).expect("load");
    let p: serde_json::Value = serde_json::from_str(a.get(4).map_or("{}", |s| s)).expect("json");
    let op = catalog::find(&a[3]).expect("op");
    let r = catalog::run(
        op,
        p.as_object().expect("object"),
        &img,
        None,
        &catalog::Images::new(),
    )
    .expect("run");
    formats::save(a[2].as_ref(), &r, None).expect("save");
}
