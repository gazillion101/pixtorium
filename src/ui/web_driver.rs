//! The GUI driver in the browser (docs/requirements/site.md, W-22): the
//! calls of the desktop's `--driver` as promises on `window.pixtorium`, so
//! a browser test (Playwright, CDP) drives the one-canvas web app by
//! widget, as the end-to-end tests drive the desktop app. Installed only
//! when the address asks for it (`?driver` or `?test`).
//!
//! Nothing blocks: an action queues its input for the next frames and its
//! promise resolves once the frames took it and the app is idle again.
//! A malformed call rejects its promise with an Error.

use std::sync::Arc;

use eframe::wasm_bindgen::{JsCast, JsValue, closure::Closure};
use serde_json::{Value, json};

use super::driver::{Action, Shared, target_args, wants_tree};

/// Milliseconds since the page started (std's Instant panics here).
fn now() -> f64 {
    js_sys::Date::now()
}

/// W-22: the app stopped (the page shows "Pixtorium stopped
/// working"): calls say so at once rather than waiting for a frame.
fn stopped() -> bool {
    web_sys::window()
        .and_then(|w| js_sys::Reflect::get(&w, &JsValue::from_str("__pixtoriumStopped")).ok())
        .is_some_and(|v| v.is_truthy())
}

const STOPPED: &str = "the app stopped; reload the page";

