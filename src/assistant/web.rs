//! The assistant in the browser (docs/requirements/usability.md, UX-40):
//! the same loop as `run_with`, asynchronous, calling Anthropic's or
//! OpenAI's API with the user's own key straight from the page, and the
//! editor's tools through requests the app answers each frame. The
//! picture model (docs/requirements/assistant.md, AS-32) is called the
//! same way.

use std::cell::Cell;
use std::sync::mpsc::Receiver;

use eframe::wasm_bindgen::{JsCast, JsValue};
use serde_json::{Value, json};
use wasm_bindgen_futures::JsFuture;

use super::policy::{self, Event, Policy};
use super::presets::{Protocol, list_request};
use super::provider::{
    Reply, ToolDef, Turn, anthropic_body, anthropic_reply, http_problem, openai_messages,
    openai_reply, openai_tools, truncate,
};
use super::{
    CHECK_CAPTION, GUIDED, MAX_STEPS, Outcome, Step, blind, check_args, finish, material,
    model_tools, outcome, parse_tools, picture, place_args, refused, summary, system_prompt,
};
use crate::core::Rect;

/// The model the person chose, and their key.
#[derive(Clone, Debug)]
pub struct WebModel {
    pub protocol: Protocol,
    pub root: String,
    pub name: String,
    pub model: String,
    pub key: String,
}

/// The name of the web model for a server on this computer.
pub const LOCAL_SERVER: &str = "a server on this computer";

impl WebModel {
    pub fn describe(&self) -> String {
        if self.name == LOCAL_SERVER {
            return crate::i18n::en_args(
                "{model} via a server on this computer",
                &[("model", &self.model)],
            );
        }
        crate::i18n::en_args(
            "{model} via {name}",
            &[("model", &self.model), ("name", &self.name)],
        )
    }

    async fn chat(&self, turns: &[Turn], tools: &[ToolDef]) -> Result<Reply, String> {
        let root = self.root.trim_end_matches('/');
        match self.protocol {
            Protocol::Anthropic => {
                let headers = list_request(self.protocol, root, &self.key).headers;
                anthropic_reply(
                    &post_json(
                        &format!("{root}/messages"),
                        &headers,
                        &anthropic_body(&self.model, turns, tools),
                    )
                    .await?,
                )
            }
            Protocol::OpenAi => {
                let mut body = json!({
                    "model": self.model,
                    "messages": openai_messages(turns),
                    "stream": false,
                });
                if !tools.is_empty() {
                    body["tools"] = Value::Array(openai_tools(tools));
                }
                let headers = list_request(self.protocol, root, &self.key).headers;
                openai_reply(
                    &post_json(&format!("{root}/chat/completions"), &headers, &body).await?,
                )
            }
        }
    }
}

/// The picture model, with the person's key or a server on this
/// computer (AS-31, AS-32, AS-36).
#[derive(Clone, Debug)]
pub struct WebPictures {
    pub provider: String,
    pub root: String,
    pub key: String,
    pub model: String,
}

impl WebPictures {
    /// From the settings, when it can work.
    pub fn of(s: &super::ModelSettings) -> Option<WebPictures> {
        s.can_generate().then(|| WebPictures {
            provider: s.picture_provider.clone(),
            root: match s.picture_provider.as_str() {
                "openai" => picture::OPENAI_ROOT.into(),
                "local" => super::presets::api_root(&s.picture_url),
                _ => String::new(),
            },
            key: s.picture_key(),
            model: s.picture_model.clone(),
        })
    }

    /// The picture for the area and the mask (AS-30), as `Generator` does
    /// on the desktop.
    pub async fn generate(&self, prompt: &str, area: &str, mask: &str) -> Result<Vec<u8>, String> {
        use picture::{MaskStyle, decode_base64, edits_picture, edits_request};
        match self.provider.as_str() {
            "openai" | "local" => {
                let local = self.provider == "local";
                let (url, headers, content_type, body) = edits_request(
                    &self.root,
                    (!local).then_some(self.key.as_str()),
                    if local { "" } else { &self.model },
                    prompt,
                    &decode_base64(area).ok_or("bad area")?,
                    &decode_base64(mask).ok_or("bad mask")?,
                    if local {
                        MaskStyle::White
                    } else {
                        MaskStyle::Alpha
                    },
                )?;
                edits_picture(&post_bytes(&url, &headers, &content_type, &body).await?)
            }
            _ => {
                let (url, headers, body) =
                    picture::request(&self.key, &self.model, prompt, area, mask);
                picture::picture(&post_json(&url, &headers, &body).await?)
            }
        }
    }
}

