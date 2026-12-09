//! Language-model providers for the assistant: anything that speaks the
//! OpenAI chat-completions protocol with tools (Ollama, LM Studio, a
//! llama.cpp server, OpenAI itself), and Anthropic's Messages API.

use serde_json::{Value, json};

/// A tool call the model asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// What the model said: text, tool calls, or both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<ToolCall>,
    /// AS-110: on a run's last reply, the picture's History as the run left
    /// it (never sent to the model).
    pub seen: Option<Seen>,
}

/// AS-110: a picture and its History's steps, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub image: String,
    pub steps: Vec<String>,
}

/// One turn of the conversation, provider-neutral.
#[derive(Clone, Debug)]
pub enum Turn {
    System(String),
    User(String),
    /// A picture shown to the model (PNG bytes, base64), with a caption.
    UserImage {
        caption: String,
        png_base64: String,
    },
    Assistant(Reply),
    ToolResult {
        id: String,
        name: String,
        text: String,
    },
}

/// A tool as the model sees it.
#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

pub trait Provider: Send {
    fn chat(&mut self, turns: &[Turn], tools: &[ToolDef]) -> Result<Reply, String>;
    /// For the transcript: e.g. "gemma4:e4b via Ollama".
    fn describe(&self) -> String;
    /// Gets ready before a request (finds the model); a note for the
    /// transcript when it decided something.
    fn prepare(&mut self) -> Option<String> {
        None
    }
    /// AS-141: whether the model that answers was tuned on the short
    /// prompt (AS-107), so it is sent that one whatever the setting; known
    /// once [`Provider::prepare`] has found the model.
    fn short_prompt(&self) -> bool {
        false
    }
}

/// AS-141: whether a request to `provider` carries the short prompt: where
/// the settings ask for it, and always for a model tuned on it.
pub fn sends_short(setting: bool, provider: &dyn Provider) -> bool {
    setting || provider.short_prompt()
}

/// The models a local Ollama has: (installed, loaded now); None when no
/// Ollama answers at `base_url`.
#[cfg(not(target_arch = "wasm32"))]
pub fn ollama_models(base_url: &str) -> Option<(Vec<String>, Vec<String>)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_millis(1500)))
        .build()
        .into();
    let names = |path: &str| -> Option<Vec<String>> {
        let url = format!("{}{path}", base_url.trim_end_matches('/'));
        let text = agent
            .get(&url)
            .call()
            .ok()?
            .body_mut()
            .read_to_string()
            .ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        Some(
            v["models"]
                .as_array()?
                .iter()
                .filter_map(|m| m["name"].as_str().map(String::from))
                .collect(),
        )
    };
    let installed = names("/api/tags")?;
    let loaded = names("/api/ps").unwrap_or_default();
    Some((installed, loaded))
}

/// The Gemma to use from Ollama's models: one already loaded (no other
/// model is pushed out of memory), else Gemma 4 E4B, else any Gemma 4,
/// else any Gemma.
pub fn pick_gemma(installed: &[String], loaded: &[String]) -> Option<String> {
    let gemma = |n: &&String| n.to_ascii_lowercase().contains("gemma");
    loaded
        .iter()
        .find(gemma)
        .or_else(|| installed.iter().find(|n| n.as_str() == "gemma4:e4b"))
        .or_else(|| {
            installed
                .iter()
                .find(|n| n.to_ascii_lowercase().starts_with("gemma4"))
        })
        .or_else(|| installed.iter().find(gemma))
        .cloned()
}

