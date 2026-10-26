//! UX-274: the click force of a Force Touch trackpad (macOS).
//!
//! A trackpad that senses force reports it while the button is down, as
//! pressure events (0 at a light click up to 1 at a hard one). winit does
//! not pass them to the app, so a monitor of the application's events reads
//! them and reports to `pressure::set_hardware`; releasing the button
//! clears it. Elsewhere there is nothing to install.

/// Starts reading the trackpad's force (once; on the main thread).
#[cfg(target_os = "macos")]
pub fn install() {
    use super::pressure::set_hardware;
    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};
    use std::ptr::NonNull;
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mask = NSEventMask::Pressure | NSEventMask::LeftMouseUp | NSEventMask::LeftMouseDown;
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: the event is alive for the call.
            let ev = unsafe { event.as_ref() };
            match unsafe { ev.r#type() } {
                NSEventType::Pressure => set_hardware(Some(unsafe { ev.pressure() })),
                NSEventType::LeftMouseUp => set_hardware(None),
                _ => {}
            }
            event.as_ptr()
        });
        // The monitor keeps its own copy of the block.
        let _ = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &handler) };
    });
}

#[cfg(not(target_os = "macos"))]
pub fn install() {}
