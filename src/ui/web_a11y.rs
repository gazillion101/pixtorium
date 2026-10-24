//! W-26: the widget tree in the page. The editor draws on one
//! canvas; each frame this keeps an invisible element over every widget,
//! with its ARIA role, name, value and state, so browsers, screen readers
//! and browser tests (Playwright's `getByRole`) see what the desktop's
//! accessibility tree has. The elements take no pointer events (the canvas
//! beneath gets them, as before); a click that reaches one without the
//! mouse (a screen reader activating it, `dispatchEvent("click")`) clicks
//! its widget through the GUI driver's input queue.
//!
//! Under test (`?driver` or `?test` in the address, or
//! `navigator.webdriver`, which some automated browsers hide) the
//! elements do take the pointer, so a test's plain `click()` passes
//! its check that the element receives it; each such event is handed on
//! to the canvas at once, with the layer hidden while the canvas takes it
//! (egui reads only events where the canvas is the topmost element).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui;
use eframe::wasm_bindgen::{JsCast, closure::Closure};
use serde_json::json;

use super::driver::{Action, Node, Shared, node_name};

/// An element kept for a widget, with what it was last given.
struct Kept {
    el: web_sys::HtmlElement,
    shown: Shown,
}

/// What an element shows (compared to touch the page only on change).
#[derive(Clone, Default, PartialEq)]
struct Shown {
    role: &'static str,
    name: String,
    value: String,
    numeric: Option<String>,
    checked: Option<bool>,
    disabled: bool,
    rect: [i32; 4],
}

pub struct Mirror {
    root: web_sys::HtmlElement,
    kept: HashMap<u64, Kept>,
    order: Vec<u64>,
    /// Ids whose element was clicked without the mouse, for the next frame.
    clicked: std::rc::Rc<RefCell<Vec<u64>>>,
    /// Under automation: the elements take the pointer and hand it on.
    automated: bool,
}

/// Pointer events handed on to the canvas under automation.
const HANDED_ON: &[&str] = &[
    "pointerdown",
    "pointerup",
    "pointermove",
    "pointercancel",
    "mousedown",
    "mouseup",
    "mousemove",
    "wheel",
    "contextmenu",
    "touchstart",
    "touchmove",
    "touchend",
    "touchcancel",
];

/// The ARIA role for an AccessKit role, or None for a node that only
/// groups others.
fn aria(role: &str) -> Option<&'static str> {
    Some(match role {
        "Button" | "DefaultButton" => "button",
        "CheckBox" => "checkbox",
        "RadioButton" => "radio",
        "RadioGroup" => "radiogroup",
        "Switch" => "switch",
        "Slider" => "slider",
        "SpinButton" => "spinbutton",
        "ComboBox" => "combobox",
        "TextInput" | "MultilineTextInput" | "SearchInput" | "PasswordInput" => "textbox",
        "Link" => "link",
        "Image" => "img",
        "ProgressIndicator" => "progressbar",
        "ScrollBar" => "scrollbar",
        "Splitter" => "separator",
        "Tab" => "tab",
        "TabList" => "tablist",
        "Menu" => "menu",
        "MenuBar" => "menubar",
        "MenuItem" => "menuitem",
        "MenuItemCheckBox" => "menuitemcheckbox",
        "MenuItemRadio" => "menuitemradio",
        "Heading" => "heading",
        "List" => "list",
        "ListItem" => "listitem",
        "Dialog" => "dialog",
        "ColorWell" => "button",
        "Label" => "",
        _ => return None,
    })
}

