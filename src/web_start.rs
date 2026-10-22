//! How the editor starts in the browser (docs/requirements/site.md, W-16,
//! W-22).

/// The address's query (`?a&b=1`) has the parameter `name`.
fn has_param(search: &str, name: &str) -> bool {
    search
        .trim_start_matches('?')
        .split('&')
        .any(|kv| kv.split('=').next() == Some(name))
}

/// `/app/?webgl` (alone or among other parameters): use WebGL only, for
/// browsers whose WebGPU hangs or crashes.
/// W-22: the canvas's id. Not "pixtorium": a browser makes an
/// element's id a global, so `window.pixtorium` would exist without the
/// driver.
pub const CANVAS_ID: &str = "pixtorium-canvas";

pub fn wants_webgl(search: &str) -> bool {
    has_param(search, "webgl")
}

/// `/app/?driver` or `/app/?test` (W-22): install the GUI driver as
/// `window.pixtorium`, for automated tests. Ordinary visitors pay nothing.
pub fn wants_driver(search: &str) -> bool {
    has_param(search, "driver") || has_param(search, "test")
}

#[cfg(test)]
mod tests {
    use super::{wants_driver, wants_webgl};

    #[test]
    fn webgl_is_asked_for_by_the_address() {
        assert!(wants_webgl("?webgl"));
        assert!(wants_webgl("?webgl="));
        assert!(wants_webgl("?from=hero&webgl"));
        assert!(!wants_webgl(""));
        assert!(!wants_webgl("?from=hero"));
        assert!(!wants_webgl("?webglx=1"));
    }

    #[test]
    fn the_driver_is_asked_for_by_the_address() {
        assert!(wants_driver("?driver"));
        assert!(wants_driver("?test"));
        assert!(wants_driver("?webgl&driver=1"));
        assert!(!wants_driver(""));
        assert!(!wants_driver("?webgl"));
        assert!(!wants_driver("?drivers"));
        assert!(!wants_driver("?from=test"));
    }
}
