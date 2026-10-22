//! Prints an ONNX model's inputs and outputs.
fn main() {
    for path in std::env::args().skip(1) {
        let s = ort::session::Session::builder()
            .unwrap()
            .commit_from_file(&path)
            .unwrap();
        println!("== {path}");
        for i in s.inputs() {
            println!("  in  {} {:?}", i.name(), i.dtype());
        }
        for o in s.outputs() {
            println!("  out {} {:?}", o.name(), o.dtype());
        }
    }
}
