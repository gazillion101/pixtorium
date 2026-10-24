//! The GUI driver: Playwright-style testing of the real window, for an AI
//! agent or a script. It reads egui's accessibility tree (the counterpart
//! of the DOM) for `snapshot`, puts real mouse and keyboard events into
//! egui's input for `click`, `type`, `press`, `drag`, `scroll`, takes the
//! rendered frame for `screenshot`, and waits for text or quiet with
//! `wait_for`.
//!
//! The core (the plugin, the tree, turning a call into input) is shared.
//! On the desktop, `--driver PORT` serves it over MCP: the tools run on the
//! HTTP request's thread and block until the app is idle, so the UI thread
//! never waits for them. In the browser (docs/requirements/site.md, W-22)
//! nothing may block: `web_driver` exposes the same calls as promises on
//! `window.pixtorium`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::json;

/// One accessible widget.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: u64,
    pub role: String,
    pub label: String,
    pub value: String,
    pub rect: Option<egui::Rect>,
    pub disabled: bool,
    pub selected: bool,
    pub focused: bool,
    pub children: Vec<u64>,
}

#[derive(Default)]
struct Inner {
    /// Input to feed, one batch per frame, with the modifier keys held
    /// down during that frame.
    queue: VecDeque<(Vec<Event>, Modifiers)>,
    nodes: HashMap<u64, Node>,
    root: Option<u64>,
    /// Short refs (e1, e2, …) for egui's long widget ids, kept for the
    /// session so a ref stays valid while its widget exists.
    short: HashMap<u64, u64>,
    long: HashMap<u64, u64>,
    frame: u64,
    #[cfg(not(target_arch = "wasm32"))]
    shot: Option<egui::ColorImage>,
    /// The app's state for `state`, and whether it is busy.
    state: String,
    busy: bool,
    /// Tool calls from the page's `toolCall`, as the browser assistant
    /// makes them (W-24's tests), and where each reply goes.
    #[cfg(target_arch = "wasm32")]
    calls: VecDeque<(String, std::sync::mpsc::Sender<Option<String>>)>,
}

/// What the plugin and the tools share.
pub struct Shared {
    inner: Mutex<Inner>,
    ctx: egui::Context,
}

/// What a call does, once its arguments are understood.
pub(crate) enum Action {
    /// Answer with the accessibility tree.
    Snapshot,
    /// Answer with the app's state.
    State,
    /// Feed input, a batch per frame, with these modifier keys held down
    /// throughout (as `RawInput::modifiers`), then answer with the text.
    Input(Vec<Vec<Event>>, Modifiers, String),
}

impl Shared {
    pub fn new(ctx: &egui::Context) -> Arc<Shared> {
        let s = Arc::new(Shared {
            inner: Mutex::new(Inner::default()),
            ctx: ctx.clone(),
        });
        ctx.enable_accesskit();
        ctx.add_plugin(DriverPlugin(s.clone()));
        s
    }

    /// The app's view of itself, set every frame.
    pub fn set_state(&self, state: String, busy: bool) {
        if let Ok(mut i) = self.inner.lock() {
            i.state = state;
            i.busy = busy;
        }
    }

    /// Queues a tool call for the app, which answers on the receiver.
    #[cfg(target_arch = "wasm32")]
    pub fn push_call(&self, body: String) -> std::sync::mpsc::Receiver<Option<String>> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.with(|i| i.calls.push_back((body, tx)));
        self.ctx.request_repaint();
        rx
    }

    /// The tool calls queued since the last frame.
    #[cfg(target_arch = "wasm32")]
    pub fn take_calls(&self) -> Vec<(String, std::sync::mpsc::Sender<Option<String>>)> {
        self.with(|i| i.calls.drain(..).collect())
    }

    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        let mut i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut i)
    }

    /// Frames run so far.
    pub(crate) fn frame(&self) -> u64 {
        self.with(|i| i.frame)
    }

    /// Input still waiting to be fed.
    pub(crate) fn pending(&self) -> bool {
        self.with(|i| !i.queue.is_empty())
    }

    /// The app is computing something (an operation, a model, the assistant).
    pub(crate) fn busy(&self) -> bool {
        self.with(|i| i.busy)
    }

    pub(crate) fn repaint(&self) {
        self.ctx.request_repaint();
    }

    /// Queues input, a batch per frame, with `held` held down throughout.
    pub(crate) fn enqueue(&self, batches: Vec<Vec<Event>>, held: Modifiers) {
        self.with(|i| i.queue.extend(batches.into_iter().map(|b| (b, held))));
        self.ctx.request_repaint();
    }

    /// W-26: reads the widget tree as last published (its nodes, root,
    /// and how many trees have been published).
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn read_tree<T>(&self, f: impl FnOnce(&HashMap<u64, Node>, Option<u64>) -> T) -> T {
        self.with(|i| f(&i.nodes, i.root))
    }

    /// The tree as text (see `snapshot_text`).
    pub(crate) fn snapshot(&self) -> String {
        let t = self.with(|i| snapshot_text(&i.nodes, i.root, &i.short));
        if t.is_empty() {
            "The window has no accessible content yet.".into()
        } else {
            t
        }
    }

    pub(crate) fn state(&self) -> String {
        self.with(|i| i.state.clone())
    }

    /// Some widget says (or holds) this text.
    pub(crate) fn shows(&self, s: &str) -> bool {
        let s = s.to_lowercase();
        self.with(|i| {
            i.nodes.values().any(|n| {
                node_name(n).to_lowercase().contains(&s) || n.value.to_lowercase().contains(&s)
            })
        })
    }
}

