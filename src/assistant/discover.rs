//! Fetching the model list from a provider with the person's key
//! (UX-45): on a thread on the desktop, as a `fetch` in the browser.

use std::sync::{Arc, Mutex};

use super::presets::{ModelInfo, Protocol, explain, list_request, parse_models};

/// Where a fetch stands.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum List {
    #[default]
    Idle,
    Loading,
    Ready(Vec<ModelInfo>),
    Failed(String),
}

pub type Shared = Arc<Mutex<List>>;

/// Starts fetching; the result lands in `into`, and `wake` is called.
pub fn fetch(
    protocol: Protocol,
    root: String,
    key: String,
    into: Shared,
    wake: impl Fn() + Send + 'static,
) {
    *into.lock().unwrap() = List::Loading;
    let req = list_request(protocol, &root, &key);
    let finish = move |r: Result<serde_json::Value, String>| {
        let next = match r {
            Ok(v) => match parse_models(protocol, &v) {
                m if m.is_empty() => List::Failed(crate::i18n::en_args(
                    "The provider lists no models for this key.",
                    &[],
                )),
                m => List::Ready(m),
            },
            Err(e) => List::Failed(explain(&e)),
        };
        *into.lock().unwrap() = next;
        wake();
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(move || {
        let headers: Vec<(&str, String)> =
            req.headers.iter().map(|(k, v)| (*k, v.clone())).collect();
        finish(super::provider::call_json(&req.url, &headers, None));
    });
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        let headers: Vec<(&str, String)> =
            req.headers.iter().map(|(k, v)| (*k, v.clone())).collect();
        finish(super::web::call_json(&req.url, &headers, None).await);
    });
}
