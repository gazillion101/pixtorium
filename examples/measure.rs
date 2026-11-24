//! AS-133: the measurements of picture files, one JSON line each, for
//! calibrating the editor's measured line and for the training rows.
//!     cargo run --release --example measure -- FILE...
fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).expect("read");
        let (stack, _) = pixtorium::formats::open_layers_noted(&bytes, None).expect("open");
        let m = pixtorium::assistant::measure::measure(&stack.flattened());
        println!(
            "{}",
            serde_json::json!({"file": path, "measured": m, "line": pixtorium::assistant::measure::line(&m)})
        );
    }
}
