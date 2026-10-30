//! AI agents in the desktop app: the open tabs as an MCP [`Workspace`], and
//! a local MCP endpoint (Streamable HTTP, `POST /mcp`) that hands each
//! request to the UI thread, so an agent's edits appear in the window as
//! they happen.

// The browser build has no endpoint; only `doc_id` is used there.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use std::path::PathBuf;

use serde_json::{Map, Value};

use super::doc::Doc;
use super::marquee::Selection;
use crate::core::{Image, Mask};
use crate::engine::catalog;
use crate::engine::layers::LayerCmd;
use crate::engine::workspace::{DocInfo, EditDoc, LayerInfo, Workspace, layer_infos, make_id};
use crate::selection as sel;

pub fn doc_id(d: &Doc) -> String {
    make_id(&d.name, d.id)
}

/// Is `id` this picture? Its current id, or one it had before a save or
/// rename changed its name: the number at the end stays (so an id an agent
/// holds keeps working after `save_image` names the picture after its file).
pub fn is_doc(d: &Doc, id: &str) -> bool {
    doc_id(d) == id
        || id
            .rsplit_once('-')
            .and_then(|(_, n)| n.parse::<u64>().ok())
            .is_some_and(|n| n == d.id)
}

/// What an offloaded call changed: the image's layers and selection after
/// it, and the History labels it added.
pub type After = (crate::engine::layers::Stack, Option<Mask>, Vec<String>);

/// An agent's call to work out on a copy of one image, off the UI thread
/// (a thread on the desktop, the Web Worker in the browser: W-24).
pub struct Offload {
    /// The app's image it is for.
    pub doc: u64,
    id: String,
    body: String,
    stack: crate::engine::layers::Stack,
    selection: Option<Mask>,
    path: Option<String>,
}

/// Calls worth a worker thread: operations (some take seconds on large
/// pictures) and selections by a model. Others are quick and run in place.
pub fn offload(body: &str, docs: &[Doc], active: usize, edge: sel::Edge) -> Option<Offload> {
    let v: Value = serde_json::from_str(body).ok()?;
    if v["method"] != "tools/call" {
        return None;
    }
    let args = &v["params"]["arguments"];
    let heavy = match v["params"]["name"].as_str()? {
        "apply" => {
            let (op, params, _) = catalog::resolve(
                args["operation"].as_str()?,
                &args
                    .get("parameters")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default(),
            )
            .ok()?;
            // Operations that read other open images stay in place.
            catalog::image_refs(op, &params).is_empty()
        }
        "select" => matches!(args["shape"].as_str(), Some("subject" | "object")),
        _ => false,
    };
    if !heavy {
        return None;
    }
    let d = match args.get("image").and_then(Value::as_str) {
        Some(id) => docs.iter().find(|d| is_doc(d, id))?,
        None => docs.get(active)?,
    };
    // Under the id the call used (it may be one the picture had before a
    // rename), so the call finds it.
    let id = args
        .get("image")
        .and_then(Value::as_str)
        .map_or_else(|| doc_id(d), String::from);
    Some(Offload {
        doc: d.id,
        id,
        body: body.to_string(),
        stack: d.current_stack(),
        selection: d.selection.as_ref().map(|s| s.coverage(edge)),
        path: d.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
    })
}

impl Offload {
    /// The call as a task ([`crate::engine::work::Task::Agent`]): the same
    /// MCP code as in place, on the copy.
    pub fn input(self) -> crate::engine::work::Input {
        crate::engine::work::Input {
            task: crate::engine::work::Task::Agent {
                body: self.body,
                id: self.id,
                path: self.path,
            },
            img: Image::new(1, 1, [0; 3]),
            alpha: None,
            sel: self.selection,
            images: catalog::Images::new(),
            stack: Some(self.stack),
        }
    }
}

/// Is this agent step a change of the selection ("Select all", "Select
/// subject", "Deselect"…)? Not an operation whose name starts the same
/// way: "Selective color".
pub fn is_selection_step(label: &str) -> bool {
    label == "Deselect"
        || label == "Invert selection"
        || (label.starts_with("Select ") && label != "Select layer")
}