async fn sleep(ms: i32) {
    let p = js_sys::Promise::new(&mut |done, _| {
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&done, ms);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(p).await;
}

/// Waits until `n` more frames have run (input is taken in, the tree is
/// fresh); at most 10 s.
async fn frames(d: &Shared, n: u64) {
    // W-22: a hidden tab draws no frames; answer from the last one
    // rather than waiting for one.
    if web_sys::window()
        .and_then(|w| w.document())
        .is_some_and(|doc| doc.hidden())
    {
        return;
    }
    let start = d.frame();
    let t = now();
    while d.frame() < start + n && now() - t < 10_000.0 {
        d.repaint();
        sleep(8).await;
    }
}

/// Waits until queued input is taken and the app is not computing.
async fn idle(d: &Shared) -> Result<(), String> {
    let t = now();
    while d.pending() && now() - t < 10_000.0 {
        if stopped() {
            return Err(STOPPED.into());
        }
        d.repaint();
        sleep(8).await;
    }
    frames(d, 2).await;
    // Like Playwright, actions wait for what they started.
    let t = now();
    while d.busy() {
        if stopped() {
            return Err(STOPPED.into());
        }
        if now() - t > 120_000.0 {
            return Err("the app is still busy after 120 s".into());
        }
        d.repaint();
        sleep(20).await;
    }
    frames(d, 1).await;
    Ok(())
}

/// Runs a driver call (the desktop's tool names and arguments).
async fn call(d: &Shared, name: &str, a: &Value) -> Result<JsValue, String> {
    if wants_tree(a) {
        frames(d, 1).await;
    }
    match d.plan(name, a) {
        None => Err(format!(
            "unknown call {name}; use ui_snapshot, ui_state, ui_click, ui_type, ui_press, ui_drag or ui_scroll"
        )),
        Some(Err(e)) => Err(e),
        Some(Ok(Action::Snapshot)) => {
            frames(d, 2).await;
            Ok(JsValue::from_str(&d.snapshot()))
        }
        Some(Ok(Action::State)) => {
            frames(d, 1).await;
            js_sys::JSON::parse(&d.state()).map_err(|_| "the state is not JSON".to_string())
        }
        Some(Ok(Action::Input(batches, held, done))) => {
            d.enqueue(batches, held);
            idle(d).await?;
            Ok(JsValue::from_str(&done))
        }
    }
}

/// A JS value as JSON (undefined is null).
fn to_json(v: &JsValue) -> Value {
    if v.is_undefined() {
        return Value::Null;
    }
    js_sys::JSON::stringify(v)
        .ok()
        .and_then(|s| s.as_string())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

/// Merges `extra`'s fields (an options object) into `a`.
fn merged(mut a: Value, extra: &JsValue) -> Value {
    if let (Some(o), Value::Object(e)) = (a.as_object_mut(), to_json(extra)) {
        o.extend(e);
    }
    a
}

/// A promise of `f`'s answer; an error rejects it with an Error.
fn promise<F>(f: F) -> js_sys::Promise
where
    F: std::future::Future<Output = Result<JsValue, String>> + 'static,
{
    wasm_bindgen_futures::future_to_promise(async move {
        let r = if stopped() {
            Err(STOPPED.into())
        } else {
            f.await
        };
        r.map_err(|e| js_sys::Error::new(&format!("pixtorium: {e}")).into())
    })
}

type Call2 = dyn Fn(JsValue, JsValue) -> js_sys::Promise;

/// Puts `name(a, b)` on the object.
fn method(obj: &js_sys::Object, name: &str, f: Box<Call2>) {
    let c = Closure::wrap(f);
    let _ = js_sys::Reflect::set(obj, &JsValue::from_str(name), c.as_ref().unchecked_ref());
    // The object lives as long as the page.
    c.forget();
}

/// Installs `window.pixtorium` with the driver's calls.
pub fn install(d: Arc<Shared>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let obj = js_sys::Object::new();
    let m = |name: &str, f: fn(Arc<Shared>, JsValue, JsValue) -> js_sys::Promise| {
        let d = d.clone();
        method(&obj, name, Box::new(move |a, b| f(d.clone(), a, b)));
    };
    // snapshot(): the accessibility tree as text, with refs (e12).
    m("snapshot", |d, _, _| {
        promise(async move { call(&d, "ui_snapshot", &Value::Null).await })
    });
    // state(): the app's state as an object.
    m("state", |d, _, _| {
        promise(async move { call(&d, "ui_state", &Value::Null).await })
    });
    // toolCall(body): a JSON-RPC tool call (as text) answered as the
    // browser assistant's calls are; resolves to the reply's text (W-24).
    m("toolCall", |d, body, _| {
        promise(async move {
            let rx = d.push_call(body.as_string().ok_or("give the call as text")?);
            let start = now();
            loop {
                match rx.try_recv() {
                    Ok(reply) => return Ok(JsValue::from_str(&reply.unwrap_or_default())),
                    Err(std::sync::mpsc::TryRecvError::Empty) if now() - start < 120_000.0 => {
                        sleep(50).await
                    }
                    _ => return Err("no reply".to_string()),
                }
            }
        })
    });
    // click(target, {double, button, modifiers}): target is a ref, a
    // label, or {x, y}.
    m("click", |d, target, options| {
        promise(async move {
            let a = merged(target_args(&to_json(&target))?, &options);
            call(&d, "ui_click", &a).await
        })
    });
    // type(text): into the focused widget.
    m("type", |d, text, _| {
        promise(async move {
            let t = text.as_string().ok_or("type(text): give a string")?;
            call(&d, "ui_type", &json!({ "text": t })).await
        })
    });
    // key(combo): e.g. "Escape", "Ctrl+N", "Shift+Ctrl+Z".
    m("key", |d, combo, _| {
        promise(async move {
            let k = combo
                .as_string()
                .ok_or("key(combo): give a key, e.g. \"Ctrl+N\"")?;
            call(&d, "ui_press", &json!({ "key": k })).await
        })
    });
    // idle(): resolves once queued input is taken and nothing is computing.
    m("idle", |d, _, _| {
        promise(async move {
            idle(&d).await?;
            Ok(JsValue::TRUE)
        })
    });
    // waitFor(text, timeoutMs = 10000): until some widget shows the text.
    m("waitFor", |d, text, timeout| {
        promise(async move {
            let s = text.as_string().ok_or("waitFor(text): give a string")?;
            let limit = timeout.as_f64().unwrap_or(10_000.0).clamp(100.0, 600_000.0);
            let t = now();
            loop {
                frames(&d, 1).await;
                if d.shows(&s) {
                    return Ok(JsValue::TRUE);
                }
                if now() - t > limit {
                    return Err(format!("\"{s}\" did not appear in {:.0} ms", limit));
                }
                sleep(50).await;
            }
        })
    });
    // call(name, args): any desktop driver call by its tool name, e.g.
    // call("ui_drag", {label: "Opacity", to_x: 200, to_y: 40}).
    m("call", |d, name, args| {
        promise(async move {
            let n = name.as_string().ok_or("call(name, args): give a name")?;
            let a = to_json(&args);
            call(&d, &n, &a).await
        })
    });
    let _ = js_sys::Reflect::set(&window, &JsValue::from_str("pixtorium"), &obj);
}