/// POST raw bytes (a multipart form) and read the JSON reply.
async fn post_bytes(
    url: &str,
    headers: &[(&str, String)],
    content_type: &str,
    body: &[u8],
) -> Result<Value, String> {
    let window = web_sys::window().ok_or("no window")?;
    let h = web_sys::Headers::new().map_err(js)?;
    h.set("Content-Type", content_type).map_err(js)?;
    for (k, v) in headers {
        h.set(k, v).map_err(js)?;
    }
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_mode(web_sys::RequestMode::Cors);
    init.set_headers(&h);
    init.set_body(&js_sys::Uint8Array::from(body));
    let timer = abortable(&init);
    let req = web_sys::Request::new_with_str_and_init(url, &init).map_err(js)?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_request(&req))
        .await
        .map_err(|e| {
            answered(timer);
            failed(url, e)
        })?
        .dyn_into()
        .map_err(|_| "not a response".to_string())?;
    let status = resp.status();
    let text = JsFuture::from(resp.text().map_err(js)?)
        .await
        .map_err(|e| failed(url, e));
    answered(timer);
    let text = text?.as_string().unwrap_or_default();
    let v: Value = serde_json::from_str(&text).map_err(|_| http_problem(status, &text))?;
    if !(200..300).contains(&status) && v.get("error").is_none() {
        return Err(http_problem(status, &text));
    }
    Ok(v)
}

thread_local! {
    /// AS-84: the request in flight, to stop it; why it ended early.
    static ABORT: std::cell::RefCell<Option<web_sys::AbortController>> = const { std::cell::RefCell::new(None) };
    static ENDED: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// AS-84: how long a provider may take to answer.
const TIMEOUT_MS: i32 = 180_000;

/// AS-84: makes `init`'s request stoppable and timed; returns the
/// timer to clear once answered.
fn abortable(init: &web_sys::RequestInit) -> Option<i32> {
    let c = web_sys::AbortController::new().ok()?;
    init.set_signal(Some(&c.signal()));
    ENDED.with(|e| e.set(None));
    ABORT.with(|a| *a.borrow_mut() = Some(c.clone()));
    let late = eframe::wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
        ENDED.with(|e| e.set(Some("the provider did not answer in 3 minutes")));
        c.abort();
    });
    let id = web_sys::window()?
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            late.as_ref().unchecked_ref(),
            TIMEOUT_MS,
        )
        .ok();
    late.forget();
    id
}

fn answered(timer: Option<i32>) {
    if let (Some(id), Some(w)) = (timer, web_sys::window()) {
        w.clear_timeout_with_handle(id);
    }
    ABORT.with(|a| *a.borrow_mut() = None);
}

/// Why a request failed: stopped, too slow, or unreachable.
fn failed(url: &str, e: JsValue) -> String {
    match ENDED.with(|e| e.get()) {
        Some(why) => why.to_string(),
        None => format!("cannot reach {url}: {}", js(e)),
    }
}

/// AS-84: Stop ends the request in flight at once.
pub fn abort() {
    ENDED.with(|e| e.set(Some("stopped")));
    if let Some(c) = ABORT.with(|a| a.borrow_mut().take()) {
        c.abort();
    }
}

fn js(e: JsValue) -> String {
    e.as_string()
        .or_else(|| {
            js_sys::Reflect::get(&e, &"message".into())
                .ok()
                .and_then(|m| m.as_string())
        })
        .unwrap_or_else(|| format!("{e:?}"))
}

async fn post_json(url: &str, headers: &[(&str, String)], body: &Value) -> Result<Value, String> {
    call_json(url, headers, Some(body)).await
}