/// The History name of an agent step: a look by its name ("Look: Matte",
/// UX-48), any other operation with its main settings ("Light (exposure
/// 0.5)", UX-103).
pub fn history_name(label: &str) -> String {
    let (name, params) = label.split_once(" {").unwrap_or((label, ""));
    if name == "Look"
        && let Ok(v) = serde_json::from_str::<Value>(&format!("{{{params}"))
        && let Some(l) = v
            .get("look")
            .and_then(Value::as_str)
            .and_then(crate::engine::looks::history_label)
    {
        return l.to_string();
    }
    if !params.is_empty()
        && let Some(op) = crate::engine::catalog::all().find(|o| o.title == name)
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&format!("{{{params}"))
    {
        return crate::engine::catalog::history_text(op, &map);
    }
    name.to_string()
}

/// Takes what an offloaded call did into the app's image, as History steps.
pub fn adopt(d: &mut Doc, (stack, selection, labels): After) {
    // W-24: the last picture step takes the result by moving it, and the
    // layers it replaces move into Undo, so a large picture's layers are
    // not copied on the page (two copies paused it for half a second).
    let last = labels.iter().rposition(|l| !is_selection_step(l));
    let mut stack = Some(stack);
    for (i, label) in labels.iter().enumerate() {
        if is_selection_step(label) {
            d.change_selection(label, selection.clone().and_then(Selection::from_soft));
        } else {
            let short = history_name(label);
            if Some(i) == last {
                if let Some(s) = stack.take() {
                    d.set_stack_recorded(&short, s);
                }
            } else if let Some(s) = &stack {
                d.push_stack_undo(&short);
                d.set_stack(s.clone());
            }
            if selection.as_ref().map(|m| (m.w, m.h))
                != d.selection.as_ref().map(|s| (s.mask.w, s.mask.h))
            {
                d.selection = selection.clone().and_then(Selection::from_soft);
            }
        }
    }
}

/// A JSON-RPC error reply for the request `body` that could not finish.
pub fn failure(body: &str, msg: &str) -> String {
    let id = serde_json::from_str::<Value>(body)
        .map(|v| v["id"].clone())
        .unwrap_or(Value::Null);
    serde_json::json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": msg}})
        .to_string()
}

/// A tool call's failure (the call itself went through), in MCP's form.
pub fn tool_failure(body: &str, msg: &str) -> String {
    let id = serde_json::from_str::<Value>(body)
        .map(|v| v["id"].clone())
        .unwrap_or(Value::Null);
    serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {
        "content": [{"type": "text", "text": msg}], "isError": true}})
    .to_string()
}

/// The on-device model an `apply` call needs, if it needs one.
#[cfg(not(target_arch = "wasm32"))]
pub fn model_needed(body: &str) -> Option<&'static crate::ai::ModelSpec> {
    let v: Value = serde_json::from_str(body).ok()?;
    if v["method"] != "tools/call" || v["params"]["name"] != "apply" {
        return None;
    }
    let a = &v["params"]["arguments"];
    let params = a["parameters"].as_object().cloned().unwrap_or_default();
    super::ai_ui::model_for(a["operation"].as_str()?, &params)
}

/// One tab, as an agent sees it.
struct UiDoc<'a> {
    d: &'a mut Doc,
    edge: sel::Edge,
    backup: bool,
}