/// Widgets in reading order (the tree depth first), with their roles.
fn walk(nodes: &HashMap<u64, Node>, id: u64, out: &mut Vec<(u64, &'static str)>) {
    let Some(n) = nodes.get(&id) else { return };
    if n.role == "TextRun" {
        return;
    }
    if let Some(r) = aria(&n.role)
        && n.rect.is_some()
        && (!r.is_empty() || !node_name(n).is_empty())
    {
        out.push((id, r));
    }
    for c in &n.children {
        walk(nodes, *c, out);
    }
}

impl Mirror {
    /// Puts the (empty) layer of elements in the page, over the canvas.
    pub fn install(d: Arc<Shared>, testing: bool) -> Option<Mirror> {
        let doc = web_sys::window()?.document()?;
        let root: web_sys::HtmlElement = doc.create_element("div").ok()?.dyn_into().ok()?;
        root.set_id("pixtorium-a11y");
        let _ = root.set_attribute("role", "application");
        let _ = root.set_attribute("aria-label", "Pixtorium");
        let _ = root.set_attribute(
            "style",
            "position:fixed;left:0;top:0;width:0;height:0;pointer-events:none;\
             opacity:0;overflow:visible;z-index:1",
        );
        doc.body()?.append_child(&root).ok()?;
        let clicked = std::rc::Rc::new(RefCell::new(Vec::new()));
        let automated = testing
            || web_sys::window()
                .and_then(|w| js_sys::Reflect::get(&w.navigator(), &"webdriver".into()).ok())
                .is_some_and(|v| v.is_truthy());
        // One listener for all: a click that reaches an element without
        // the pointer (a real click's count is 1 or more, and its press
        // went to the canvas already).
        let seen = clicked.clone();
        let on_click = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            if e.dyn_ref::<web_sys::UiEvent>()
                .is_some_and(|u| u.detail() > 0)
            {
                return;
            }
            let id = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                .and_then(|el| el.get_attribute("data-node"))
                .and_then(|s| s.parse::<u64>().ok());
            if let Some(id) = id {
                seen.borrow_mut().push(id);
                d.repaint();
            }
        });
        let _ = root.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref());
        on_click.forget();
        if automated {
            let layer = root.clone();
            let hand_on = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
                let Some(canvas) = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.query_selector("canvas").ok().flatten())
                else {
                    return;
                };
                // The same event again, for the canvas, with this layer
                // out of the way while the canvas's handlers run.
                let Ok(ctor) = js_sys::Reflect::get(&e, &"constructor".into()) else {
                    return;
                };
                let args = js_sys::Array::of2(&e.type_().into(), &e);
                let Ok(copy) =
                    js_sys::Reflect::construct(ctor.unchecked_ref::<js_sys::Function>(), &args)
                else {
                    return;
                };
                e.stop_propagation();
                if e.cancelable() {
                    e.prevent_default();
                }
                let _ = layer.style().set_property("display", "none");
                let _ = canvas.dispatch_event(copy.unchecked_ref());
                let _ = layer.style().remove_property("display");
            });
            for t in HANDED_ON {
                let opts = web_sys::AddEventListenerOptions::new();
                opts.set_passive(false);
                let _ = root.add_event_listener_with_callback_and_add_event_listener_options(
                    t,
                    hand_on.as_ref().unchecked_ref(),
                    &opts,
                );
            }
            hand_on.forget();
        }
        Some(Mirror {
            root,
            kept: HashMap::new(),
            order: Vec::new(),
            clicked,
            automated,
        })
    }

    /// Brings the elements up to date with the tree the last frame
    /// published, and clicks what was activated.
    pub fn sync(&mut self, d: &Shared, ctx: &egui::Context) {
        let zoom = ctx.zoom_factor();
        let (canvas_x, canvas_y) = canvas_origin();
        let clicks: Vec<u64> = self.clicked.borrow_mut().drain(..).collect();
        let doc = match web_sys::window().and_then(|w| w.document()) {
            Some(doc) => doc,
            None => return,
        };
        let mut centers = Vec::new();
        let order = d.read_tree(|nodes, root| {
            let mut list = Vec::new();
            if let Some(root) = root {
                walk(nodes, root, &mut list);
            }
            for &(id, role) in &list {
                let n = &nodes[&id];
                let r = n.rect.unwrap_or(egui::Rect::NOTHING);
                if clicks.contains(&id) {
                    centers.push(r.center());
                }
                let numeric = matches!(role, "slider" | "spinbutton" | "progressbar")
                    .then(|| n.value.clone())
                    .filter(|v| v.parse::<f64>().is_ok());
                let shown = Shown {
                    role,
                    name: node_name(n),
                    value: n.value.clone(),
                    numeric,
                    checked: matches!(
                        role,
                        "checkbox"
                            | "radio"
                            | "switch"
                            | "menuitemcheckbox"
                            | "menuitemradio"
                            | "tab"
                    )
                    .then_some(n.selected),
                    disabled: n.disabled,
                    rect: [
                        (canvas_x + r.min.x * zoom).round() as i32,
                        (canvas_y + r.min.y * zoom).round() as i32,
                        (r.width() * zoom).round().max(1.0) as i32,
                        (r.height() * zoom).round().max(1.0) as i32,
                    ],
                };
                let kept = match self.kept.get_mut(&id) {
                    Some(k) if k.shown.role == role => k,
                    _ => {
                        let Some(el) = doc
                            .create_element("div")
                            .ok()
                            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
                        else {
                            continue;
                        };
                        let _ = el.set_attribute("data-node", &id.to_string());
                        if let Some(old) = self.kept.insert(
                            id,
                            Kept {
                                el,
                                shown: Shown::default(),
                            },
                        ) {
                            old.el.remove();
                        }
                        self.kept.get_mut(&id).unwrap()
                    }
                };
                if kept.shown != shown {
                    show(&kept.el, &kept.shown, &shown, self.automated);
                    kept.shown = shown;
                }
            }
            list.into_iter().map(|(id, _)| id).collect::<Vec<u64>>()
        });
        // Widgets gone: their elements go too; a new set is put in order.
        if order != self.order {
            self.kept.retain(|id, k| {
                let keep = order.contains(id);
                if !keep {
                    k.el.remove();
                }
                keep
            });
            let els = js_sys::Array::new();
            for id in &order {
                if let Some(k) = self.kept.get(id) {
                    els.push(&k.el);
                }
            }
            self.root.replace_children_with_node(&els);
            self.order = order;
        }
        for p in centers {
            if let Some(Ok(Action::Input(batches, held, _))) =
                d.plan("ui_click", &json!({"x": p.x, "y": p.y}))
            {
                d.enqueue(batches, held);
            }
        }
    }
}

