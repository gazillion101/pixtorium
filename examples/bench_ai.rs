//! Times the subject model cold and warm.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = pixtorium::formats::load(std::path::Path::new(&a[1])).unwrap();
    for k in 0..3 {
        let t = std::time::Instant::now();
        pixtorium::ai::subject_mask(&img).unwrap();
        println!("run {k}: {:?}", t.elapsed());
    }
}