impl EditDoc for UiDoc<'_> {
    fn image(&self) -> Image {
        self.d.composite()
    }

    fn size(&self) -> (usize, usize) {
        (self.d.stack.w, self.d.stack.h)
    }

    fn layers(&self) -> Vec<LayerInfo> {
        layer_infos(&self.d.current_stack())
    }

    fn stack(&self) -> crate::engine::layers::Stack {
        self.d.current_stack()
    }

    fn profile_name(&self) -> Option<String> {
        self.d.stack.profile_name()
    }

    fn convert_to_srgb(&mut self) -> Option<String> {
        self.d.convert_to_srgb()
    }

    fn layer(&mut self, cmd: &LayerCmd) -> Result<Option<String>, String> {
        let sel = self.selection();
        self.d.layer_command(cmd, sel.as_ref())
    }

    fn selection(&self) -> Option<Mask> {
        self.d.selection.as_ref().map(|s| s.coverage(self.edge))
    }

    fn saved_selections(&self) -> Vec<String> {
        self.d
            .saved_selections
            .iter()
            .map(|(n, _)| n.clone())
            .collect()
    }

    fn save_selection(&mut self, name: &str) -> Result<(), String> {
        let s = self.d.selection.clone().ok_or("nothing is selected")?;
        self.d.saved_selections.retain(|(n, _)| n != name);
        self.d.saved_selections.push((name.to_string(), s));
        Ok(())
    }

    fn load_selection(&self, name: &str) -> Option<Mask> {
        self.d
            .saved_selections
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| s.coverage(self.edge))
    }

    /// Agents' selections keep their own soft edges; like any selection
    /// change they are history steps (unless nothing changes).
    fn set_selection(&mut self, label: &str, selection: Option<Mask>) {
        let new = selection.and_then(Selection::from_soft);
        if self.d.selection.as_ref().map(|x| &x.mask.data) != new.as_ref().map(|x| &x.mask.data) {
            self.d.change_selection(label, new);
        }
    }

    fn apply(
        &mut self,
        name: &str,
        params: &Map<String, Value>,
        images: &catalog::Images,
        mix: crate::engine::blend::Mix,
    ) -> Result<String, String> {
        let op = catalog::find(name)
            .ok_or_else(|| format!("unknown operation `{name}`; see list_operations"))?;
        let selection = self.selection();
        self.d
            .apply_catalog(op, params, selection.as_ref(), images, self.backup, mix)
    }

    fn undo(&mut self) -> Option<String> {
        self.d.undo()
    }

    fn redo(&mut self) -> Option<String> {
        self.d.redo()
    }

    fn history(&self) -> Vec<String> {
        self.d.history()
    }

    fn path(&self) -> Option<PathBuf> {
        self.d.path.clone()
    }

    fn dirty(&self) -> bool {
        self.d.modified
    }

    fn saved_as(&mut self, path: PathBuf) {
        if let Some(n) = path.file_name() {
            self.d.name = n.to_string_lossy().into_owned();
        }
        self.d.path = Some(path);
        self.d.saved = Some(self.d.img.clone());
        self.d.mark_clean();
    }
}

/// The app's tabs as an agent's workspace. Borrowed from the app for the
/// duration of one request.
pub struct Tabs<'a> {
    pub docs: &'a mut Vec<Doc>,
    pub active: &'a mut usize,
    pub next_id: &'a mut u64,
    pub edge: sel::Edge,
    pub backup: bool,
    /// The current tab changed (the app resets its per-tab state).
    pub switched: bool,
    /// A panel an agent asked to show, and an operation to open in it.
    pub panel: Option<super::shell::DockTab>,
    pub open: Option<(&'static catalog::Operation, Map<String, Value>)>,
    /// A tool an agent picked for the user.
    pub tool: Option<super::tools::Tool>,
}

impl Tabs<'_> {
    fn index(&self, id: &str) -> Option<usize> {
        self.docs.iter().position(|d| is_doc(d, id))
    }
}