/// GET (no body) or POST (with one) and read the JSON reply.
pub async fn call_json(
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
) -> Result<Value, String> {
    let window = web_sys::window().ok_or("no window")?;
    let h = web_sys::Headers::new().map_err(js)?;
    if body.is_some() {
        h.set("Content-Type", "application/json").map_err(js)?;
    }
    for (k, v) in headers {
        h.set(k, v).map_err(js)?;
    }
    let init = web_sys::RequestInit::new();
    init.set_method(if body.is_some() { "POST" } else { "GET" });
    init.set_mode(web_sys::RequestMode::Cors);
    init.set_headers(&h);
    if let Some(b) = body {
        init.set_body(&JsValue::from_str(&b.to_string()));
    }
    let timer = abortable(&init);
    let req = web_sys::Request::new_with_str_and_init(url, &init).map_err(js)?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_request(&req))
        .await
        .map_err(|e| {
            answered(timer);
            failed(url, e)
        })?
        .dyn_into()
        .map_err(|_| "not a response".to_string())?;
    let status = resp.status();
    let text = JsFuture::from(resp.text().map_err(js)?)
        .await
        .map_err(|e| failed(url, e));
    answered(timer);
    let text = text?.as_string().unwrap_or_default();
    let v: Value = serde_json::from_str(&text).map_err(|_| http_problem(status, &text))?;
    if !(200..300).contains(&status) {
        return Err(http_problem(status, &text));
    }
    Ok(v)
}

/// Waits a moment (the app answers requests once a frame).
pub async fn sleep_ms(ms: i32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = JsFuture::from(p).await;
}

/// Sends a JSON-RPC body to the app; its reply arrives on the receiver.
pub type Send<'a> = dyn Fn(String) -> Receiver<Option<String>> + 'a;

async fn rpc(send: &Send<'_>, id: u64, method: &str, params: Value) -> Result<Value, String> {
    let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
    let rx = send(body);
    let reply = loop {
        match rx.try_recv() {
            Ok(r) => break r,
            Err(std::sync::mpsc::TryRecvError::Empty) => sleep_ms(15).await,
            Err(_) => break None,
        }
    };
    let reply = reply.ok_or("the editor did not answer")?;
    let v: Value =
        serde_json::from_str(&reply).map_err(|e| format!("bad reply from the editor: {e}"))?;
    if let Some(e) = v.get("error") {
        return Err(e["message"].as_str().unwrap_or("error").to_string());
    }
    Ok(v["result"].clone())
}

async fn call_tool(send: &Send<'_>, id: u64, name: &str, args: Value) -> Outcome {
    match rpc(
        send,
        id,
        "tools/call",
        json!({"name": name, "arguments": args}),
    )
    .await
    {
        Ok(r) => outcome(&r),
        Err(e) => Outcome {
            text: e,
            error: true,
            ..Default::default()
        },
    }
}

/// AS-20: the changed area, for the model to judge.
async fn check_view(send: &Send<'_>, id: u64, region: Option<Rect>) -> Outcome {
    let o = call_tool(send, id, "view_image", check_args(region)).await;
    if o.error {
        return call_tool(send, id + 1, "view_image", check_args(None)).await;
    }
    o
}

/// AS-30: a `generate` call, as `assistant::generate` on the desktop.
async fn generate(
    send: &Send<'_>,
    id: u64,
    g: &WebPictures,
    args: &Value,
    report: &dyn Fn(Step),
) -> Outcome {
    let prompt = args["prompt"].as_str().unwrap_or("").trim().to_string();
    report(Step::Calling("generate".into(), truncate(&prompt, 120)));
    let image = args.get("image").filter(|v| v.is_string());
    let done: Result<Outcome, String> = async {
        if prompt.is_empty() {
            return Err("generate: say what should be there (prompt)".into());
        }
        let mut ma = json!({"prompt": prompt});
        if let Some(i) = image {
            ma["image"] = i.clone();
        }
        let m = material(&call_tool(send, id, "generate_material", ma).await)?;
        let png = g.generate(&m.prompt, &m.area, &m.mask).await?;
        let mut o = call_tool(send, id + 1, "generate_place", place_args(&m, &png, image)).await;
        if !o.error {
            o.text = format!("Generated {} x {}. {}", m.rect.w, m.rect.h, o.text);
        }
        Ok(o)
    }
    .await;
    let o = done.unwrap_or_else(|e| Outcome {
        text: e,
        error: true,
        ..Default::default()
    });
    report(Step::Result(
        "generate".into(),
        truncate(&o.text, 200),
        o.error,
    ));
    o
}