struct DriverPlugin(Arc<Shared>);

impl egui::Plugin for DriverPlugin {
    fn debug_name(&self) -> &'static str {
        "pixtorium-driver"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let mut i = self.0.inner.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(not(target_arch = "wasm32"))]
        for e in &input.events {
            if let Event::Screenshot { image, .. } = e {
                i.shot = Some((**image).clone());
            }
        }
        if let Some((batch, held)) = i.queue.pop_front() {
            input.events.extend(batch);
            // The keys are down for the whole action, as egui reads them
            // (`InputState::modifiers`), not only on its events.
            input.modifiers |= held;
        }
        i.frame += 1;
        if !i.queue.is_empty() {
            ctx.request_repaint();
        }
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        let Some(update) = &output.platform_output.accesskit_update else {
            return;
        };
        let mut i = self.0.inner.lock().unwrap_or_else(|e| e.into_inner());
        i.nodes.clear();
        let focus = update.focus.0;
        for (id, n) in &update.nodes {
            i.nodes.insert(
                id.0,
                Node {
                    id: id.0,
                    role: format!("{:?}", n.role()),
                    label: n.label().unwrap_or_default().to_string(),
                    value: n
                        .value()
                        .map(String::from)
                        .or_else(|| n.numeric_value().map(|v| format!("{v}")))
                        .unwrap_or_default(),
                    rect: n.bounds().map(|b| {
                        egui::Rect::from_min_max(
                            pos2(b.x0 as f32, b.y0 as f32),
                            pos2(b.x1 as f32, b.y1 as f32),
                        )
                    }),
                    disabled: n.is_disabled(),
                    selected: n.is_selected().unwrap_or(false)
                        || matches!(n.toggled(), Some(egui::accesskit::Toggled::True)),
                    focused: id.0 == focus,
                    children: n.children().iter().map(|c| c.0).collect(),
                },
            );
        }
        i.root = update.tree.as_ref().map(|t| t.root.0);
        let ids: Vec<u64> = i.nodes.keys().copied().collect();
        for id in ids {
            if !i.short.contains_key(&id) {
                let n = i.short.len() as u64 + 1;
                i.short.insert(id, n);
                i.long.insert(n, id);
            }
        }
    }
}

/// Text without icon glyphs (Phosphor icons are private-use characters).
pub fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| !('\u{e000}'..='\u{f8ff}').contains(c))
        .collect::<String>()
        .trim()
        .to_string()
}

/// What a node says: its label, or for text, its value.
pub(crate) fn node_name(n: &Node) -> String {
    if !n.label.is_empty() {
        plain(&n.label)
    } else if n.role == "Label" {
        plain(&n.value)
    } else {
        String::new()
    }
}