/// Automatic: Ollama's Gemma if Ollama runs here, else the built-in model.
#[cfg(not(target_arch = "wasm32"))]
pub struct Auto {
    pub ollama_url: String,
    chosen: Option<Box<dyn Provider>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Auto {
    pub fn new(ollama_url: &str) -> Auto {
        Auto {
            ollama_url: ollama_url.to_string(),
            chosen: None,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Provider for Auto {
    fn prepare(&mut self) -> Option<String> {
        if self.chosen.is_some() {
            return None;
        }
        let found = ollama_models(&self.ollama_url).and_then(|(i, l)| pick_gemma(&i, &l));
        let p: Box<dyn Provider> = match found {
            Some(model) => Box::new(OpenAiCompatible {
                base_url: super::presets::api_root(&self.ollama_url),
                model,
                api_key: None,
                label: "Ollama".into(),
                no_thinking: true,
            }),
            None => Box::new(Builtin),
        };
        let note = format!("Using {}.", p.describe());
        self.chosen = Some(p);
        Some(note)
    }

    fn chat(&mut self, turns: &[Turn], tools: &[ToolDef]) -> Result<Reply, String> {
        self.prepare();
        self.chosen.as_mut().unwrap().chat(turns, tools)
    }

    fn short_prompt(&self) -> bool {
        self.chosen.as_ref().is_some_and(|p| p.short_prompt())
    }

    fn describe(&self) -> String {
        match &self.chosen {
            Some(p) => p.describe(),
            None => {
                crate::i18n::n_("Automatic: Ollama's Gemma if it runs here, else built in").into()
            }
        }
    }
}

/// The OpenAI chat-completions protocol.
pub struct OpenAiCompatible {
    /// The API root, e.g. http://127.0.0.1:11434/v1 (Ollama) or
    /// https://api.openai.com/v1; chat is `{base_url}/chat/completions`.
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub label: String,
    /// Ask the server not to think before answering (Ollama: reasoning
    /// models otherwise spend seconds on every step).
    pub no_thinking: bool,
}

pub fn openai_messages(turns: &[Turn]) -> Vec<Value> {
    turns
        .iter()
        .map(|t| match t {
            Turn::System(s) => json!({"role": "system", "content": s}),
            Turn::User(s) => json!({"role": "user", "content": s}),
            Turn::UserImage { caption, png_base64 } => json!({"role": "user", "content": [
                {"type": "text", "text": caption},
                {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{png_base64}")}}
            ]}),
            Turn::Assistant(r) => {
                let mut m = json!({"role": "assistant", "content": r.text});
                if !r.calls.is_empty() {
                    m["tool_calls"] = r
                        .calls
                        .iter()
                        .map(|c| {
                            json!({"id": c.id, "type": "function",
                                   "function": {"name": c.name, "arguments": c.arguments.to_string()}})
                        })
                        .collect();
                }
                m
            }
            Turn::ToolResult { id, name, text } => {
                json!({"role": "tool", "tool_call_id": id, "name": name, "content": text})
            }
        })
        .collect()
}

pub fn openai_tools(tools: &[ToolDef]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}}))
        .collect()
}

/// Reads a chat-completions response.
pub fn openai_reply(v: &Value) -> Result<Reply, String> {
    if let Some(e) = v.get("error") {
        return Err(format!(
            "model: {}",
            e.get("message")
                .and_then(Value::as_str)
                .unwrap_or(&e.to_string())
        ));
    }
    let m = &v["choices"][0]["message"];
    if m.is_null() {
        return Err(format!(
            "model: unexpected reply {}",
            truncate(&v.to_string(), 300)
        ));
    }
    let text = m["content"].as_str().unwrap_or("").to_string();
    let calls = m["tool_calls"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .filter_map(|(k, c)| {
                    let f = &c["function"];
                    let name = f["name"].as_str()?.to_string();
                    // Arguments come as a JSON string (OpenAI) or an object
                    // (some servers).
                    let arguments = match &f["arguments"] {
                        Value::String(s) => serde_json::from_str(s).unwrap_or(json!({})),
                        Value::Null => json!({}),
                        other => other.clone(),
                    };
                    let id = c["id"]
                        .as_str()
                        .map(String::from)
                        .unwrap_or_else(|| format!("call_{k}"));
                    Some(ToolCall {
                        id,
                        name,
                        arguments,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Reply {
        text,
        calls,
        seen: None,
    })
}

/// AS-84: a failed reply in words: an HTML page (a gateway or proxy
/// error) is summarized rather than shown raw.
pub fn http_problem(status: u16, body: &str) -> String {
    let t = body.trim_start();
    if t.starts_with('<') {
        format!(
            "{status}: the server answered with a web page instead of data (often a gateway or proxy error); try again in a moment"
        )
    } else {
        format!("{status}: {}", truncate(body, 300))
    }
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn post_json(url: &str, headers: &[(&str, String)], body: &Value) -> Result<Value, String> {
    call_json(url, headers, Some(body))
}

/// AS-84: how long a hosted model may keep the assistant waiting for its
/// reply. A model on this computer (Ollama, the built-in one) may be slow
/// on a CPU, so it gets [`LOCAL_REPLY_SECS`]; Stop ends either at once.
pub const HOSTED_REPLY_SECS: u64 = 90;
pub const LOCAL_REPLY_SECS: u64 = 600;

/// The reply wait for a model at `root` (AS-84).
pub fn reply_secs(root: &str) -> u64 {
    if super::presets::is_local_root(root) {
        LOCAL_REPLY_SECS
    } else {
        HOSTED_REPLY_SECS
    }
}

/// AS-84: a request that ran out of time, in words.
pub fn too_slow(secs: u64) -> String {
    format!(
        "The model did not answer in {secs} seconds, so the assistant gave up waiting. Try again in a moment, or choose another model in the assistant's settings."
    )
}

/// POST and read the JSON reply, giving up after `secs` without one.
#[cfg(not(target_arch = "wasm32"))]
fn post_json_within(
    url: &str,
    headers: &[(&str, String)],
    body: &Value,
    secs: u64,
) -> Result<Value, String> {
    call_json_within(url, headers, Some(body), secs)
}

/// GET (no body) or POST (with one) and read the JSON reply.
#[cfg(not(target_arch = "wasm32"))]
pub fn call_json(
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
) -> Result<Value, String> {
    call_json_within(url, headers, body, if body.is_some() { 600 } else { 20 })
}

/// `call_json`, giving up after `secs`: the error then says so in words.
#[cfg(not(target_arch = "wasm32"))]
pub fn call_json_within(
    url: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
    secs: u64,
) -> Result<Value, String> {
    let late = |e: ureq::Error| match e {
        ureq::Error::Timeout(_) => too_slow(secs),
        e => format!("reading the reply: {e}"),
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(secs)))
        .http_status_as_error(false)
        .build()
        .into();
    let sent = match body {
        Some(b) => {
            let mut req = agent.post(url).header("Content-Type", "application/json");
            for (k, v) in headers {
                req = req.header(*k, v);
            }
            req.send(b.to_string().as_bytes())
        }
        None => {
            let mut req = agent.get(url);
            for (k, v) in headers {
                req = req.header(*k, v);
            }
            req.call()
        }
    };
    let mut resp = sent.map_err(|e| match e {
        ureq::Error::Timeout(_) => too_slow(secs),
        e => format!("cannot reach {url}: {e}"),
    })?;
    let status = resp.status();
    let text = resp
        .body_mut()
        .with_config()
        .limit(64 << 20)
        .read_to_string()
        .map_err(late)?;
    let v: Value =
        serde_json::from_str(&text).map_err(|_| format!("{status}: {}", truncate(&text, 300)))?;
    if !status.is_success() && v.get("error").is_none() {
        return Err(format!("{status}: {}", truncate(&text, 300)));
    }
    if !status.is_success() {
        return Err(format!(
            "{status}: {}",
            truncate(&v["error"].to_string(), 300)
        ));
    }
    Ok(v)
}

impl OpenAiCompatible {
    /// AS-120: whether the answer is asked for with a grammar: a model on
    /// this computer behind llama-server (the built-in one, or any local
    /// server when `PIXTORIUM_GRAMMAR=1`), with tools.
    #[cfg(not(target_arch = "wasm32"))]
    fn wants_grammar(&self, tools: &[ToolDef]) -> bool {
        !tools.is_empty()
            && std::env::var_os("PIXTORIUM_NO_GRAMMAR").is_none()
            && (self.label == "built in"
                || std::env::var("PIXTORIUM_GRAMMAR").is_ok_and(|v| v == "1"))
    }

    /// AS-120: the server's own rendering of the turns and the tools, then
    /// the answer to it under a grammar made from the tools' contract
    /// (lazy: it starts at the first tool call), read back into words and
    /// calls. An error when the server does not take it.
    #[cfg(not(target_arch = "wasm32"))]
    fn chat_with_grammar(&self, turns: &[Turn], tools: &[ToolDef]) -> Result<Reply, String> {
        let root = self.base_url.trim_end_matches('/');
        let root = root.strip_suffix("/v1").unwrap_or(root);
        // Only a model whose template writes a call as the grammar does.
        let props = call_json_within(&format!("{root}/props"), &[], None, 20)?;
        if !props["chat_template"]
            .as_str()
            .is_some_and(|t| t.contains("<function=") && t.contains(super::grammar::TRIGGER))
        {
            return Err("the server's chat template writes calls another way".into());
        }
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        let grammar = super::grammar::build(&names).ok_or("no grammar for these tools")?;
        let ask = |path: &str, body: Value, secs: u64| -> Result<Value, String> {
            let r = call_json_within(&format!("{root}{path}"), &[], Some(&body), secs)?;
            match r.get("error") {
                Some(e) => Err(e["message"]
                    .as_str()
                    .map_or_else(|| e.to_string(), String::from)),
                None => Ok(r),
            }
        };
        let rendered = ask(
            "/apply-template",
            json!({"messages": openai_messages(turns), "tools": openai_tools(tools)}),
            20,
        )?;
        let prompt = rendered["prompt"]
            .as_str()
            .ok_or("the server wrote no prompt")?;
        let answer = ask(
            "/completion",
            json!({"prompt": prompt, "grammar": grammar, "grammar_lazy": true,
                   "grammar_triggers": [{"type": 2, "value": super::grammar::TRIGGER}],
                   "n_predict": 2048, "cache_prompt": true, "stream": false}),
            reply_secs(&self.base_url),
        )?;
        let said = answer["content"]
            .as_str()
            .ok_or("the server gave no answer")?;
        let (text, calls) = super::grammar::parse(said);
        Ok(Reply {
            text,
            calls,
            seen: None,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Provider for OpenAiCompatible {
    fn chat(&mut self, turns: &[Turn], tools: &[ToolDef]) -> Result<Reply, String> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.wants_grammar(tools)
            && let Ok(reply) = self.chat_with_grammar(turns, tools)
        {
            return Ok(reply);
        }
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let mut body =
            json!({"model": self.model, "messages": openai_messages(turns), "stream": false});
        if !tools.is_empty() {
            body["tools"] = Value::Array(openai_tools(tools));
        }
        if self.no_thinking {
            body["reasoning_effort"] = json!("none");
        }
        let headers: Vec<(&str, String)> = self
            .api_key
            .iter()
            .map(|k| ("Authorization", format!("Bearer {k}")))
            .collect();
        let mut reply = openai_reply(&post_json_within(
            &url,
            &headers,
            &body,
            reply_secs(&self.base_url),
        )?)?;
        // AS-108: a local model's template writes a yes or no as True or
        // False (the built-in model, Ollama's and the evaluation's alike).
        for c in &mut reply.calls {
            as_the_template_wrote(c);
        }
        Ok(reply)
    }

    fn describe(&self) -> String {
        crate::i18n::en_args(
            "{model} via {label}",
            &[("model", &self.model), ("label", &self.label)],
        )
    }
}

/// The built-in model (see `local`), started when first asked.
#[cfg(not(target_arch = "wasm32"))]
pub struct Builtin;

#[cfg(not(target_arch = "wasm32"))]
impl Provider for Builtin {
    fn chat(&mut self, turns: &[Turn], tools: &[ToolDef]) -> Result<Reply, String> {
        let port = super::local::ensure_running()?;
        // AS-109: the fixed prompt is read once, not once a start.
        let _ = super::local::prepare_prefix(port, turns, tools);
        OpenAiCompatible {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            // llama-server serves the one model it loaded.
            model: "local".into(),
            api_key: None,
            label: "built in".into(),
            no_thinking: false,
        }
        .chat(turns, tools)
    }

    fn short_prompt(&self) -> bool {
        super::local::tuned()
    }

    fn describe(&self) -> String {
        crate::i18n::en_args(
            "{model} (built in)",
            &[("model", &super::local::running_model().0)],
        )
    }
}

/// AS-108: a model's call read as a local model's chat template writes
/// it: the template writes a yes or no as `True` or `False`, and with the
/// short tools (no kinds) the server passes it on as text. An argument the
/// editor's schema says is true or false and was written so becomes one;
/// anything else stays as written (a number in quotes is the model's slip,
/// which the editor refuses in words).
pub fn as_the_template_wrote(call: &mut ToolCall) {
    let Some(schemas) = crate::mcp::argument_schemas(&call.name) else {
        return;
    };
    let Some(args) = call.arguments.as_object_mut() else {
        return;
    };
    for (k, v) in args.iter_mut() {
        if schemas.get(k).and_then(|p| p["type"].as_str()) != Some("boolean") {
            continue;
        }
        match v.as_str().map(str::trim) {
            Some("True") | Some("true") => *v = Value::Bool(true),
            Some("False") | Some("false") => *v = Value::Bool(false),
            _ => {}
        }
    }
}

/// Anthropic's Messages API (bring your own key).
pub struct Anthropic {
    pub model: String,
    pub api_key: String,
}

pub fn anthropic_body(model: &str, turns: &[Turn], tools: &[ToolDef]) -> Value {
    let mut system = String::new();
    let mut msgs: Vec<Value> = Vec::new();
    let mut push = |role: &str, block: Value| {
        // Consecutive blocks of one role share a message.
        if let Some(last) = msgs.last_mut()
            && last["role"] == role
        {
            last["content"].as_array_mut().unwrap().push(block);
            return;
        }
        msgs.push(json!({"role": role, "content": [block]}));
    };
    for t in turns {
        match t {
            Turn::System(s) => system.push_str(s),
            Turn::User(s) => push("user", json!({"type": "text", "text": s})),
            Turn::UserImage {
                caption,
                png_base64,
            } => {
                push("user", json!({"type": "text", "text": caption}));
                push(
                    "user",
                    json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png_base64}}),
                );
            }
            Turn::Assistant(r) => {
                if !r.text.is_empty() {
                    push("assistant", json!({"type": "text", "text": r.text}));
                }
                for c in &r.calls {
                    push(
                        "assistant",
                        json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments}),
                    );
                }
            }
            Turn::ToolResult { id, text, .. } => push(
                "user",
                json!({"type": "tool_result", "tool_use_id": id, "content": text}),
            ),
        }
    }
    let tools: Vec<Value> = tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
        .collect();
    // AS-143: the prompt is read once and reused. Anthropic keeps what it
    // read only up to a marked block: one mark ends the tools and the system
    // prompt (the same for every request while the settings stay), one the
    // conversation so far, which each later request of it starts with.
    let keep = json!({"type": "ephemeral"});
    if let Some(last) = msgs
        .last_mut()
        .and_then(|m| m["content"].as_array_mut())
        .and_then(|c| c.last_mut())
    {
        last["cache_control"] = keep.clone();
    }
    let mut body = json!({"model": model, "max_tokens": 4096, "messages": msgs, "tools": tools});
    if !system.is_empty() {
        body["system"] = json!([{"type": "text", "text": system, "cache_control": keep}]);
    }
    body
}

pub fn anthropic_reply(v: &Value) -> Result<Reply, String> {
    if let Some(e) = v.get("error") {
        return Err(format!(
            "model: {}",
            e.get("message")
                .and_then(Value::as_str)
                .unwrap_or(&e.to_string())
        ));
    }
    let mut r = Reply::default();
    for b in v["content"].as_array().ok_or("model: no content")? {
        match b["type"].as_str() {
            Some("text") => r.text.push_str(b["text"].as_str().unwrap_or("")),
            Some("tool_use") => r.calls.push(ToolCall {
                id: b["id"].as_str().unwrap_or("").into(),
                name: b["name"].as_str().unwrap_or("").into(),
                arguments: b["input"].clone(),
            }),
            _ => {}
        }
    }
    Ok(r)
}

#[cfg(not(target_arch = "wasm32"))]
impl Provider for Anthropic {
    fn chat(&mut self, turns: &[Turn], tools: &[ToolDef]) -> Result<Reply, String> {
        let headers = [
            ("x-api-key", self.api_key.clone()),
            ("anthropic-version", "2023-06-01".to_string()),
        ];
        anthropic_reply(&post_json_within(
            "https://api.anthropic.com/v1/messages",
            &headers,
            &anthropic_body(&self.model, turns, tools),
            HOSTED_REPLY_SECS,
        )?)
    }

    fn describe(&self) -> String {
        crate::i18n::en_args("{model} via Anthropic", &[("model", &self.model)])
    }
}

/// The picture model, with the person's Google key (AS-31).
#[cfg(not(target_arch = "wasm32"))]
pub struct GeminiPictures {
    pub key: String,
    pub model: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl super::picture::Generator for GeminiPictures {
    fn generate(&self, prompt: &str, area: &str, mask: &str) -> Result<Vec<u8>, String> {
        let (url, headers, body) =
            super::picture::request(&self.key, &self.model, prompt, area, mask);
        super::picture::picture(&post_json(&url, &headers, &body)?)
    }

    fn describe(&self) -> String {
        crate::i18n::en_args("{model} via Google", &[("model", &self.model)])
    }
}

/// A picture model behind OpenAI's `images/edits` protocol: OpenAI
/// itself, or stable-diffusion.cpp's server on this computer (AS-36).
#[cfg(not(target_arch = "wasm32"))]
pub struct EditsPictures {
    pub root: String,
    pub key: Option<String>,
    pub model: String,
    pub style: super::picture::MaskStyle,
    pub label: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl super::picture::Generator for EditsPictures {
    fn generate(&self, prompt: &str, area: &str, mask: &str) -> Result<Vec<u8>, String> {
        use super::picture::{decode_base64, edits_picture, edits_request};
        let area = decode_base64(area).ok_or("bad area")?;
        let mask = decode_base64(mask).ok_or("bad mask")?;
        let (url, headers, content_type, body) = edits_request(
            &self.root,
            self.key.as_deref(),
            &self.model,
            prompt,
            &area,
            &mask,
            self.style,
        )?;
        edits_picture(&post_bytes(&url, &headers, &content_type, &body)?)
    }

    fn describe(&self) -> String {
        if self.model.is_empty() {
            self.label.clone()
        } else {
            crate::i18n::en_args(
                "{model} via {label}",
                &[("model", &self.model), ("label", &self.label)],
            )
        }
    }
}

/// POST raw bytes (a multipart form) and read the JSON reply.
#[cfg(not(target_arch = "wasm32"))]
pub fn post_bytes(
    url: &str,
    headers: &[(&str, String)],
    content_type: &str,
    body: &[u8],
) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(600)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut req = agent.post(url).header("Content-Type", content_type);
    for (k, v) in headers {
        req = req.header(*k, v);
    }
    let mut resp = req
        .send(body)
        .map_err(|e| format!("cannot reach {url}: {e}"))?;
    let status = resp.status();
    let text = resp
        .body_mut()
        .with_config()
        .limit(64 << 20)
        .read_to_string()
        .map_err(|e| format!("reading the reply: {e}"))?;
    let v: Value =
        serde_json::from_str(&text).map_err(|_| format!("{status}: {}", truncate(&text, 300)))?;
    if !status.is_success() && v.get("error").is_none() {
        return Err(format!("{status}: {}", truncate(&text, 300)));
    }
    Ok(v)
}

/// OM-29: the generator that ships with the app: started when a picture is
/// asked for (within the card's budget), used like a server on this computer.
#[cfg(not(target_arch = "wasm32"))]
pub struct BuiltInPictures;

#[cfg(not(target_arch = "wasm32"))]
impl super::picture::Generator for BuiltInPictures {
    fn generate(&self, prompt: &str, area: &str, mask: &str) -> Result<Vec<u8>, String> {
        let root = super::generator::ensure_running()?;
        let inner = EditsPictures {
            root: super::presets::api_root(&root),
            key: None,
            model: String::new(),
            style: super::picture::MaskStyle::White,
            label: "the built-in picture model".into(),
        };
        let r = super::picture::Generator::generate(&inner, prompt, area, mask);
        super::generator::used();
        r
    }

    fn describe(&self) -> String {
        format!("{} (on this computer)", super::generator::NAME)
    }
}

/// The picture model the settings name, when it can work (AS-31, AS-36).
#[cfg(not(target_arch = "wasm32"))]
pub fn make_generator(
    s: &super::ModelSettings,
) -> Option<Box<dyn super::picture::Generator + Send>> {
    use super::picture::{self, MaskStyle};
    if !s.can_generate() {
        return None;
    }
    Some(match s.picture_provider.as_str() {
        "openai" => Box::new(EditsPictures {
            root: picture::OPENAI_ROOT.into(),
            key: Some(s.picture_key()),
            model: s.picture_model.clone(),
            style: MaskStyle::Alpha,
            label: "OpenAI".into(),
        }),
        "builtin" => Box::new(BuiltInPictures),
        "local" => Box::new(EditsPictures {
            root: super::presets::api_root(&s.picture_url),
            key: None,
            model: String::new(),
            style: MaskStyle::White,
            label: "a server on this computer".into(),
        }),
        _ => Box::new(GeminiPictures {
            key: s.picture_key(),
            model: s.picture_model.clone(),
        }),
    })
}

#[cfg(test)]
mod tests {
    /// AS-108: a local model's True and False are read as the editor's
    /// schema gives the argument; anything else stays as written.
    #[test]
    fn a_built_in_call_is_read_as_its_template_writes_it() {
        let mut c = ToolCall {
            id: "1".into(),
            name: "macro".into(),
            arguments: serde_json::json!({"action": "batch", "white_background": "True", "subfolders": "False",
                                          "long_side": "800", "format": "jpg", "keep_whole": "yes"}),
        };
        as_the_template_wrote(&mut c);
        let a = &c.arguments;
        assert_eq!(a["white_background"], serde_json::json!(true));
        assert_eq!(a["subfolders"], serde_json::json!(false));
        // A number in quotes is the model's slip, not the template's: kept.
        assert_eq!(a["long_side"], serde_json::json!("800"));
        assert_eq!(a["format"], serde_json::json!("jpg"));
        // Not a yes or no the template writes: left for the editor to refuse.
        assert_eq!(a["keep_whole"], serde_json::json!("yes"));
    }

    use super::*;

    /// AS-84: an HTML error page is summarized; other bodies are
    /// shown, shortened.
    #[test]
    fn error_pages_are_said_in_words() {
        let page = "<!DOCTYPE html><html><head><title>502 Bad Gateway</title></head><body>nginx</body></html>";
        let said = http_problem(502, page);
        assert!(
            said.starts_with("502: the server answered with a web page"),
            "{said}"
        );
        assert!(!said.contains("<html"), "{said}");
        assert_eq!(
            http_problem(400, r#"{"error":"bad"}"#),
            r#"400: {"error":"bad"}"#
        );
    }

    #[test]
    fn openai_round_trip_of_tool_calls() {
        let v = json!({"choices": [{"message": {"role": "assistant", "content": "",
            "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "apply", "arguments": "{\"operation\":\"invert\"}"}},
                           {"function": {"name": "undo", "arguments": {"steps": 1}}}]}}]});
        let r = openai_reply(&v).unwrap();
        assert_eq!(r.calls.len(), 2);
        assert_eq!(r.calls[0].arguments["operation"], "invert");
        assert_eq!(r.calls[1].arguments["steps"], 1);
        assert_eq!(r.calls[1].id, "call_1");
        let msgs = openai_messages(&[
            Turn::Assistant(r),
            Turn::ToolResult {
                id: "c1".into(),
                name: "apply".into(),
                text: "ok".into(),
            },
        ]);
        assert_eq!(
            msgs[0]["tool_calls"][0]["function"]["arguments"],
            "{\"operation\":\"invert\"}"
        );
        assert_eq!(msgs[1]["role"], "tool");
        assert!(
            openai_reply(&json!({"error": {"message": "model not found"}}))
                .unwrap_err()
                .contains("not found")
        );
    }

    /// A one-shot HTTP server on this computer: answers each connection
    /// with the next canned (status, body) and hands back the requests.
    fn mock_server(
        replies: Vec<(u16, &'static str)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, body) in replies {
                let (mut c, _) = listener.accept().unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                // Read the head, then as much body as it announces.
                loop {
                    let n = c.read(&mut chunk).unwrap();
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let want = text
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if buf.len() >= end + 4 + want || n == 0 {
                            break;
                        }
                    } else if n == 0 {
                        break;
                    }
                }
                seen.push(String::from_utf8_lossy(&buf).to_string());
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                c.write_all(reply.as_bytes()).unwrap();
            }
            seen
        });
        (url, handle)
    }

