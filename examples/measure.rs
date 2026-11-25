//! AS-133: the measurements of picture files, one JSON line each, for
//! calibrating the editor's measured line and for the training rows, with
//! the suggestions the editor makes for each.
//!     cargo run --release --example measure -- FILE...
fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).expect("read");
        let (stack, _) = pixtorium::formats::open_layers_noted(&bytes, None).expect("open");
        let flat = stack.flattened();
        let m = pixtorium::assistant::measure::measure(&flat);
        let suggested: Vec<_> = pixtorium::ops::develop::suggest::suggest(&flat)
            .into_iter()
            .map(|s| serde_json::json!({"label": s.label, "op": s.op, "params": s.params, "why": s.why}))
            .collect();
        println!(
            "{}",
            serde_json::json!({"file": path, "measured": m, "suggested": suggested, "line": pixtorium::assistant::measure::line(&m)})
        );
    }
}