/// The tree as indented text with a ref per node, like Playwright's
/// accessibility snapshot. Unlabeled containers are skipped (their
/// children are shown in their place), and so are text runs (their text
/// is the label's).
pub fn snapshot_text(
    nodes: &HashMap<u64, Node>,
    root: Option<u64>,
    short: &HashMap<u64, u64>,
) -> String {
    fn walk(
        nodes: &HashMap<u64, Node>,
        short: &HashMap<u64, u64>,
        id: u64,
        depth: usize,
        out: &mut String,
    ) {
        let Some(n) = nodes.get(&id) else { return };
        if n.role == "TextRun" {
            return;
        }
        let nm = node_name(n);
        let shown = !nm.is_empty()
            || !matches!(
                n.role.as_str(),
                "GenericContainer" | "Unknown" | "Window" | "Pane" | "Label"
            );
        let next = if shown {
            let role = if n.role == "Label" {
                "text".to_string()
            } else {
                n.role.to_ascii_lowercase()
            };
            out.push_str(&"  ".repeat(depth));
            out.push_str(&format!("- {role}"));
            if !nm.is_empty() {
                out.push_str(&format!(" \"{}\"", nm.replace('"', "\\\"")));
            }
            if n.role != "Label" && !n.value.is_empty() {
                out.push_str(&format!(
                    " value=\"{}\"",
                    plain(&n.value).replace('"', "\\\"")
                ));
            }
            let mut flags = vec![format!(
                "ref=e{}",
                short.get(&n.id).copied().unwrap_or(n.id)
            )];
            if n.disabled {
                flags.push("disabled".into());
            }
            if n.selected {
                flags.push("selected".into());
            }
            if n.focused {
                flags.push("focused".into());
            }
            out.push_str(&format!(" [{}]\n", flags.join(", ")));
            depth + 1
        } else {
            depth
        };
        for c in &n.children {
            walk(nodes, short, *c, next, out);
        }
    }
    let mut out = String::new();
    if let Some(r) = root {
        walk(nodes, short, r, 0, &mut out);
    }
    out
}

/// The tools the driver adds to the MCP endpoint.
#[cfg(not(target_arch = "wasm32"))]
pub fn tools() -> Vec<Value> {
    let target = json!({
        "ref": {"type": "string", "description": "A node from snapshot, e.g. e12"},
        "label": {"type": "string", "description": "Or: the first node whose label contains this text"},
        "x": {"type": "number"}, "y": {"type": "number"}
    });
    let with = |extra: Value| {
        let mut t = target.clone();
        for (k, v) in extra.as_object().unwrap() {
            t[k] = v.clone();
        }
        t
    };
    vec![
        json!({"name": "ui_snapshot", "description": "The app's window as an accessibility tree: role, label, value and a ref for each widget (like a DOM snapshot). Use the refs with ui_click and the other ui_ tools.", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "ui_click", "description": "Clicks a widget (by ref or label) or a point (x, y in window points).", "inputSchema": {"type": "object", "properties": with(json!({"double": {"type": "boolean"}, "button": {"type": "string", "enum": ["left", "right"]}, "modifiers": {"type": "string", "description": "e.g. shift, ctrl+shift"}}))}}),
        json!({"name": "ui_type", "description": "Types text into the focused widget (click a text field first).", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}}),
        json!({"name": "ui_press", "description": "Presses a key, e.g. Enter, Escape, A, F2, with modifiers (ctrl, shift, alt; ctrl is Cmd on a Mac).", "inputSchema": {"type": "object", "properties": {"key": {"type": "string"}, "modifiers": {"type": "string"}}, "required": ["key"]}}),
        json!({"name": "ui_drag", "description": "Drags from one point or widget to another (to_x, to_y or to_ref), holding modifiers (e.g. shift) down throughout.", "inputSchema": {"type": "object", "properties": with(json!({"to_ref": {"type": "string"}, "to_x": {"type": "number"}, "to_y": {"type": "number"}, "steps": {"type": "integer"}, "modifiers": {"type": "string", "description": "e.g. shift, ctrl+shift"}}))}}),
        json!({"name": "ui_scroll", "description": "Scrolls (or with ctrl, zooms) at a widget or point.", "inputSchema": {"type": "object", "properties": with(json!({"dx": {"type": "number"}, "dy": {"type": "number"}, "modifiers": {"type": "string"}}))}}),
        json!({"name": "ui_screenshot", "description": "A picture of the window as rendered (PNG). Optional crop to a widget (ref) or x, y, width, height; max_size scales it down.", "inputSchema": {"type": "object", "properties": {"ref": {"type": "string"}, "x": {"type": "number"}, "y": {"type": "number"}, "width": {"type": "number"}, "height": {"type": "number"}, "max_size": {"type": "integer"}}}}),
        json!({"name": "ui_wait_for", "description": "Waits until some text appears (text) or disappears (gone), or until the app is idle (nothing being computed). Timeout in seconds, default 10.", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}, "gone": {"type": "string"}, "idle": {"type": "boolean"}, "timeout": {"type": "number"}}}}),
        json!({"name": "ui_state", "description": "The app's state: open images, active tab, History, layers, tool, selection, open operation, message.", "inputSchema": {"type": "object", "properties": {}}}),
    ]
}

/// Modifier names, leniently: unknown words are ignored.
fn modifiers(s: Option<&str>) -> Modifiers {
    let mut m = Modifiers::NONE;
    for part in s.unwrap_or("").split(['+', ' ', ',']) {
        match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "command" => m |= Modifiers::COMMAND,
            "shift" => m |= Modifiers::SHIFT,
            "alt" | "option" => m |= Modifiers::ALT,
            _ => {}
        }
    }
    m
}

