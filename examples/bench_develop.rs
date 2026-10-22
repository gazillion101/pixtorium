//! Times the develop adjustments on a photo: `-- in.jpg`
use pixtorium::engine::catalog;
use serde_json::json;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = pixtorium::formats::load(std::path::Path::new(&a[1])).unwrap();
    println!("{} x {}", src.w, src.h);
    for (name, p) in [
        ("auto_enhance", json!({})),
        (
            "light",
            json!({"exposure": 0.5, "highlights": -50, "shadows": 50}),
        ),
        ("clarity", json!({})),
        ("white_balance", json!({})),
        ("vibrance", json!({})),
        ("black_and_white", json!({})),
        ("levels", json!({"gamma": 1.2})),
        (
            "curves",
            json!({"points": [[64, 40]], "channel": "luminosity"}),
        ),
    ] {
        let op = catalog::find(name).unwrap();
        let t = std::time::Instant::now();
        catalog::run(
            op,
            p.as_object().unwrap(),
            &src,
            None,
            &catalog::Images::new(),
        )
        .unwrap();
        println!("{name}: {:?}", t.elapsed());
    }
}