impl Workspace for Tabs<'_> {
    fn add(&mut self, img: Image, path: Option<PathBuf>) -> String {
        self.add_layers(crate::engine::layers::Stack::new(img), path)
    }

    fn add_named(&mut self, img: Image, name: &str) -> String {
        let id = *self.next_id;
        *self.next_id += 1;
        let d = Doc::from_stack(
            id,
            name.to_string(),
            None,
            crate::engine::layers::Stack::new(img),
        );
        let did = doc_id(&d);
        self.docs.push(d);
        *self.active = self.docs.len() - 1;
        self.switched = true;
        did
    }

    fn add_layers(&mut self, stack: crate::engine::layers::Stack, path: Option<PathBuf>) -> String {
        let id = *self.next_id;
        *self.next_id += 1;
        let name = path.as_deref().and_then(|p| p.file_name()).map_or_else(
            || format!("Untitled{id}"),
            |n| n.to_string_lossy().into_owned(),
        );
        let d = Doc::from_stack(id, name, path, stack);
        let did = doc_id(&d);
        self.docs.push(d);
        *self.active = self.docs.len() - 1;
        self.switched = true;
        did
    }

    fn list(&self) -> Vec<DocInfo> {
        self.docs
            .iter()
            .map(|d| DocInfo {
                id: doc_id(d),
                width: d.img.w,
                height: d.img.h,
                path: d.path.clone(),
                dirty: d.modified,
            })
            .collect()
    }

    fn current(&self) -> Option<String> {
        self.docs.get(*self.active).map(doc_id)
    }

    fn set_current(&mut self, id: &str) {
        if let Some(i) = self.index(id)
            && i != *self.active
        {
            *self.active = i;
            self.switched = true;
        }
    }

    fn close(&mut self, id: &str) -> bool {
        let Some(i) = self.index(id) else {
            return false;
        };
        self.docs.remove(i);
        if i < *self.active || *self.active >= self.docs.len() {
            *self.active = self.active.saturating_sub(1);
        }
        self.switched = true;
        true
    }

    fn image(&self, id: &str) -> Option<Image> {
        self.index(id).map(|i| self.docs[i].composite())
    }

    fn show_panel(
        &mut self,
        panel: Option<&str>,
        open: Option<(&'static catalog::Operation, Map<String, Value>)>,
        tool: Option<&str>,
    ) -> Result<(), String> {
        use super::shell::DockTab;
        if let Some(t) = tool {
            let names: Vec<String> = super::tools::Tool::ALL
                .iter()
                .map(|t| t.name().to_ascii_lowercase())
                .collect();
            let k = names
                .iter()
                .position(|n| *n == t.to_ascii_lowercase())
                .ok_or_else(|| format!("unknown tool `{t}`; one of {}", names.join(", ")))?;
            self.tool = Some(super::tools::Tool::ALL[k]);
        }
        self.open = open;
        if let Some(panel) = panel {
            self.panel = Some(match panel {
                "operation" => DockTab::Operation,
                "gallery" => DockTab::Gallery,
                "layers" => DockTab::Layers,
                "history" => DockTab::History,
                other => {
                    return Err(format!(
                        "unknown panel `{other}`; one of operation, gallery, layers, history"
                    ));
                }
            });
        }
        Ok(())
    }

    fn doc<'a>(&'a mut self, id: Option<&str>) -> Result<(String, Box<dyn EditDoc + 'a>), String> {
        let i = match id {
            Some(id) => self.index(id).ok_or_else(|| {
                let open: Vec<_> = self.docs.iter().map(doc_id).collect();
                format!("no open image `{id}`; open: {}", open.join(", "))
            })?,
            None if self.docs.is_empty() => {
                return Err("no image is open; use open_image or new_image first".into());
            }
            None => *self.active,
        };
        let (edge, backup) = (self.edge, self.backup);
        let d = &mut self.docs[i];
        Ok((doc_id(d), Box::new(UiDoc { d, edge, backup })))
    }
}

