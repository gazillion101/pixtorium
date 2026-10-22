//! Which model the assistant's Automatic setting would use here.
use pixtorium::assistant::provider::{Auto, Provider};
fn main() {
    let url = std::env::args()
        .nth(1)
        .unwrap_or("http://127.0.0.1:11434".into());
    println!(
        "{:?}",
        pixtorium::assistant::provider::ollama_models(&url).map(|(i, l)| (i.len(), l))
    );
    let mut a = Auto::new(&url);
    println!("{:?}", a.prepare());
}