/// A key with its modifiers, like "Ctrl+N", "Shift+Ctrl+Z", "Escape",
/// "F2" or "Ctrl++" (ctrl is Cmd on a Mac). Strict: an unknown key or
/// modifier is an error.
pub(crate) fn parse_combo(s: &str) -> Result<(Key, Modifiers), String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("give a key, e.g. Enter or Ctrl+N".into());
    }
    if let Some(k) = key_named(s) {
        return Ok((k, Modifiers::NONE));
    }
    // "Ctrl++": the key is the last "+".
    let (mods, key) = match s.strip_suffix("++") {
        Some(m) => (m, "+"),
        None => s.rsplit_once('+').ok_or(format!("unknown key {s}"))?,
    };
    let key = key.trim();
    let k = key_named(key).ok_or(format!("unknown key \"{key}\" in {s}"))?;
    let mut m = Modifiers::NONE;
    for part in mods.split('+') {
        m |= match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "command" => Modifiers::COMMAND,
            "shift" => Modifiers::SHIFT,
            "alt" | "option" => Modifiers::ALT,
            other => return Err(format!("unknown modifier \"{other}\" in {s}")),
        };
    }
    Ok((k, m))
}

/// A key by its name, in any case ("n" is N).
fn key_named(s: &str) -> Option<Key> {
    Key::from_name(s).or_else(|| Key::from_name(&s.to_ascii_uppercase()))
}

/// A ref from a snapshot ("e12") to its number.
fn parse_ref(r: &str) -> Result<u64, String> {
    r.trim_start_matches('e')
        .parse()
        .map_err(|_| format!("bad ref {r}"))
}

/// A string naming a widget: a ref ("e12") or else a label.
fn looks_like_ref(s: &str) -> bool {
    s.len() > 1 && s.starts_with('e') && s[1..].chars().all(|c| c.is_ascii_digit())
}

/// Where a call aims, as arguments: a string is a ref ("e12") or a
/// label; an object is passed as it is ({ref}, {label} or {x, y}).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn target_args(v: &Value) -> Result<Value, String> {
    match v {
        Value::String(s) if s.trim().is_empty() => Err("give a ref or a label".into()),
        Value::String(s) if looks_like_ref(s) => Ok(serde_json::json!({ "ref": s })),
        Value::String(s) => Ok(serde_json::json!({ "label": s })),
        Value::Object(_) => Ok(v.clone()),
        _ => Err("give a ref (e12), a label, or {x, y}".into()),
    }
}

/// The node a ref or label names in the tree. A label matches its exact
/// text first, then the smallest widget whose label contains it.
fn find_node(
    nodes: &HashMap<u64, Node>,
    long: &HashMap<u64, u64>,
    by_ref: Option<&str>,
    by_label: Option<&str>,
) -> Result<Option<Node>, String> {
    if let Some(r) = by_ref {
        let n = parse_ref(r)?;
        let id = long.get(&n).copied().unwrap_or(n);
        return nodes
            .get(&id)
            .cloned()
            .map(Some)
            .ok_or(format!("no node {r} now; take a new ui_snapshot"));
    }
    let Some(label) = by_label else {
        return Ok(None);
    };
    let l = label.to_lowercase();
    let mut hits: Vec<&Node> = nodes
        .values()
        .filter(|n| {
            n.role != "TextRun" && node_name(n).to_lowercase().contains(&l) && n.rect.is_some()
        })
        .collect();
    hits.sort_by_key(|n| {
        (
            node_name(n).to_lowercase() != l,
            (n.rect.map_or(0.0, |r| r.area()) as i64),
        )
    });
    hits.first()
        .map(|n| Some((*n).clone()))
        .ok_or(format!("no widget labeled like \"{label}\""))
}

/// The call names a widget, so the tree must be fresh before it is planned.
pub(crate) fn wants_tree(a: &Value) -> bool {
    ["ref", "label", "to_ref"]
        .iter()
        .any(|k| a.get(k).and_then(Value::as_str).is_some())
}

impl Shared {
    fn find(&self, a: &Value, ref_key: &str) -> Result<Option<Node>, String> {
        let by_ref = a.get(ref_key).and_then(Value::as_str);
        let by_label = if ref_key == "ref" {
            a.get("label").and_then(Value::as_str)
        } else {
            None
        };
        self.with(|i| find_node(&i.nodes, &i.long, by_ref, by_label))
    }

