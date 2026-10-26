//! W-24: the page's side of the browser's Web Workers. A task
//! (`engine::work`) goes to a worker as bytes and its result comes back to
//! whoever waits for it, so the page keeps drawing while an operation runs.
//! Previews and other work have a worker each; a newer preview replaces an
//! unfinished one by starting its worker afresh (an operation cannot be
//! stopped halfway otherwise). Where no worker starts, the task runs here,
//! as before.

use std::cell::RefCell;
use std::collections::HashMap;

use eframe::egui;
use eframe::wasm_bindgen::{JsCast, JsValue, closure::Closure};

use crate::engine::work::{self, Input, Output};

pub use super::platform::Lane;

type Done = Box<dyn FnOnce(Result<Output, String>)>;

struct Worker {
    js: web_sys::Worker,
    ready: bool,
    /// Sent once ready, in order.
    queue: Vec<(u32, js_sys::Uint8Array)>,
    waiting: HashMap<u32, Done>,
}

thread_local! {
    static WORKERS: RefCell<HashMap<Lane, Worker>> = RefCell::new(HashMap::new());
    static NEXT: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
    /// No worker could be started here (then tasks run on the page).
    static NONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const LOADER: &str = "pixtorium-worker_loader.js";

/// Runs `input` in `lane`'s worker; `done` gets the result (on the page,
/// with a repaint asked of `ctx`).
pub fn submit(input: Input, lane: Lane, ctx: &egui::Context, done: Done) {
    if NONE.with(|n| n.get()) {
        return done(work::run(input));
    }
    let id = NEXT.with(|n| {
        let v = n.get();
        n.set(v.wrapping_add(1).max(1));
        v
    });
    let bytes = to_js(&input);
    let refused = WORKERS.with(|w| {
        let mut w = w.borrow_mut();
        // A newer preview: the unfinished one is not wanted any more (its
        // receiver was dropped already).
        if lane == Lane::Preview
            && w.get(&lane).is_some_and(|x| !x.waiting.is_empty())
            && let Some(old) = w.remove(&lane)
        {
            old.js.terminate();
        }
        let x = match w.entry(lane) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => match start(lane, ctx) {
                Some(x) => v.insert(x),
                None => return Some(done),
            },
        };
        x.waiting.insert(id, done);
        if x.ready {
            post(&x.js, id, &bytes);
        } else {
            x.queue.push((id, bytes));
        }
        None
    });
    // No worker here: run it on the page, as before.
    if let Some(done) = refused {
        NONE.with(|n| n.set(true));
        done(work::run(input));
    }
}

/// Starts the worker; None where the browser cannot.
fn start(lane: Lane, ctx: &egui::Context) -> Option<Worker> {
    let js = web_sys::Worker::new(LOADER).ok()?;
    let ctx_msg = ctx.clone();
    let on_message =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
            let data = e.data();
            if data.as_string().as_deref() == Some("ready") {
                WORKERS.with(|w| {
                    if let Some(x) = w.borrow_mut().get_mut(&lane) {
                        x.ready = true;
                        for (id, bytes) in x.queue.drain(..) {
                            post(&x.js, id, &bytes);
                        }
                    }
                });
                return;
            }
            let msg = js_sys::Array::from(&data);
            let id = msg.get(0).as_f64().unwrap_or(0.0) as u32;
            let bytes = js_sys::Uint8Array::new(&msg.get(1)).to_vec();
            let done = WORKERS.with(|w| {
                let mut w = w.borrow_mut();
                let done = w.get_mut(&lane).and_then(|x| x.waiting.remove(&id));
                // The session's worker gives its memory back when it is
                // done (a worker's memory, like the page's, never shrinks).
                if lane == Lane::Keep
                    && w.get(&lane).is_some_and(|x| x.waiting.is_empty())
                    && let Some(x) = w.remove(&lane)
                {
                    x.js.terminate();
                }
                done
            });
            if let Some(done) = done {
                done(work::decode_output(&bytes));
            }
            ctx_msg.request_repaint();
        });
    js.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    // The worker stopped (out of memory, a fault): what it was doing fails
    // in words, and the next task starts a new one.
    let ctx_err = ctx.clone();
    let on_error = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| {
        let lost = WORKERS.with(|w| w.borrow_mut().remove(&lane));
        if let Some(x) = lost {
            x.js.terminate();
            let mut waiting = x.waiting;
            if !x.ready {
                // It never started (no worker file here, as in a single
                // saved page): the work runs on the page from now on.
                NONE.with(|n| n.set(true));
                for (id, bytes) in x.queue {
                    if let Some(done) = waiting.remove(&id) {
                        done(work::decode_input(&bytes.to_vec()).and_then(work::run));
                    }
                }
            }
            for (_, done) in waiting {
                done(Err(crate::i18n::en_args(
                    "The operation stopped: the browser ran out of memory for it, or it failed.",
                    &[],
                )));
            }
        }
        ctx_err.request_repaint();
    });
    js.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    on_error.forget();
    Some(Worker {
        js,
        ready: false,
        queue: Vec::new(),
        waiting: HashMap::new(),
    })
}

/// The task's bytes, written straight into a JS array (one copy of the
/// pictures, W-24).
fn to_js(input: &Input) -> js_sys::Uint8Array {
    let (total, small, blobs) = work::encode_input_pieces(input);
    let arr = js_sys::Uint8Array::new_with_length(total as u32);
    let mut at = 0u32;
    let mut put = |b: &[u8]| {
        let end = at + b.len() as u32;
        arr.subarray(at, end).copy_from(b);
        at = end;
    };
    put(&small[0]);
    for (n, b) in small[1..].iter().zip(&blobs) {
        put(n);
        put(b);
    }
    arr
}

fn post(js: &web_sys::Worker, id: u32, arr: &js_sys::Uint8Array) {
    let buffer = arr.buffer();
    let _ = js.post_message_with_transfer(
        &js_sys::Array::of2(&JsValue::from(id), &buffer),
        &js_sys::Array::of1(&buffer),
    );
}

/// Starts both workers early, so the first operation does not wait for one.
pub fn warm(ctx: &egui::Context) {
    for lane in [Lane::Preview, Lane::Job] {
        WORKERS.with(|w| {
            let mut w = w.borrow_mut();
            if !w.contains_key(&lane)
                && let Some(x) = start(lane, ctx)
            {
                w.insert(lane, x);
            }
        });
    }
}
