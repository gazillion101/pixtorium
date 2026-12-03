//! Downloads the built-in model the way the app does, printing progress
//! (the one Automatic wants here).
use pixtorium::assistant::local;
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn main() {
    let p = Arc::new(local::Progress::default());
    let q = p.clone();
    let t = std::thread::spawn(move || local::download(local::wanted_here(), &q));
    while !t.is_finished() {
        std::thread::sleep(std::time::Duration::from_secs(10));
        let (d, n) = (
            p.done.load(Ordering::Relaxed),
            p.total.load(Ordering::Relaxed),
        );
        eprintln!("{:.2} / {:.2} GB", d as f64 / 1e9, n as f64 / 1e9);
    }
    eprintln!("{:?}; ready: {}", t.join().unwrap(), local::model_ready());
}