    /// The point a tool aims at: a widget's center, or x, y.
    fn point(&self, a: &Value, ref_key: &str, xk: &str, yk: &str) -> Result<Pos2, String> {
        if let Some(n) = self.find(a, ref_key)? {
            let r = n.rect.ok_or("that widget has no position")?;
            if n.disabled {
                return Err(format!("\"{}\" is disabled", n.label));
            }
            // W-22: aim at the part of the widget that can be
            // hit (its rect as its scroll area clips it), and only when no
            // menu or window lies over it there.
            // SAFETY: the value is an egui widget id, read from the
            // accessibility tree egui built from it.
            let id = unsafe { egui::Id::from_high_entropy_bits(n.id) };
            if let Some(resp) = self.ctx.read_response(id) {
                let hit = resp.interact_rect;
                if !hit.is_positive() {
                    return Err(format!(
                        "\"{}\" is scrolled out of view; scroll it into view first",
                        n.label
                    ));
                }
                let p = hit.center();
                if self.ctx.layer_id_at(p).is_some_and(|l| l != resp.layer_id) {
                    return Err(format!(
                        "\"{}\" is covered by a menu or window there; close it first",
                        n.label
                    ));
                }
                return Ok(p);
            }
            return Ok(r.center());
        }
        match (
            a.get(xk).and_then(Value::as_f64),
            a.get(yk).and_then(Value::as_f64),
        ) {
            (Some(x), Some(y)) => Ok(pos2(x as f32, y as f32)),
            _ => Err("give a ref, a label, or x and y".into()),
        }
    }

    /// Turns a call into what to do, resolving refs and labels against the
    /// current tree (when `wants_tree`, let a frame run first); an error for
    /// a malformed call, None when `name` is not one of these.
    pub(crate) fn plan(&self, name: &str, a: &Value) -> Option<Result<Action, String>> {
        Some(match name {
            "ui_snapshot" => Ok(Action::Snapshot),
            "ui_state" => Ok(Action::State),
            "ui_click" => (|| {
                let p = self.point(a, "ref", "x", "y")?;
                let m = modifiers(a.get("modifiers").and_then(Value::as_str));
                let button = if a.get("button").and_then(Value::as_str) == Some("right") {
                    PointerButton::Secondary
                } else {
                    PointerButton::Primary
                };
                let press = |pressed| Event::PointerButton {
                    pos: p,
                    button,
                    pressed,
                    modifiers: m,
                };
                let mut batches = vec![
                    vec![Event::PointerMoved(p)],
                    vec![press(true)],
                    vec![press(false)],
                ];
                if a.get("double").and_then(Value::as_bool).unwrap_or(false) {
                    batches.extend([vec![press(true)], vec![press(false)]]);
                }
                Ok(Action::Input(
                    batches,
                    m,
                    format!("Clicked at ({:.0}, {:.0}).", p.x, p.y),
                ))
            })(),
            "ui_type" => (|| {
                let t = a.get("text").and_then(Value::as_str).ok_or("give text")?;
                Ok(Action::Input(
                    vec![vec![Event::Text(t.to_string())]],
                    Modifiers::NONE,
                    format!("Typed {} characters.", t.chars().count()),
                ))
            })(),
            "ui_press" => (|| {
                let name = a.get("key").and_then(Value::as_str).ok_or("give a key")?;
                let (key, combo) = parse_combo(name)?;
                let m = combo | modifiers(a.get("modifiers").and_then(Value::as_str));
                let ev = |pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: m,
                };
                Ok(Action::Input(
                    vec![vec![ev(true)], vec![ev(false)]],
                    m,
                    format!("Pressed {name}."),
                ))
            })(),
            "ui_drag" => (|| {
                let from = self.point(a, "ref", "x", "y")?;
                let to = match self.find(a, "to_ref")? {
                    Some(n) => n.rect.ok_or("no position")?.center(),
                    None => match (
                        a.get("to_x").and_then(Value::as_f64),
                        a.get("to_y").and_then(Value::as_f64),
                    ) {
                        (Some(x), Some(y)) => pos2(x as f32, y as f32),
                        _ => return Err("give to_ref or to_x and to_y".into()),
                    },
                };
                let steps = a
                    .get("steps")
                    .and_then(Value::as_u64)
                    .unwrap_or(8)
                    .clamp(1, 100) as usize;
                let m = modifiers(a.get("modifiers").and_then(Value::as_str));
                let press = |pos, pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: m,
                };
                let mut batches = vec![vec![Event::PointerMoved(from)], vec![press(from, true)]];
                for k in 1..=steps {
                    batches.push(vec![Event::PointerMoved(
                        from + (to - from) * (k as f32 / steps as f32),
                    )]);
                }
                batches.push(vec![press(to, false)]);
                Ok(Action::Input(
                    batches,
                    m,
                    format!(
                        "Dragged from ({:.0}, {:.0}) to ({:.0}, {:.0}).",
                        from.x, from.y, to.x, to.y
                    ),
                ))
            })(),
            "ui_scroll" => (|| {
                let p = self.point(a, "ref", "x", "y")?;
                let d = vec2(
                    a.get("dx").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    a.get("dy").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                );
                let m = modifiers(a.get("modifiers").and_then(Value::as_str));
                Ok(Action::Input(
                    vec![
                        vec![Event::PointerMoved(p)],
                        vec![Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: d,
                            modifiers: m,
                            phase: egui::TouchPhase::Move,
                        }],
                    ],
                    m,
                    format!("Scrolled by ({}, {}).", d.x, d.y),
                ))
            })(),
            _ => return None,
        })
    }
}