    #[test]
    fn an_openai_compatible_server_is_asked_and_answers() {
        let (url, seen) = mock_server(vec![
            (
                200,
                r#"{"choices":[{"message":{"role":"assistant","content":"Done."}}]}"#,
            ),
            (401, r#"{"error":{"message":"bad key"}}"#),
            (500, "upstream exploded"),
        ]);
        let mut p = OpenAiCompatible {
            base_url: format!("{url}/v1/"),
            model: "m1".into(),
            api_key: Some("sk-test".into()),
            label: "test".into(),
            no_thinking: true,
        };
        let tools = [ToolDef {
            name: "apply".into(),
            description: "d".into(),
            schema: json!({"type": "object"}),
        }];
        let r = p.chat(&[Turn::User("hi".into())], &tools).unwrap();
        assert_eq!(r.text, "Done.");
        assert_eq!(p.describe(), "m1 via test");
        let e = p.chat(&[Turn::User("hi".into())], &[]).unwrap_err();
        assert!(e.starts_with("401") && e.contains("bad key"), "{e}");
        let e = p.chat(&[Turn::User("hi".into())], &[]).unwrap_err();
        assert!(e.starts_with("500") && e.contains("exploded"), "{e}");
        let seen = seen.join().unwrap();
        assert!(
            seen[0].starts_with("POST /v1/chat/completions"),
            "{}",
            seen[0]
        );
        let lower = seen[0].to_ascii_lowercase();
        assert!(
            lower.contains("authorization: bearer sk-test"),
            "{}",
            seen[0]
        );
        let body: Value = serde_json::from_str(seen[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["model"], "m1");
        assert_eq!(body["reasoning_effort"], "none");
        assert_eq!(body["tools"][0]["function"]["name"], "apply");
        assert!(!seen[1].contains("\"tools\""), "no tools, none sent");
    }

    /// AS-120: a local model's answer is asked for under a grammar from the
    /// server's own rendering, and read back into words and calls; a server
    /// that does not take that is asked the ordinary way.
    #[test]
    fn a_local_model_is_asked_under_a_grammar_and_falls_back() {
        let tools = [ToolDef {
            name: "macro".into(),
            description: "d".into(),
            schema: json!({"type": "object"}),
        }];
        let mut p = OpenAiCompatible {
            base_url: String::new(),
            model: "local".into(),
            api_key: None,
            label: "built in".into(),
            no_thinking: false,
        };
        let (url, seen) = mock_server(vec![
            (200, r#"{"chat_template":"<tool_call>\n<function=x>"}"#),
            (200, r#"{"prompt":"<|im_start|>user\nhi<|im_end|>\n"}"#),
            (
                200,
                r#"{"content":"Copying.\n\n<tool_call>\n<function=macro>\n<parameter=action>\nbatch\n</parameter>\n<parameter=long_side>\n800\n</parameter>\n</function>\n</tool_call>"}"#,
            ),
        ]);
        p.base_url = format!("{url}/v1");
        let r = p.chat(&[Turn::User("hi".into())], &tools).unwrap();
        assert_eq!(r.text, "Copying.");
        assert_eq!(r.calls[0].name, "macro");
        assert_eq!(
            r.calls[0].arguments,
            json!({"action": "batch", "long_side": 800})
        );
        let seen = seen.join().unwrap();
        assert!(seen[0].starts_with("GET /props"), "{}", seen[0]);
        assert!(seen[1].starts_with("POST /apply-template"), "{}", seen[1]);
        assert!(seen[2].starts_with("POST /completion"), "{}", seen[2]);
        let body: Value = serde_json::from_str(seen[2].split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["grammar_lazy"], json!(true));
        assert_eq!(body["grammar_triggers"][0]["value"], json!("<tool_call>"));
        assert!(
            body["grammar"]
                .as_str()
                .unwrap()
                .contains("<parameter=long_side>")
        );
        // A template that writes calls another way, or a server that does not
        // take it: the ordinary request answers.
        let (url, seen) = mock_server(vec![
            (200, r#"{"chat_template":"<start_function_call>"}"#),
            (
                200,
                r#"{"choices":[{"message":{"role":"assistant","content":"Done."}}]}"#,
            ),
        ]);
        p.base_url = format!("{url}/v1");
        let r = p.chat(&[Turn::User("hi".into())], &tools).unwrap();
        assert_eq!(r.text, "Done.");
        let seen = seen.join().unwrap();
        assert!(
            seen[1].starts_with("POST /v1/chat/completions"),
            "{}",
            seen[1]
        );
        // Another provider is not asked this way.
        p.label = "Ollama".into();
        assert!(!p.wants_grammar(&tools));
        assert!(!p.wants_grammar(&[]));
    }

    /// AS-84: a provider that never answers is given up after the bound,
    /// in words; a model on this computer is given longer.
    #[test]
    fn a_silent_provider_is_given_up_in_words() {
        let quiet = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", quiet.local_addr().unwrap());
        let held = std::thread::spawn(move || quiet.accept().map(|(s, _)| s));
        let t = std::time::Instant::now();
        let e = call_json_within(&url, &[], Some(&json!({})), 1).unwrap_err();
        assert_eq!(e, too_slow(1));
        assert!(e.contains("did not answer in 1 seconds"), "{e}");
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        drop(held.join());
        assert_eq!(reply_secs("https://api.deepseek.com/v1"), HOSTED_REPLY_SECS);
        assert_eq!(reply_secs("http://127.0.0.1:11434/v1"), LOCAL_REPLY_SECS);
    }

    #[test]
    fn json_calls_report_unreachable_servers_and_plain_replies() {
        // GET with a header, reading JSON.
        let (url, seen) = mock_server(vec![(200, r#"{"models":[]}"#)]);
        let v = call_json(&format!("{url}/api/tags"), &[("X-Test", "1".into())], None).unwrap();
        assert_eq!(v["models"], json!([]));
        assert!(seen.join().unwrap()[0].starts_with("GET /api/tags"));
        // Nothing listens there.
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", dead.local_addr().unwrap());
        drop(dead);
        let e = call_json(&url, &[], None).unwrap_err();
        assert!(e.starts_with("cannot reach"), "{e}");
        // Raw bytes: a form posted, JSON back; an error page is shown short.
        let (url, seen) = mock_server(vec![(200, r#"{"data":[1]}"#), (502, "Bad gateway")]);
        let v = post_bytes(
            &url,
            &[("Authorization", "Bearer k".into())],
            "multipart/form-data; boundary=x",
            b"--x--",
        )
        .unwrap();
        assert_eq!(v["data"], json!([1]));
        let e = post_bytes(&url, &[], "text/plain", b"x").unwrap_err();
        assert!(e.starts_with("502") && e.contains("Bad gateway"), "{e}");
        let seen = seen.join().unwrap();
        assert!(
            seen[0]
                .to_ascii_lowercase()
                .contains("content-type: multipart/form-data")
        );
    }

    #[test]
    fn a_loaded_gemma_is_preferred_then_e4b() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let installed = s(&["qwen3:14b", "gemma4:26b", "gemma4:e4b", "gemma3:4b"]);
        assert_eq!(
            pick_gemma(&installed, &s(&["gemma4:26b"])).as_deref(),
            Some("gemma4:26b")
        );
        assert_eq!(
            pick_gemma(&installed, &s(&["qwen3:14b"])).as_deref(),
            Some("gemma4:e4b")
        );
        assert_eq!(
            pick_gemma(&s(&["gemma4:26b", "gemma3:4b"]), &[]).as_deref(),
            Some("gemma4:26b")
        );
        assert_eq!(
            pick_gemma(&s(&["gemma3:4b"]), &[]).as_deref(),
            Some("gemma3:4b")
        );
        assert_eq!(pick_gemma(&s(&["qwen3:14b"]), &[]), None);
    }

    #[test]
    fn anthropic_groups_blocks_by_role() {
        let turns = [
            Turn::System("be brief".into()),
            Turn::User("invert it".into()),
            Turn::Assistant(Reply {
                text: "Sure".into(),
                calls: vec![ToolCall {
                    id: "t1".into(),
                    name: "apply".into(),
                    arguments: json!({}),
                }],
                ..Default::default()
            }),
            Turn::ToolResult {
                id: "t1".into(),
                name: "apply".into(),
                text: "done".into(),
            },
        ];
        let b = anthropic_body("m", &turns, &[]);
        assert_eq!(b["system"][0]["text"], "be brief");
        assert_eq!(b["messages"].as_array().unwrap().len(), 3);
        // AS-143: the fixed start (tools and system prompt) and the
        // conversation so far are each marked to be kept, and nothing else:
        // a later request that starts the same is read from what was kept.
        let keep = json!({"type": "ephemeral"});
        assert_eq!(b["system"][0]["cache_control"], keep);
        assert_eq!(b["messages"][2]["content"][0]["cache_control"], keep);
        assert_eq!(b.to_string().matches("cache_control").count(), 2);
        // The next request of the conversation starts with the same bytes
        // but for the mark, which moves to the new end.
        let mut more = turns.to_vec();
        more.push(Turn::User("and again".into()));
        let next = anthropic_body("m", &more, &[]);
        assert_eq!(next["system"], b["system"]);
        let mut was = b["messages"][2].clone();
        was["content"][0]
            .as_object_mut()
            .unwrap()
            .remove("cache_control");
        assert_eq!(next["messages"][2]["content"][0], was["content"][0]);
        assert_eq!(next["messages"][2]["content"][1]["cache_control"], keep);
        assert_eq!(next.to_string().matches("cache_control").count(), 2);
        // Without a system prompt none is sent (an empty block is refused).
        assert!(
            anthropic_body("m", &[Turn::User("hi".into())], &[])
                .get("system")
                .is_none()
        );
        assert_eq!(b["messages"][1]["content"][1]["type"], "tool_use");
        assert_eq!(b["messages"][2]["content"][0]["type"], "tool_result");
        let r = anthropic_reply(&json!({"content": [{"type": "text", "text": "Hi"}, {"type": "tool_use", "id": "x", "name": "undo", "input": {"steps": 2}}]})).unwrap();
        assert_eq!(
            (r.text.as_str(), r.calls[0].arguments["steps"].as_i64()),
            ("Hi", Some(2))
        );
    }
}
