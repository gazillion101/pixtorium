//! `pixtorium-worker`: the browser's Web Worker (W-24). The page
//! sends it a task as bytes (`engine::work`); it runs the task and sends
//! the result back, so the page stays responsive while an operation runs.
//! Each message is `[id, ArrayBuffer]`; the reply is `[id, ArrayBuffer]`.

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::{JsCast, closure::Closure};
    use pixtorium::engine::work;
    // The classic commands run here too.
    pixtorium::ui::register_classic();
    let scope: web_sys::DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    let out = scope.clone();
    let on_message =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
            let msg = js_sys::Array::from(&e.data());
            let id = msg.get(0);
            let bytes = js_sys::Uint8Array::new(&msg.get(1)).to_vec();
            let input = work::decode_input(&bytes);
            drop(bytes);
            let session = matches!(&input, Ok(i) if matches!(i.task, work::Task::Session { .. }));
            let result = input.and_then(work::run);
            let out = out.clone();
            let reply = move |result: Result<work::Output, String>| {
                let reply = js_sys::Uint8Array::from(&work::encode_output(&result)[..]);
                let buffer = reply.buffer();
                let _ = out.post_message_with_transfer(
                    &js_sys::Array::of2(&id, &buffer),
                    &js_sys::Array::of1(&buffer),
                );
            };
            match result {
                // W-24: the session is stored from here, so its bytes never
                // cross to the page; the reply says only whether it was.
                Ok(work::Output::Bytes(b)) if session => pixtorium::storage::put_from_worker(
                    &b,
                    Box::new(move |why| reply(Ok(work::Output::Stored(why)))),
                ),
                r => reply(r),
            }
        });
    scope.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    // Ready: the page may send tasks.
    let _ = scope.post_message(&"ready".into());
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}