/// The desktop's blocking calls (the MCP endpoint's thread waits).
#[cfg(not(target_arch = "wasm32"))]
impl Shared {
    /// Waits until `n` more frames have run (input is taken in, the tree
    /// is fresh).
    fn frames(&self, n: u64) {
        let start = self.frame();
        let t = Instant::now();
        while self.frame() < start + n && t.elapsed() < Duration::from_secs(10) {
            self.repaint();
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// Feeds input, a batch per frame, and waits until it is all taken.
    fn feed(&self, batches: Vec<Vec<Event>>, held: Modifiers) {
        self.enqueue(batches, held);
        let t = Instant::now();
        while self.pending() && t.elapsed() < Duration::from_secs(10) {
            self.ctx.request_repaint();
            std::thread::sleep(Duration::from_millis(8));
        }
        self.frames(2);
        // Like Playwright, actions wait for what they started: an
        // operation, a model, the assistant.
        let t = Instant::now();
        while self.busy() && t.elapsed() < Duration::from_secs(120) {
            self.ctx.request_repaint();
            std::thread::sleep(Duration::from_millis(20));
        }
        self.frames(1);
    }

    fn screenshot(&self, a: &Value) -> Result<Vec<Value>, String> {
        self.with(|i| i.shot = None);
        self.ctx
            .send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        let t = Instant::now();
        let img = loop {
            self.ctx.request_repaint();
            if let Some(img) = self.with(|i| i.shot.take()) {
                break img;
            }
            if t.elapsed() > Duration::from_secs(10) {
                return Err("no screenshot came back (is the window shown?)".into());
            }
            std::thread::sleep(Duration::from_millis(15));
        };
        // Points to pixels.
        let ppp = img.size[0] as f32 / self.ctx.content_rect().width().max(1.0);
        if wants_tree(a) {
            self.frames(1);
        }
        let crop = match self.find(a, "ref")? {
            Some(n) => n.rect,
            None => match (a.get("x"), a.get("y"), a.get("width"), a.get("height")) {
                (Some(x), Some(y), Some(w), Some(h)) => Some(egui::Rect::from_min_size(
                    pos2(
                        x.as_f64().unwrap_or(0.0) as f32,
                        y.as_f64().unwrap_or(0.0) as f32,
                    ),
                    vec2(
                        w.as_f64().unwrap_or(0.0) as f32,
                        h.as_f64().unwrap_or(0.0) as f32,
                    ),
                )),
                _ => None,
            },
        };
        let (w, h) = (img.size[0], img.size[1]);
        let mut rgb = crate::core::Image::new(w, h, [0, 0, 0]);
        for (k, p) in img.pixels.iter().enumerate() {
            rgb.px[k] = [p.r(), p.g(), p.b()];
        }
        if let Some(r) = crop {
            let x0 = ((r.min.x * ppp).max(0.0) as usize).min(w.saturating_sub(1));
            let y0 = ((r.min.y * ppp).max(0.0) as usize).min(h.saturating_sub(1));
            let cw = ((r.width() * ppp) as usize).clamp(1, w - x0);
            let ch = ((r.height() * ppp) as usize).clamp(1, h - y0);
            rgb = crate::ops::transform::clip(
                &rgb,
                crate::core::Rect {
                    x: x0,
                    y: y0,
                    w: cw,
                    h: ch,
                },
            )
            .ok_or("crop is outside the window")?;
        }
        if let Some(m) = a.get("max_size").and_then(Value::as_u64) {
            rgb = crate::engine::thumbnail(&rgb, m as usize);
        }
        let png =
            crate::formats::encode(&rgb, crate::formats::Format::Png).map_err(|e| e.to_string())?;
        let data = crate::mcp::base64(&png);
        Ok(vec![
            json!({"type": "text", "text": format!("{} x {} pixels ({} points to a pixel).", rgb.w, rgb.h, ppp)}),
            json!({"type": "image", "data": data, "mimeType": "image/png"}),
        ])
    }

    fn wait_for(&self, a: &Value) -> Result<String, String> {
        let timeout = Duration::from_secs_f64(
            a.get("timeout")
                .and_then(Value::as_f64)
                .unwrap_or(10.0)
                .clamp(0.1, 600.0),
        );
        let t = Instant::now();
        loop {
            self.frames(1);
            let ok = match (
                a.get("text").and_then(Value::as_str),
                a.get("gone").and_then(Value::as_str),
            ) {
                (Some(s), _) => self.shows(s),
                (None, Some(s)) => !self.shows(s),
                _ => !self.busy(),
            } && (!a.get("idle").and_then(Value::as_bool).unwrap_or(false)
                || !self.busy());
            if ok {
                return Ok(format!("Done after {:.1} s.", t.elapsed().as_secs_f32()));
            }
            if t.elapsed() > timeout {
                return Err(format!(
                    "Still waiting after {:.0} s.",
                    timeout.as_secs_f32()
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Runs a driver tool; None when `name` is not one.
    pub fn call(&self, name: &str, a: &Value) -> Option<Result<Vec<Value>, String>> {
        let text = |s: String| vec![json!({"type": "text", "text": s})];
        match name {
            "ui_screenshot" => return Some(self.screenshot(a)),
            "ui_wait_for" => return Some(self.wait_for(a).map(text)),
            _ => {}
        }
        if wants_tree(a) && matches!(name, "ui_click" | "ui_drag" | "ui_scroll") {
            self.frames(1);
        }
        Some(self.plan(name, a)?.map(|action| match action {
            Action::Snapshot => {
                self.frames(2);
                text(self.snapshot())
            }
            Action::State => {
                self.frames(1);
                text(self.state())
            }
            Action::Input(batches, held, done) => {
                self.feed(batches, held);
                text(done)
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u64, role: &str, label: &str, children: Vec<u64>) -> Node {
        Node {
            id,
            role: role.into(),
            label: label.into(),
            value: String::new(),
            rect: None,
            disabled: false,
            selected: false,
            focused: false,
            children,
        }
    }

    #[test]
    fn snapshots_show_labeled_widgets_with_refs_and_skip_bare_containers() {
        let mut nodes = HashMap::new();
        nodes.insert(1, node(1, "Window", "", vec![2]));
        nodes.insert(2, node(2, "GenericContainer", "", vec![3, 4]));
        nodes.insert(3, node(3, "Button", "Apply", vec![]));
        let mut slider = node(4, "Slider", "Opacity", vec![]);
        slider.value = "50".into();
        slider.disabled = true;
        nodes.insert(4, slider);
        let mut text = node(5, "Label", "", vec![6]);
        text.value = "Hello".into();
        nodes.insert(5, text);
        nodes.insert(6, node(6, "TextRun", "", vec![]));
        nodes.get_mut(&2).unwrap().children.push(5);
        let short: HashMap<u64, u64> = [(3, 1), (4, 2), (5, 3)].into();
        let s = snapshot_text(&nodes, Some(1), &short);
        assert_eq!(
            s,
            "- button \"Apply\" [ref=e1]\n- slider \"Opacity\" value=\"50\" [ref=e2, disabled]\n- text \"Hello\" [ref=e3]\n"
        );
        assert_eq!(plain("\u{e1a0} Layers"), "Layers");
    }

    #[test]
    fn modifier_names() {
        assert_eq!(
            modifiers(Some("ctrl+shift")),
            Modifiers::COMMAND | Modifiers::SHIFT
        );
        assert_eq!(modifiers(None), Modifiers::NONE);
    }

    /// A drag or press with modifiers holds them down for its frames, as
    /// egui's input state reads them (Shift-drags, Ctrl+I not being I).
    #[test]
    fn modifiers_are_held_through_an_action() {
        let ctx = egui::Context::default();
        let d = Shared::new(&ctx);
        let held_per_frame = |batches: Vec<Vec<Event>>, held| {
            d.enqueue(batches, held);
            let mut seen = Vec::new();
            for _ in 0..12 {
                let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                    seen.push(ui.input(|i| (i.modifiers, i.pointer.primary_down())));
                });
            }
            seen
        };
        let a = json!({"x": 10.0, "y": 10.0, "to_x": 60.0, "to_y": 30.0, "steps": 4, "modifiers": "shift"});
        let Some(Ok(Action::Input(batches, held, _))) = d.plan("ui_drag", &a) else {
            panic!("a drag")
        };
        assert_eq!(held, Modifiers::SHIFT);
        let seen = held_per_frame(batches, held);
        let dragging: Vec<_> = seen.iter().filter(|(_, down)| *down).collect();
        assert!(!dragging.is_empty());
        assert!(dragging.iter().all(|(m, _)| m.shift), "{seen:?}");
        assert!(!seen.last().unwrap().0.shift, "let go after");
        let Some(Ok(Action::Input(batches, held, _))) =
            d.plan("ui_press", &json!({"key": "Ctrl+I"}))
        else {
            panic!("a press")
        };
        let seen = held_per_frame(batches, held);
        assert!(seen.iter().any(|(m, _)| m.command), "{seen:?}");
    }

    #[test]
    fn key_combos() {
        assert_eq!(parse_combo("Escape"), Ok((Key::Escape, Modifiers::NONE)));
        assert_eq!(parse_combo("Ctrl+N"), Ok((Key::N, Modifiers::COMMAND)));
        assert_eq!(parse_combo("ctrl+n"), Ok((Key::N, Modifiers::COMMAND)));
        assert_eq!(
            parse_combo("Shift+Ctrl+Z"),
            Ok((Key::Z, Modifiers::COMMAND | Modifiers::SHIFT))
        );
        assert_eq!(parse_combo("Alt+F2"), Ok((Key::F2, Modifiers::ALT)));
        assert_eq!(parse_combo("Ctrl++"), Ok((Key::Plus, Modifiers::COMMAND)));
        assert_eq!(parse_combo("+"), Ok((Key::Plus, Modifiers::NONE)));
        assert_eq!(parse_combo("a"), Ok((Key::A, Modifiers::NONE)));
        // Malformed combos are errors, not a guess.
        assert!(parse_combo("").is_err());
        assert!(parse_combo("Ctrl+").is_err());
        assert!(parse_combo("Hyper+N").unwrap_err().contains("Hyper"));
        assert!(parse_combo("Ctrl+Nope").unwrap_err().contains("Nope"));
        assert!(parse_combo("Banana").is_err());
    }

    #[test]
    fn targets_are_refs_labels_or_points() {
        assert!(looks_like_ref("e12"));
        assert!(!looks_like_ref("e"));
        assert!(!looks_like_ref("Edit"));
        assert!(!looks_like_ref("e1x"));
        let s = |v: &str| Value::String(v.into());
        assert_eq!(target_args(&s("e3")), Ok(serde_json::json!({"ref": "e3"})));
        assert_eq!(
            target_args(&s("File")),
            Ok(serde_json::json!({"label": "File"}))
        );
        let xy = serde_json::json!({"x": 1, "y": 2});
        assert_eq!(target_args(&xy), Ok(xy.clone()));
        assert!(target_args(&s("  ")).is_err());
        assert!(target_args(&Value::Null).is_err());
        assert!(target_args(&serde_json::json!(5)).is_err());
        assert!(wants_tree(&serde_json::json!({"label": "File"})));
        assert!(!wants_tree(&xy));
    }

    #[test]
    fn refs_and_labels_find_nodes() {
        let rect = |w: f32| Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(w, 10.0)));
        let mut nodes = HashMap::new();
        let mut file = node(100, "MenuItem", "File", vec![]);
        file.rect = rect(40.0);
        nodes.insert(100, file);
        let mut recent = node(101, "MenuItem", "Open recent file", vec![]);
        recent.rect = rect(20.0);
        nodes.insert(101, recent);
        let mut big = node(102, "Button", "Profile", vec![]);
        big.rect = rect(400.0);
        nodes.insert(102, big);
        let long: HashMap<u64, u64> = [(1, 100), (2, 101)].into();
        let find = |r: Option<&str>, l: Option<&str>| find_node(&nodes, &long, r, l);
        assert_eq!(find(Some("e1"), None).unwrap().unwrap().id, 100);
        assert!(find(Some("e9"), None).unwrap_err().contains("e9"));
        assert!(find(Some("ex"), None).unwrap_err().contains("bad ref"));
        // An exact label wins over a smaller widget that contains it.
        assert_eq!(find(None, Some("file")).unwrap().unwrap().id, 100);
        // Otherwise the smallest widget containing the text.
        assert_eq!(find(None, Some("fil")).unwrap().unwrap().id, 101);
        assert!(find(None, Some("Nothing")).unwrap_err().contains("Nothing"));
        assert_eq!(find(None, None), Ok(None));
    }
}
