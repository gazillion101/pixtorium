//! Applies every catalog operation with its defaults to an image and writes
//! one PNG per operation: `cargo run --release --example contact_sheet -- in.jpg outdir`

use std::path::PathBuf;

use pixtorium::engine::catalog;
use pixtorium::formats;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (src, out) = (PathBuf::from(&args[1]), PathBuf::from(&args[2]));
    let img = formats::load(&src).expect("load");
    std::fs::create_dir_all(&out).expect("outdir");
    formats::save(&out.join("_original.png"), &img, None).expect("save");
    let params = serde_json::Map::new();
    for op in catalog::all() {
        let t = std::time::Instant::now();
        match catalog::run(op, &params, &img, None, &catalog::Images::new()) {
            Ok(r) => {
                formats::save(&out.join(format!("{}.png", op.name)), &r, None).expect("save");
                println!(
                    "{:20} {:6.0} ms",
                    op.name,
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
            Err(e) => println!("{:20} skipped: {e}", op.name),
        }
    }
}
