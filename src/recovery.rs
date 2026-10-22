//! When the graphics card runs out of memory (docs/requirements/usability.md,
//! UX-13): drawing continues in software instead of freezing the window.
//!
//! egui-wgpu panics when it cannot allocate a buffer, and the window then
//! stays on screen, alive but dead. An editor that sits beside local AI
//! models shares its GPU with them, so this happens. The open images are
//! already kept every couple of seconds (session), so the recovery is to
//! start again drawing in software, which offers them back.

/// The environment variable that asks for software drawing (a CPU adapter).
pub const SOFTWARE: &str = "PIXTORIUM_SOFTWARE";

/// Is `message` egui-wgpu failing to get GPU memory?
pub fn is_gpu_memory_panic(message: &str) -> bool {
    message.contains("Failed to create staging buffer")
        || message.contains("Out of memory")
        || message.contains("OutOfMemory")
}

/// Was software drawing asked for (or already chosen by a recovery)?
pub fn software_requested() -> bool {
    requested(std::env::var_os(SOFTWARE).as_deref())
}

fn requested(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

/// What the new window says about why it is drawing in software.
pub fn restart_note() -> Option<String> {
    note_for(std::env::var(SOFTWARE).ok().as_deref())
}

fn note_for(value: Option<&str>) -> Option<String> {
    (value == Some("recovered")).then(|| {
        "The graphics card ran out of memory, so Pixtorium restarted and now draws in software (slower). Your images were kept.".into()
    })
}

/// Restarts the program with software drawing; true if it started.
#[cfg(not(target_arch = "wasm32"))]
pub fn restart_in_software() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(SOFTWARE, "recovered")
        .spawn()
        .is_ok()
}

/// Installs the panic hook: a GPU-memory panic restarts in software (once);
/// everything else is reported as before.
#[cfg(not(target_arch = "wasm32"))]
pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = info
            .payload()
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| {
                info.payload()
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_string())
            })
            .unwrap_or_default();
        if !software_requested() && is_gpu_memory_panic(&text) {
            eprintln!("Out of GPU memory: {text}\nRestarting with software drawing.");
            if restart_in_software() {
                std::process::exit(0);
            }
        }
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_the_gpu_running_out_of_memory() {
        assert!(is_gpu_memory_panic(
            "Failed to create staging buffer for index data. Index count: 15108."
        ));
        assert!(is_gpu_memory_panic("wgpu error: Out of memory"));
        assert!(!is_gpu_memory_panic("index out of bounds: the len is 3"));
    }

    /// Software drawing is asked for by the variable (empty and "0" mean
    /// no); a recovery says why.
    #[test]
    fn software_drawing_follows_the_variable() {
        use std::ffi::OsStr;
        assert!(!requested(None));
        for (value, wanted) in [("", false), ("0", false), ("1", true), ("recovered", true)] {
            assert_eq!(requested(Some(OsStr::new(value))), wanted, "{value:?}");
        }
        assert!(note_for(None).is_none());
        assert!(note_for(Some("1")).is_none(), "asked for, not recovered");
        let note = note_for(Some("recovered")).expect("a recovered run explains itself");
        assert!(note.contains("ran out of memory") && note.contains("images were kept"));
    }
}
