//! Ad hoc test of the assistant against a real model, headless:
//! `cargo run --release --example ask -- in.png out.png "make it warmer" [model] [base_url]`
//! (defaults: gemma4:e4b at Ollama, http://127.0.0.1:11434).
use pixtorium::assistant::provider::{Builtin, OpenAiCompatible, Provider};
use pixtorium::assistant::{self};
use pixtorium::engine::{Document, Session};
use std::sync::atomic::AtomicBool;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = pixtorium::formats::load(std::path::Path::new(&a[1])).expect("load");
    let mut session = Session::default();
    session.add(Document::new(img, Some(a[1].clone().into())));
    // "local": the built-in model (llama-server + Qwen3-VL 4B).
    let mut model: Box<dyn Provider> = match a.get(4).map(String::as_str) {
        Some("local") => Box::new(Builtin),
        m => Box::new(OpenAiCompatible {
            base_url: a.get(5).cloned().unwrap_or("http://127.0.0.1:11434".into()),
            model: m.unwrap_or("gemma4:e4b").into(),
            api_key: None,
            label: "Ollama".into(),
            no_thinking: true,
        }),
    };
    let t = std::time::Instant::now();
    let mut mcp = |body: &str| pixtorium::mcp::handle(&mut session, body);
    let r = assistant::run(
        model.as_mut(),
        &mut Vec::new(),
        &a[3],
        &mut mcp,
        &mut |s| eprintln!("  {s:?}"),
        &AtomicBool::new(false),
    );
    eprintln!("{:?} after {:.1?}", r, t.elapsed());
    pixtorium::assistant::local::shutdown();
    let id = session.list()[0].0.clone();
    pixtorium::formats::save(
        std::path::Path::new(&a[2]),
        &session.image(&id).unwrap(),
        None,
    )
    .expect("save");
}
