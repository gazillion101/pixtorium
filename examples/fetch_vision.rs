//! Downloads the on-device vision models the way the app does.
fn main() {
    for spec in pixtorium::ai::ALL {
        let p = pixtorium::assistant::local::Progress::default();
        let r = pixtorium::ai::download(spec, &p);
        println!(
            "{}: {:?}, ready {}",
            spec.title,
            r,
            pixtorium::ai::ready(spec)
        );
    }
}
