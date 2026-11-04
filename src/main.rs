#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

include!("glibc_compat.rs");

use pixtorium::ui::{App, AppAssets};

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    // Image files can be passed on the command line;
    // `--agents` also lets AI agents edit them (MCP on 127.0.0.1);
    // `--driver PORT` serves the GUI driver for automated testing there.
    let (files, agents) = match pixtorium::cli::parse(std::env::args_os().skip(1)) {
        Ok(pixtorium::cli::Command::Run {
            files,
            agents,
            driver,
        }) => {
            if let Some(port) = driver {
                // SAFETY: before any other thread exists.
                unsafe { std::env::set_var("PIXTORIUM_DRIVER", port) };
            }
            (files, agents)
        }
        Ok(pixtorium::cli::Command::Print(text)) => {
            println!("{text}");
            return Ok(());
        }
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    pixtorium::recovery::install();
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    // W-21: never ask the GPU for bigger textures than it has.
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        setup.device_descriptor = pixtorium::gpu::device_descriptor();
    }
    if pixtorium::recovery::software_requested()
        && let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup
    {
        // A CPU adapter: slower, but no GPU memory to run out of.
        setup.native_adapter_selector = Some(std::sync::Arc::new(|adapters, _| {
            adapters
                .iter()
                .find(|a| a.get_info().device_type == eframe::egui_wgpu::wgpu::DeviceType::Cpu)
                .cloned()
                .ok_or_else(|| "no software adapter".to_string())
        }));
    }
    // UX-324: on macOS the window draws into an extended-range surface, so
    // light above white is brighter on an HDR screen (PIXTORIUM_SDR=1 keeps
    // the ordinary one).
    eframe::egui_wgpu::PREFER_HDR.store(
        std::env::var_os("PIXTORIUM_SDR").is_none(),
        std::sync::atomic::Ordering::Relaxed,
    );
    let options = eframe::NativeOptions {
        wgpu_options,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Pixtorium")
            .with_inner_size([1100.0, 760.0])
            .with_icon(AppAssets::window_icon()),
        // Show pixels exactly as stored (egui dithers by default).
        dithering: false,
        // ST-3: a run with scratch settings keeps its window's state beside
        // them, not in the user's data folder.
        persistence_path: pixtorium::ui::window_state_path(),
        ..Default::default()
    };
    eframe::run_native(
        "Pixtorium",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, files, agents).welcome_if_new()))),
    )
}

/// In the browser: run in the page's canvas.
#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast;
    let _ = AppAssets::window_icon;
    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window()
            .and_then(|w| w.document())
            .expect("no document");
        let canvas = document
            .get_element_by_id(pixtorium::web_start::CANVAS_ID)
            .expect("no canvas")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("not a canvas");
        // The page has the keyboard from the start (UX-50): Esc and Enter
        // reach the welcome before anything is clicked.
        let focus = canvas.clone();
        let mut options = eframe::WebOptions {
            dithering: false,
            // UX-257: a finger's move is not cancelled: the page's touchmove
            // listener is passive (the browser said so in the console on
            // every move, "Unable to preventDefault inside passive event
            // listener"); the canvas's `touch-action: none` keeps the
            // browser from panning or zooming the page instead.
            should_prevent_default: Box::new(|e| {
                !matches!(e, eframe::egui::Event::PointerMoved(_))
            }),
            ..Default::default()
        };
        // W-16: `?webgl` leaves WebGPU out (its start hangs or crashes in
        // some browsers); the start script reloads with it when a start
        // stalls.
        let search = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .unwrap_or_default();
        // UX-324: a half-float canvas on an HDR screen (web/start.js asks
        // the browser for extended tone mapping on it).
        let high_range = web_sys::window()
            .and_then(|w| w.match_media("(dynamic-range: high)").ok().flatten())
            .is_some_and(|m| m.matches());
        eframe::egui_wgpu::PREFER_HDR.store(
            pixtorium::web_start::wants_hdr(&search, high_range),
            std::sync::atomic::Ordering::Relaxed,
        );
        // W-21: never ask the GPU for bigger textures than it has (many
        // Android tablets stop at 4096).
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
        {
            setup.device_descriptor = pixtorium::gpu::device_descriptor();
        }
        if pixtorium::web_start::wants_webgl(&search)
            && let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) =
                &mut options.wgpu_options.wgpu_setup
        {
            setup.instance_descriptor.backends = eframe::egui_wgpu::wgpu::Backends::GL;
        }
        let start = eframe::WebRunner::new()
            .start(
                canvas,
                options,
                Box::new(|cc| Ok(Box::new(App::new(cc, Vec::new(), false).welcome_if_new()))),
            )
            .await;
        if let Err(e) = start {
            if let Some(el) = document.get_element_by_id("loading") {
                // the browser's words, not Rust's debug text.
                let why = e
                    .as_string()
                    .or_else(|| {
                        js_sys::Reflect::get(&e, &"message".into())
                            .ok()
                            .and_then(|m| m.as_string())
                    })
                    .unwrap_or_else(|| "an unknown error".into());
                el.set_text_content(Some(&format!("Pixtorium could not start: {why}")));
            }
        } else {
            let _ = focus.set_attribute("tabindex", "0");
            let _ = focus.focus();
            if let Some(el) = document.get_element_by_id("loading") {
                el.remove();
            }
        }
    });
}