/// A short description of a request, for the status bar.
pub fn describe(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    if v.get("method")?.as_str()? != "tools/call" {
        return None;
    }
    let p = v.get("params")?;
    let name = p.get("name")?.as_str()?;
    let args = p.get("arguments");
    Some(
        match (
            name,
            args.and_then(|a| a.get("operation"))
                .and_then(Value::as_str),
        ) {
            ("apply", Some(op)) => {
                catalog::find(op).map_or(op.to_string(), |o| o.title.to_string())
            }
            _ => name.replace('_', " "),
        },
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub use server::{AgentServer, Request};

#[cfg(not(target_arch = "wasm32"))]
mod server {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use eframe::egui;

    /// Largest request body accepted (requests carry paths, not pixels).
    const MAX_BODY: usize = 4 << 20;

    /// A JSON-RPC message for the UI thread, and where its reply goes.
    pub struct Request {
        pub body: String,
        pub reply: mpsc::Sender<Option<String>>,
    }

    /// The listening endpoint; dropping it stops the server.
    pub struct AgentServer {
        pub port: u16,
        pub requests: mpsc::Receiver<Request>,
        stop: Arc<AtomicBool>,
    }

    impl Drop for AgentServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    impl AgentServer {
        /// Listens on 127.0.0.1:`port` (local connections only).
        pub fn start(
            port: u16,
            ctx: egui::Context,
            driver: Option<Arc<super::super::driver::Shared>>,
        ) -> std::io::Result<AgentServer> {
            let listener = TcpListener::bind(("127.0.0.1", port))?;
            listener.set_nonblocking(true)?;
            let (tx, rx) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = stop.clone();
            std::thread::Builder::new()
                .name("mcp-listener".into())
                .spawn(move || {
                    while !stopped.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                let (tx, ctx) = (tx.clone(), ctx.clone());
                                let _ = std::thread::Builder::new()
                                    .name("mcp-request".into())
                                    .spawn({
                                        let driver = driver.clone();
                                        move || serve(stream, &tx, &ctx, driver.as_deref())
                                    });
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(40));
                            }
                            Err(_) => std::thread::sleep(Duration::from_millis(200)),
                        }
                    }
                })?;
            Ok(AgentServer {
                port,
                requests: rx,
                stop,
            })
        }
    }

    fn respond(s: &mut TcpStream, status: &str, ctype: &str, body: &str) {
        let _ = write!(
            s,
            "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = s.flush();
        // Close gracefully: a socket closed with request bytes still unread
        // (a reply sent before reading the body) is reset on Windows, and
        // the client loses the reply. Stop writing, then drain briefly.
        let _ = s.shutdown(std::net::Shutdown::Write);
        let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
        let mut sink = [0u8; 4096];
        while let Ok(n) = std::io::Read::read(s, &mut sink) {
            if n == 0 {
                break;
            }
        }
    }

    /// Only local web pages may call (protects against DNS rebinding); other
    /// clients send no Origin.
    fn origin_ok(origin: &str) -> bool {
        let rest = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .unwrap_or("");
        let host = rest.split(['/', ':']).next().unwrap_or("");
        matches!(host, "localhost" | "127.0.0.1" | "[::1]")
    }

    fn serve(
        mut stream: TcpStream,
        tx: &mpsc::Sender<Request>,
        ctx: &egui::Context,
        driver: Option<&super::super::driver::Shared>,
    ) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let Ok(clone) = stream.try_clone() else {
            return;
        };
        let mut r = BufReader::new(clone);
        let mut line = String::new();
        if r.read_line(&mut line).is_err() {
            return;
        }
        let mut parts = line.split_whitespace();
        let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let (mut len, mut origin) = (0usize, None::<String>);
        let mut header_bytes = 0;
        loop {
            let mut h = String::new();
            match r.read_line(&mut h) {
                Ok(0) | Err(_) => return,
                Ok(n) => header_bytes += n,
            }
            if header_bytes > 64 << 10 {
                return respond(
                    &mut stream,
                    "431 Request Header Fields Too Large",
                    "text/plain",
                    "",
                );
            }
            let h = h.trim_end();
            if h.is_empty() {
                break;
            }
            if let Some((k, v)) = h.split_once(':') {
                match k.trim().to_ascii_lowercase().as_str() {
                    "content-length" => len = v.trim().parse().unwrap_or(usize::MAX),
                    "origin" => origin = Some(v.trim().to_string()),
                    _ => {}
                }
            }
        }
        if origin.as_deref().is_some_and(|o| !origin_ok(o)) {
            return respond(
                &mut stream,
                "403 Forbidden",
                "text/plain",
                "origin not allowed",
            );
        }
        let path = path.split('?').next().unwrap_or("");
        if path != "/mcp" {
            return respond(
                &mut stream,
                "404 Not Found",
                "text/plain",
                "MCP endpoint is /mcp",
            );
        }
        if method != "POST" {
            // No server-initiated stream: every reply comes with its request.
            return respond(&mut stream, "405 Method Not Allowed", "text/plain", "");
        }
        if len > MAX_BODY {
            return respond(&mut stream, "413 Payload Too Large", "text/plain", "");
        }
        let mut body = vec![0u8; len];
        if r.read_exact(&mut body).is_err() {
            return;
        }
        let Ok(body) = String::from_utf8(body) else {
            return respond(
                &mut stream,
                "400 Bad Request",
                "text/plain",
                "body is not UTF-8",
            );
        };
        // GUI driver calls are answered here, off the UI thread.
        let msg: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        let is_list = msg["method"] == "tools/list";
        if let Some(d) = driver
            && msg["method"] == "tools/call"
            && let Some(name) = msg["params"]["name"].as_str()
            && let Some(r) = d.call(name, &msg["params"]["arguments"])
        {
            let result = match r {
                Ok(content) => serde_json::json!({"content": content, "isError": false}),
                Err(e) => {
                    serde_json::json!({"content": [{"type": "text", "text": e}], "isError": true})
                }
            };
            let reply = serde_json::json!({"jsonrpc": "2.0", "id": msg["id"], "result": result});
            return respond(
                &mut stream,
                "200 OK",
                "application/json",
                &reply.to_string(),
            );
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx
            .send(Request {
                body,
                reply: reply_tx,
            })
            .is_err()
        {
            return respond(&mut stream, "503 Service Unavailable", "text/plain", "");
        }
        ctx.request_repaint();
        match reply_rx.recv_timeout(Duration::from_secs(600)) {
            // With the driver, the editor's tools come with the ui_ tools.
            Ok(Some(json)) if is_list && driver.is_some() => {
                let mut v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
                if let Some(t) = v["result"]["tools"].as_array_mut() {
                    t.extend(super::super::driver::tools());
                }
                respond(&mut stream, "200 OK", "application/json", &v.to_string())
            }
            Ok(Some(json)) => respond(&mut stream, "200 OK", "application/json", &json),
            Ok(None) => respond(&mut stream, "202 Accepted", "text/plain", ""),
            Err(_) => respond(&mut stream, "504 Gateway Timeout", "text/plain", ""),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::origin_ok;

        #[test]
        fn only_local_origins() {
            assert!(origin_ok("http://localhost:3000"));
            assert!(origin_ok("http://127.0.0.1"));
            assert!(!origin_ok("https://evil.example"));
            assert!(!origin_ok("http://localhost.evil.example"));
        }
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    /// A picture keeps answering to the id it had before a save renamed it
    /// (the number at the end is its own); another picture's number does not.
    #[test]
    fn an_id_survives_the_picture_being_renamed() {
        let mut d = Doc::new(4, "Sample photo".into(), None, Image::new(2, 2, [0; 3]));
        let before = doc_id(&d);
        assert_eq!(before, "sample-photo-4");
        d.name = "q50.jpg".into();
        assert_eq!(doc_id(&d), "q50-4");
        assert!(is_doc(&d, "q50-4") && is_doc(&d, &before));
        assert!(!is_doc(&d, "sample-photo-5") && !is_doc(&d, "sample-photo") && !is_doc(&d, ""));
    }

    /// W-24: an offloaded call's result is adopted as one step per
    /// picture label, and Undo brings each earlier picture back (the last
    /// step moves the result in instead of copying it).
    #[test]
    fn an_offloaded_result_is_adopted_with_undo() {
        let mut d = Doc::new(1, "a".into(), None, Image::new(2, 1, [10; 3]));
        let before = d.composite().px.clone();
        let mut done = d.current_stack();
        done.set_active_pixels(Image::new(2, 1, [200; 3])).unwrap();
        adopt(&mut d, (done.clone(), None, vec!["Invert".into()]));
        assert_eq!(d.composite().px, vec![[200; 3]; 2]);
        assert_eq!(d.history(), vec!["Invert".to_string()]);
        d.undo();
        assert_eq!(d.composite().px, before);
        // Two picture steps in one call: two History entries, each undone.
        adopt(
            &mut d,
            (done, None, vec!["Look: Matte".into(), "Vignette".into()]),
        );
        assert_eq!(d.history().len(), 2);
        d.undo();
        d.undo();
        assert_eq!(d.composite().px, before);
    }

    #[test]
    fn agent_steps_are_named_like_the_apps() {
        assert!(!is_selection_step(
            r#"Selective color {"ranges":[[0,10,0,0,0]]}"#
        ));
        assert!(is_selection_step("Select subject"));
        assert!(is_selection_step("Deselect"));
        assert_eq!(
            history_name(r#"Selective color {"ranges":[[0,10,0,0,0]]}"#),
            "Selective color"
        );
        assert_eq!(history_name(r#"Look {"look":"matte"}"#), "Look: Matte");
        assert_eq!(history_name("Auto levels"), "Auto levels");
    }

    /// UX-103: repeated operations tell themselves apart.
    #[test]
    fn repeated_steps_name_their_settings() {
        assert_eq!(
            history_name(r#"Light {"exposure":0.5}"#),
            "Light (exposure 0.5)"
        );
        assert_eq!(
            history_name(r#"Light {"exposure":-0.25,"contrast":30,"image":"a-1"}"#),
            "Light (exposure -0.25, contrast 30)"
        );
        // A setting at its default says nothing.
        assert_eq!(history_name(r#"Light {"exposure":0}"#), "Light");
    }
}
