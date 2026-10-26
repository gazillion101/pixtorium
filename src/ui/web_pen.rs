//! UX-274: a pen's pressure in the browser (a stylus on a tablet or an
//! iPad with a Pencil): the pointer events carry it. A mouse and a finger
//! have none worth using, so only a pen is read; it reports to
//! `pressure::set_hardware`, and lifting the pen clears it.

/// Starts reading the pen's pressure.
#[cfg(target_arch = "wasm32")]
pub fn install() {
    use super::pressure::set_hardware;
    use wasm_bindgen::{JsCast, closure::Closure};
    let Some(win) = web_sys::window() else {
        return;
    };
    let on = Closure::<dyn FnMut(web_sys::PointerEvent)>::new(|e: web_sys::PointerEvent| {
        if e.pointer_type() == "pen" {
            set_hardware(Some(e.pressure()));
        }
    });
    let off = Closure::<dyn FnMut(web_sys::PointerEvent)>::new(|e: web_sys::PointerEvent| {
        if e.pointer_type() == "pen" {
            set_hardware(None);
        }
    });
    for name in ["pointerdown", "pointermove"] {
        let _ = win.add_event_listener_with_callback(name, on.as_ref().unchecked_ref());
    }
    for name in ["pointerup", "pointercancel"] {
        let _ = win.add_event_listener_with_callback(name, off.as_ref().unchecked_ref());
    }
    on.forget();
    off.forget();
}

#[cfg(not(target_arch = "wasm32"))]
pub fn install() {}