/// Where the canvas is on the page, in CSS pixels.
fn canvas_origin() -> (f32, f32) {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector("canvas").ok().flatten())
        .map(|c| {
            let r = c.get_bounding_client_rect();
            (r.left() as f32, r.top() as f32)
        })
        .unwrap_or((0.0, 0.0))
}

/// Gives `el` what `new` shows, touching only what changed since `old`.
fn show(el: &web_sys::HtmlElement, old: &Shown, new: &Shown, automated: bool) {
    let set = |k: &str, v: Option<&str>| match v {
        Some(v) => {
            let _ = el.set_attribute(k, v);
        }
        None => {
            let _ = el.remove_attribute(k);
        }
    };
    if old.role != new.role {
        set("role", (!new.role.is_empty()).then_some(new.role));
    }
    if old.name != new.name || old.value != new.value || old.role != new.role {
        if new.role.is_empty() {
            // A label: its text is its content.
            el.set_text_content(Some(&new.name));
            set("aria-label", None);
        } else if new.role == "textbox" {
            el.set_text_content(Some(&new.value));
            set("aria-label", (!new.name.is_empty()).then_some(&new.name));
        } else {
            el.set_text_content(None);
            set("aria-label", (!new.name.is_empty()).then_some(&new.name));
        }
    }
    if old.numeric != new.numeric || old.value != new.value {
        set("aria-valuenow", new.numeric.as_deref());
        let text = (!new.value.is_empty() && new.role != "textbox").then_some(new.value.as_str());
        set(
            "aria-valuetext",
            if new.role.is_empty() { None } else { text },
        );
    }
    if old.checked != new.checked {
        let v = new.checked.map(|c| if c { "true" } else { "false" });
        if new.role == "tab" {
            set("aria-selected", v);
        } else {
            set("aria-checked", v);
        }
    }
    if old.disabled != new.disabled {
        set("aria-disabled", new.disabled.then_some("true"));
    }
    if old.rect != new.rect {
        let [x, y, w, h] = new.rect;
        let _ = el.set_attribute(
            "style",
            &format!(
                "position:fixed;left:{x}px;top:{y}px;width:{w}px;height:{h}px;overflow:hidden;\
                 pointer-events:{}",
                if automated { "auto" } else { "none" }
            ),
        );
    }
}