fn push_check(history: &mut Vec<Turn>, o: Outcome) {
    for p in o.pictures {
        history.push(Turn::UserImage {
            caption: format!("{CHECK_CAPTION} ({})", truncate(&o.text, 200)),
            png_base64: p,
        });
    }
}

/// `assistant::run_with`, asynchronously.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    model: &WebModel,
    history: &mut Vec<Turn>,
    prompt: &str,
    send: &Send<'_>,
    report: &dyn Fn(Step),
    cancel: &Cell<bool>,
    guided: bool,
    pictures: Option<&WebPictures>,
) -> Result<String, String> {
    let prompt = if guided {
        format!("{GUIDED}\n{prompt}")
    } else {
        prompt.to_string()
    };
    // AS-114: what earlier requests worked on.
    let earlier = super::earlier_steps(history);
    let can_generate = pictures.is_some() && !guided;
    let r = rpc(send, 1, "tools/list", json!({})).await?;
    let tools = model_tools(&parse_tools(&r), can_generate, super::Eyes::default());
    if history.is_empty() {
        history.push(Turn::System(system_prompt(
            can_generate,
            super::Eyes::default(),
        )));
    }
    let state = rpc(
        send,
        2,
        "tools/call",
        json!({"name": "list_images", "arguments": {}}),
    )
    .await
    .ok()
    .and_then(|r| r["content"][0]["text"].as_str().map(String::from))
    .unwrap_or_default();
    let info = rpc(
        send,
        3,
        "tools/call",
        json!({"name": "image_info", "arguments": {}}),
    )
    .await
    .ok()
    .and_then(|r| r["content"][0]["text"].as_str().map(String::from))
    .unwrap_or_default();
    history.push(Turn::User(format!(
        "{prompt}\n\n[Open images: {}]{}",
        truncate(&state, 2000),
        super::state_note(&info)
    )));
    let mut policy = Policy::default();
    let mut repeats = super::Repeats::default();
    let mut selected = None;
    let mut next_id = 10;
    // AS-45, as in `assistant::run_with`.
    let mut last_error: Option<String> = None;
    let mut nudged = false;
    let mut wrote_files = false;
    // AS-114: where this run's edits went ("the selection (Select hair, …)").
    let mut targets: Vec<String> = Vec::new();
    for _ in 0..MAX_STEPS {
        if cancel.get() {
            return Err("Stopped.".into());
        }
        if repeats.gave_up() {
            return Err(super::REPEATING.into());
        }
        // AS-101: in the browser there are no finding models to describe
        // a picture, so a model that refuses pictures is told it cannot
        // see them.
        if super::eyes::is_blind(history) {
            super::eyes::in_words(history, &mut |_, _, _| super::eyes::NO_EYES.into());
        }
        let reply = match model.chat(history, &tools).await {
            Ok(r) => r,
            Err(e)
                if !super::eyes::is_blind(history)
                    && super::eyes::has_pictures(history)
                    && super::eyes::refuses_pictures(&e) =>
            {
                report(Step::Said(super::eyes::NOT_SEEING_WEB.into()));
                super::eyes::in_words(history, &mut |_, _, _| super::eyes::NO_EYES.into());
                continue;
            }
            Err(e) => return Err(e),
        };
        history.push(Turn::Assistant(reply.clone()));
        if reply.calls.is_empty() {
            if !nudged
                && !policy.pending
                && let Some(words) = super::answer_nudge(
                    last_error.take(),
                    &policy.record,
                    wrote_files,
                    &prompt,
                    &reply.text,
                )
                .or_else(|| super::scope_nudge(&policy.record, &targets, &reply.text, &earlier))
            {
                nudged = true;
                history.push(Turn::User(words));
                continue;
            }
            // AS-117: a selection made only to edit inside is cleared.
            if !policy.pending && super::own_selection_left(&policy.record) {
                next_id += 2;
                let o = call_tool(send, next_id, "select", json!({"shape": "none"})).await;
                if !o.error {
                    policy.step(Event::Adjust(vec!["Deselect".into()]));
                }
            }
            policy.step(Event::Answer);
            if policy.answered {
                return Ok(finish(&reply.text, &policy));
            }
            next_id += 2;
            let o = check_view(send, next_id, None).await;
            push_check(history, o);
            policy.step(Event::Check);
            continue;
        }
        if !reply.text.trim().is_empty() {
            report(Step::Said(reply.text.trim().to_string()));
        }
        let mut shown: Vec<(String, String)> = Vec::new();
        for call in &reply.calls {
            if cancel.get() {
                return Err("Stopped.".into());
            }
            next_id += 3;
            let o = if !shown.is_empty() {
                Outcome {
                    text: blind(&shown[0].0),
                    error: true,
                    ..Default::default()
                }
            } else if let Some(o) = refused(&call.name, &call.arguments, selected)
                .or_else(|| super::unasked(&call.name, &prompt))
                .or_else(|| repeats.refuse(&call.name, &call.arguments))
            {
                report(Step::Calling(call.name.clone(), summary(&call.arguments)));
                report(Step::Result(
                    call.name.clone(),
                    truncate(&o.text, 200),
                    true,
                ));
                o
            } else if call.name == "generate" {
                match pictures {
                    Some(g) => generate(send, next_id, g, &call.arguments, report).await,
                    None => Outcome {
                        text: picture::NO_KEY.into(),
                        error: true,
                        ..Default::default()
                    },
                }
            } else {
                let (name, args) = if guided && call.name == "apply" {
                    let mut a = json!({"operation": call.arguments["operation"]});
                    if let Some(p) = call.arguments.get("parameters") {
                        a["parameters"] = p.clone();
                    }
                    ("show_panel".to_string(), a)
                } else if !guided
                    && let Some(a) =
                        super::picture_call_for_layer_turn(&call.name, &call.arguments, &prompt)
                {
                    ("apply".to_string(), a)
                } else {
                    (call.name.clone(), call.arguments.clone())
                };
                report(Step::Calling(name.clone(), summary(&args)));
                let mut o = call_tool(send, next_id, &name, args.clone()).await;
                // AS-94, as in `assistant::run_with`.
                if let Some(below) = super::reselect_below(&name, &args, &o)
                    && !call_tool(
                        send,
                        next_id + 1,
                        "layer",
                        json!({"action": "select", "index": below}),
                    )
                    .await
                    .error
                {
                    o.text.push_str(&super::reselected_note(below));
                }
                report(Step::Result(
                    call.name.clone(),
                    truncate(&o.text, 200),
                    o.error,
                ));
                o
            };
            if o.selected.is_some() {
                selected = o.selected;
            }
            last_error = o.error.then(|| o.text.clone());
            wrote_files |= !o.error && super::writes_files(&call.name, &call.arguments);
            if call.name == "apply" && !o.error {
                targets.extend(super::applied_to(&o.text));
            }
            history.push(Turn::ToolResult {
                id: call.id.clone(),
                name: call.name.clone(),
                text: truncate(&o.text, 8000),
            });
            for p in &o.pictures {
                shown.push((call.name.clone(), p.clone()));
            }
            if let Some(e) = policy::event_of(&call.name, &call.arguments, &o.steps, o.error) {
                let edit = matches!(e, Event::Edit(_));
                policy.step(e);
                if edit {
                    repeats.edited();
                    next_id += 2;
                    report(Step::Calling("check".into(), "the result".into()));
                    let c = check_view(send, next_id, o.region).await;
                    report(Step::Result(
                        "check".into(),
                        truncate(&c.text, 200),
                        c.error,
                    ));
                    push_check(history, c);
                    policy.step(Event::Check);
                }
            }
        }
        for (name, data) in shown {
            history.push(Turn::UserImage {
                caption: format!("The picture from {name}:"),
                png_base64: data,
            });
        }
    }
    Err(crate::i18n::en_args(
        "Stopped after {steps} steps; ask again to continue. What it already did stays: undo it in the History tab if you do not want it.",
        &[("steps", &MAX_STEPS)],
    ))
}
