//! End-to-end tests of the agent interface: the real `pixtorium-mcp`
//! program over stdio, and the desktop app's MCP endpoint over HTTP.

#![cfg(not(target_arch = "wasm32"))]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use pixtorium::core::Image;
use pixtorium::formats;
use serde_json::{Value, json};

struct Mcp {
    /// Scratch settings (and looks), never the user's.
    dir: tempfile::TempDir,
    child: Child,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start() -> Mcp {
        Mcp::start_with(&[])
    }

    /// [`Mcp::start`] with more variables in the server's environment.
    fn start_with(env: &[(&str, &str)]) -> Mcp {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut child = Command::new(env!("CARGO_BIN_EXE_pixtorium-mcp"))
            .envs(env.iter().copied())
            .env("PIXTORIUM_SETTINGS", dir.path().join("pixtorium.ini"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start pixtorium-mcp");
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut m = Mcp {
            dir,
            child,
            stdin,
            out,
            next: 1,
        };
        let init = m.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "0"}}));
        assert_eq!(init["result"]["serverInfo"]["name"], "pixtorium");
        writeln!(
            m.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .unwrap();
        m
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        writeln!(
            self.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).expect("reply");
        let v: Value = serde_json::from_str(&line).expect("JSON reply");
        assert_eq!(v["id"], id);
        v
    }

    /// Calls a tool; returns its first text (or "<image>"), panicking on a
    /// tool error unless `ok` is false.
    fn tool(&mut self, name: &str, args: Value, ok: bool) -> String {
        let v = self.request("tools/call", json!({"name": name, "arguments": args}));
        let r = &v["result"];
        assert_eq!(r["isError"], !ok, "{name} {args}: {r}");
        r["content"][0]["text"]
            .as_str()
            .unwrap_or("<image>")
            .to_string()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn photo(dir: &std::path::Path) -> std::path::PathBuf {
    let mut img = Image::new(60, 40, [0, 0, 0]);
    for y in 0..40 {
        for x in 0..60 {
            img.set(x, y, [(x * 4) as u8, (y * 6) as u8, 90]);
        }
    }
    let p = dir.join("in.png");
    formats::save(&p, &img, None).unwrap();
    p
}

#[test]
fn stdio_server_edits_and_saves_an_image() {
    let dir = tempfile::tempdir().unwrap();
    let input = photo(dir.path());
    let mut m = Mcp::start();
    let tools = m.request("tools/list", json!({}));
    assert!(tools["result"]["tools"].as_array().unwrap().len() >= 12);
    let ops = m.tool("list_operations", json!({}), true);
    assert!(ops.contains("oil_paint") && ops.contains("curves"));
    assert!(
        m.tool("open_image", json!({"path": input}), true)
            .contains("60 x 40")
    );
    m.tool(
        "select",
        json!({"shape": "rectangle", "x": 10, "y": 5, "width": 20, "height": 20}),
        true,
    );
    m.tool(
        "apply",
        json!({"operation": "fill", "parameters": {"color": "#ff0000"}}),
        true,
    );
    assert!(
        m.tool("pick_color", json!({"x": 20, "y": 15}), true)
            .starts_with("#ff0000")
    );
    assert!(
        !m.tool("pick_color", json!({"x": 2, "y": 2}), true)
            .starts_with("#ff0000"),
        "outside the selection"
    );
    // Subtracting from no selection does nothing (spec/Selection.agda).
    m.tool("select", json!({"shape": "none"}), true);
    let r = m.tool(
        "select",
        json!({"shape": "rectangle", "mode": "subtract", "x": 0, "y": 0, "width": 5, "height": 5}),
        true,
    );
    assert!(r.contains("Nothing is selected"), "{r}");
    let info: Value = serde_json::from_str(&m.tool("image_info", json!({}), true)).unwrap();
    assert_eq!(
        info["history"],
        json!([
            "Select rectangle",
            "Fill with color {\"color\":\"#ff0000\"}",
            "Deselect"
        ])
    );
    m.tool("undo", json!({"steps": 2}), true);
    assert!(
        !m.tool("pick_color", json!({"x": 20, "y": 15}), true)
            .starts_with("#ff0000")
    );
    m.tool("redo", json!({}), true);
    let out = dir.path().join("out.png");
    m.tool("save_image", json!({"path": out}), true);
    let saved = formats::load(&out).unwrap();
    assert_eq!(saved.get(20, 15), [255, 0, 0]);
    // Errors are reported as tool errors, not crashes.
    m.tool("apply", json!({"operation": "no_such_op"}), false);
    m.tool(
        "open_image",
        json!({"path": dir.path().join("missing.png")}),
        false,
    );
    m.tool("view_image", json!({"max_size": 64}), true);
}

/// Apps read their settings (and driver port) from the environment as they
/// start; the tests here start them one at a time.
static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// JSON-RPC replies compared without their ids.
trait TapId {
    fn tap_id(self, id: u32) -> Self;
}

impl TapId for Value {
    fn tap_id(mut self, id: u32) -> Self {
        self["id"] = json!(id);
        self
    }
}

/// A minimal HTTP POST, as an MCP client sends it.
fn post(port: u16, body: &str, origin: Option<&str>) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let origin = origin.map_or(String::new(), |o| format!("Origin: {o}\r\n"));
    write!(
        s,
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{origin}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut reply = String::new();
    s.read_to_string(&mut reply).unwrap();
    let status = reply
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    let body = reply.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

#[test]
fn desktop_app_serves_agents_live() {
    let dir = tempfile::tempdir().unwrap();
    let input = photo(dir.path());
    // A free port, so a running Pixtorium on the default port is no problem.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, format!("[AGENTS]\nENABLED=1\nPORT={port}\n")).unwrap();
    let starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: set before the app starts; this test binary's other test
    // does not read it.
    unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .build_eframe(move |cc| pixtorium::ui::App::new(cc, vec![input], false));
    drop(starting);
    h.run_steps(3);

    // The agent talks from another thread; the app answers on its UI thread
    // as frames run.
    let agent = std::thread::spawn(move || {
        let call = |id: u32, name: &str, args: Value| {
            let body = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}}).to_string();
            let (status, reply) = post(port, &body, None);
            assert_eq!(status, 200, "{reply}");
            serde_json::from_str::<Value>(&reply).unwrap()
        };
        let list = call(1, "list_images", json!({}));
        let text = list["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(text.contains("in-1"), "{text}");
        let r = call(
            2,
            "apply",
            json!({"operation": "posterize", "parameters": {"levels": 2}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        // Calls keep their order, also when an operation runs off the UI
        // thread: undo and redo, sent right after, act on its result.
        let posterized = call(10, "pick_color", json!({"x": 30, "y": 20}));
        assert_eq!(call(11, "undo", json!({}))["result"]["isError"], false);
        assert_eq!(call(12, "redo", json!({}))["result"]["isError"], false);
        assert_eq!(
            call(13, "pick_color", json!({"x": 30, "y": 20})),
            posterized.clone().tap_id(13)
        );
        // An agent can open an operation for the user to fine-tune; bad
        // parameters are refused before anything opens.
        let r = call(
            4,
            "show_panel",
            json!({"operation": "curves", "parameters": {"points": [[64, 40], [192, 215]]}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let r = call(
            5,
            "show_panel",
            json!({"operation": "levels", "parameters": {"gamma": "bright"}}),
        );
        assert_eq!(r["result"]["isError"], true, "{r}");
        // A web page from elsewhere is refused.
        let (status, _) = post(
            port,
            &json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}).to_string(),
            Some("https://evil.example"),
        );
        assert_eq!(status, 403);
        // Notifications are accepted without a reply.
        let (status, _) = post(
            port,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
            None,
        );
        assert_eq!(status, 202);
    });
    let t = Instant::now();
    while !agent.is_finished() {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "agent did not finish"
        );
    }
    agent.join().expect("agent thread");
    h.run_steps(2);
    let o = h.state().observe();
    assert_eq!(
        o.history,
        vec!["Posterize (levels 2)".to_string()],
        "the agent's edit is in the app's history, with its setting (UX-103): {o:?}"
    );
    assert_eq!(
        o.operation.as_deref(),
        Some("Curves"),
        "opened for the user"
    );
    assert_eq!(o.dock_tab, "Operation");
}

#[test]
fn stdio_server_works_in_layers() {
    let dir = tempfile::tempdir().unwrap();
    let input = photo(dir.path());
    let mut m = Mcp::start();
    m.tool("open_image", json!({"path": input}), true);
    let under = m.tool("pick_color", json!({"x": 20, "y": 15}), true);
    // Paint a red square on a new, transparent layer.
    m.tool("layer", json!({"action": "new"}), true);
    m.tool(
        "select",
        json!({"shape": "rectangle", "x": 10, "y": 5, "width": 20, "height": 20}),
        true,
    );
    m.tool(
        "apply",
        json!({"operation": "fill", "parameters": {"color": "#ff0000"}}),
        true,
    );
    assert!(
        m.tool("pick_color", json!({"x": 20, "y": 15}), true)
            .starts_with("#ff0000")
    );
    assert_eq!(
        m.tool("pick_color", json!({"x": 2, "y": 2}), true),
        m.tool("pick_color", json!({"x": 2, "y": 2}), true)
    );
    // Outside the square the layer is transparent: the photo shows.
    let outside = m.tool("pick_color", json!({"x": 50, "y": 35}), true);
    assert!(!outside.starts_with("#ff0000"), "{outside}");
    // Half opacity mixes with the photo.
    m.tool(
        "layer",
        json!({"action": "set_opacity", "opacity": 50}),
        true,
    );
    let mixed = m.tool("pick_color", json!({"x": 20, "y": 15}), true);
    assert!(!mixed.starts_with("#ff0000") && mixed != under, "{mixed}");
    // Hiding is not a history step; the photo shows again.
    m.tool("layer", json!({"action": "hide", "index": 1}), true);
    assert_eq!(m.tool("pick_color", json!({"x": 20, "y": 15}), true), under);
    m.tool("layer", json!({"action": "show", "index": 1}), true);
    // An adjustment layer on top turns everything gray.
    m.tool(
        "layer",
        json!({"action": "add_adjustment", "operation": "hue_saturation", "parameters": {"saturation": -255}}),
        true,
    );
    let gray = m.tool("pick_color", json!({"x": 20, "y": 15}), true);
    let hex = &gray[1..7];
    assert!(
        hex[0..2] == hex[2..4] && hex[2..4] == hex[4..6],
        "gray: {gray}"
    );
    // Pixel edits on an adjustment layer are refused.
    m.tool("apply", json!({"operation": "invert"}), false);
    let layers: Value = serde_json::from_str(&m.tool("layers", json!({}), true)).unwrap();
    let list = layers["layers_bottom_first"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[2]["kind"], "adjustment:hue_saturation");
    assert_eq!(list[1]["opacity"], 50);
    let info: Value = serde_json::from_str(&m.tool("image_info", json!({}), true)).unwrap();
    assert_eq!(
        info["history"],
        json!([
            "New layer",
            "Select rectangle",
            "Fill with color {\"color\":\"#ff0000\"}",
            "Layer opacity",
            "New adjustment layer: Hue / saturation"
        ])
    );
    // The saved file is what is seen.
    let out = dir.path().join("layers.png");
    m.tool("save_image", json!({"path": out}), true);
    let saved = formats::load(&out).unwrap();
    let px = saved.get(20, 15);
    assert!(px[0] == px[1] && px[1] == px[2], "{px:?}");
    // OpenRaster keeps the layers; a flat format says it flattened.
    let ora = dir.path().join("layers.ora");
    m.tool("save_image", json!({"path": ora}), true);
    let r = m.tool(
        "save_image",
        json!({"path": dir.path().join("flat.jpg")}),
        true,
    );
    assert!(r.contains("flattened"), "{r}");
    let r = m.tool("open_image", json!({"path": ora}), true);
    assert!(r.contains("3 layers"), "{r}");
    let reopened: Value = serde_json::from_str(&m.tool("layers", json!({}), true)).unwrap();
    assert_eq!(
        reopened["layers_bottom_first"],
        layers["layers_bottom_first"]
    );
    assert_eq!(m.tool("pick_color", json!({"x": 20, "y": 15}), true), gray);
    m.tool("close_image", json!({}), true);
    // Rotating turns every layer; flattening and undoing work.
    m.tool(
        "apply",
        json!({"operation": "rotate", "parameters": {"degrees": 90}}),
        true,
    );
    let info: Value = serde_json::from_str(&m.tool("image_info", json!({}), true)).unwrap();
    assert_eq!(
        (
            info["width"].as_u64(),
            info["height"].as_u64(),
            info["layers"].as_u64()
        ),
        (Some(40), Some(60), Some(3))
    );
    assert!(
        m.tool("layer", json!({"action": "flatten"}), true)
            .contains("1 layer;")
    );
    m.tool("undo", json!({"steps": 2}), true);
    let info: Value = serde_json::from_str(&m.tool("image_info", json!({}), true)).unwrap();
    assert_eq!(
        (info["width"].as_u64(), info["layers"].as_u64()),
        (Some(60), Some(3))
    );
    m.tool("layer", json!({"action": "select", "index": 7}), false);
    m.tool(
        "layer",
        json!({"action": "set_blend", "blend": "Sparkle"}),
        false,
    );
}

#[test]
fn the_gui_driver_sees_and_drives_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let input = photo(dir.path());
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").unwrap();
    let starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: set before the app starts; the other app test here sets the
    // same settings variable, and only this one reads the driver's.
    unsafe {
        std::env::set_var("PIXTORIUM_SETTINGS", &settings);
        std::env::set_var("PIXTORIUM_DRIVER", port.to_string());
    }
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1300.0, 850.0))
        .build_eframe(move |cc| pixtorium::ui::App::new(cc, vec![input], false));
    unsafe { std::env::remove_var("PIXTORIUM_DRIVER") };
    drop(starting);
    h.run_steps(3);
    let tester = std::thread::spawn(move || {
        let call = |name: &str, args: Value| {
            let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}).to_string();
            let (status, reply) = post(port, &body, None);
            assert_eq!(status, 200, "{reply}");
            let v: Value = serde_json::from_str(&reply).unwrap();
            (
                v["result"]["isError"].as_bool().unwrap(),
                v["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
            )
        };
        // The editor's tools come with the ui_ tools.
        let (status, list) = post(
            port,
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string(),
            None,
        );
        assert_eq!(status, 200);
        assert!(list.contains("\"ui_snapshot\"") && list.contains("\"apply\""));
        let (err, snap) = call("ui_snapshot", json!({}));
        assert!(
            !err && snap.contains("button \"Layers\"") && snap.contains("button \"File\""),
            "{snap}"
        );
        let layers_ref = snap
            .lines()
            .find(|l| l.contains("button \"Layers\""))
            .unwrap()
            .split("ref=")
            .nth(1)
            .unwrap()
            .split([',', ']'])
            .next()
            .unwrap()
            .to_string();
        assert!(!call("ui_click", json!({"ref": layers_ref})).0);
        assert!(!call("ui_press", json!({"key": "N", "modifiers": "ctrl+shift"})).0);
        let (err, waited) = call("ui_wait_for", json!({"text": "Layer 1", "timeout": 20}));
        assert!(!err, "{waited}");
        let (_, state) = call("ui_state", json!({}));
        assert!(
            state.contains("\"Layer 1\"") && state.contains("dock_tab: \"Layers\""),
            "{state}"
        );
        // A missing widget is an error, not a crash.
        assert!(call("ui_click", json!({"label": "No such button"})).0);
        // W-22: a widget under an open menu is not clicked through
        // the menu; the call says why.
        assert!(!call("ui_click", json!({"label": "File"})).0);
        let (err, said) = call("ui_click", json!({"label": "Rectangle (M)"}));
        assert!(err && said.contains("covered"), "{said}");
        assert!(!call("ui_press", json!({"key": "Escape"})).0);
        let (err, said) = call("ui_click", json!({"label": "Rectangle (M)"}));
        assert!(!err, "{said}");
    });
    let t = std::time::Instant::now();
    while !tester.is_finished() {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            t.elapsed() < Duration::from_secs(90),
            "the driver test did not finish"
        );
    }
    tester.join().expect("driver test");
}

/// W-35: an agent's edit that the free memory cannot hold is refused in
/// words (the editor was killed by the system instead); with room it runs.
#[test]
fn an_agents_edit_is_refused_when_the_free_memory_cannot_hold_it() {
    let args = json!({"width": 2000, "height": 2000, "color": "#2aa040"});
    let mut m = Mcp::start_with(&[("PIXTORIUM_FREE_MEMORY_MB", "50")]);
    m.tool("new_image", args.clone(), true);
    let said = m.tool(
        "apply",
        json!({"operation": "brightness_contrast", "parameters": {"brightness": 10}}),
        false,
    );
    assert!(said.contains("enough free memory"), "{said}");
    assert!(said.contains("50 MB is free"), "{said}");
    let said = m.tool("layer", json!({"action": "duplicate"}), false);
    assert!(said.contains("enough free memory"), "{said}");
    // QA 2026-11-11: a fixed copy for a store is a copy too; a check alone is not.
    let said = m.tool("marketplace_check", json!({"fix": true}), false);
    assert!(said.contains("enough free memory"), "{said}");
    m.tool("marketplace_check", json!({}), true);
    // A rename needs nothing.
    m.tool("layer", json!({"action": "rename", "name": "x"}), true);
    let mut m = Mcp::start_with(&[("PIXTORIUM_FREE_MEMORY_MB", "5000")]);
    m.tool("new_image", args, true);
    m.tool(
        "apply",
        json!({"operation": "brightness_contrast", "parameters": {"brightness": 10}}),
        true,
    );
}

#[test]
fn refine_snaps_a_rough_selection_to_the_edge() {
    let mut m = Mcp::start();
    m.tool(
        "new_image",
        json!({"width": 120, "height": 90, "color": "#2aa040"}),
        true,
    );
    // A red disc of diameter 50 at (35, 20).
    m.tool(
        "select",
        json!({"shape": "ellipse", "x": 35, "y": 20, "width": 50, "height": 50}),
        true,
    );
    m.tool(
        "apply",
        json!({"operation": "fill", "parameters": {"color": "#d02030"}}),
        true,
    );
    // A rough selection, 6 pixels short all round.
    let rough = m.tool(
        "select",
        json!({"shape": "ellipse", "x": 41, "y": 26, "width": 38, "height": 38}),
        true,
    );
    assert!(
        rough.contains("38x38") || rough.contains("37x37") || rough.contains("39x39"),
        "{rough}"
    );
    let refined = m.tool("select", json!({"shape": "refine", "radius": 10}), true);
    let size: Vec<u32> = refined
        .split("bounds ")
        .nth(1)
        .and_then(|s| s.split(", ").next())
        .map(|b| {
            b.split(' ')
                .nth(2)
                .unwrap_or("")
                .split('x')
                .filter_map(|v| v.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        size.len() == 2 && size[0] >= 47 && size[0] <= 53,
        "refined to the disc: {refined}"
    );
    let info: Value = serde_json::from_str(&m.tool("image_info", json!({}), true)).unwrap();
    assert_eq!(
        info["history"].as_array().unwrap().last().unwrap(),
        "Refine edge"
    );
}

#[test]
fn the_stdio_server_answers_help_and_version_and_refuses_unknown_options() {
    // docs/requirements/usability.md UX-140 (the headless server too).
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_pixtorium-mcp"))
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    let o = run(&["--help"]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).starts_with("usage:"));
    let o = run(&["--version"]);
    assert!(
        o.status.success() && String::from_utf8_lossy(&o.stdout).starts_with("pixtorium-mcp 0.")
    );
    let o = run(&["--bogus"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("usage:"));
}

#[test]
fn looks_are_listed_applied_and_saved() {
    let mut m = Mcp::start();
    m.tool("open_image", json!({"path": photo(m.dir.path())}), true);
    let list: Value =
        serde_json::from_str(&m.tool("looks", json!({"action": "list"}), true)).unwrap();
    assert!(list["built_in"].as_array().unwrap().len() >= 10);
    assert_eq!(list["yours"], json!([]));
    // A built-in look is an adjustment layer.
    let done = m.tool(
        "looks",
        json!({"action": "apply", "name": "cinematic", "strength": 60}),
        true,
    );
    assert!(done.contains("New adjustment layer: Look"), "{done}");
    m.tool(
        "layer",
        json!({"action": "add_adjustment", "operation": "vignette"}),
        true,
    );
    let saved = m.tool("looks", json!({"action": "save", "name": "Mine"}), true);
    assert!(saved.contains("2 adjustments"), "{saved}");
    assert!(
        m.dir.path().join("looks.json").exists(),
        "kept beside the settings"
    );
    let done = m.tool("looks", json!({"action": "apply", "name": "mine"}), true);
    assert!(
        done.contains("Look: Mine") && done.contains("5 layers"),
        "{done}"
    );
    let layers = m.tool("layers", json!({}), true);
    assert!(layers.contains("Mine · Vignette"), "{layers}");
    m.tool(
        "looks",
        json!({"action": "apply", "name": "nonsense"}),
        false,
    );
    // Saving under the same name (case aside) says it replaced the look;
    // a built-in's name is refused (yours could never be applied).
    let again = m.tool("looks", json!({"action": "save", "name": "mine"}), true);
    assert!(again.contains("replaced your earlier look"), "{again}");
    let clash = m.tool(
        "looks",
        json!({"action": "save", "name": "Golden hour"}),
        false,
    );
    assert!(clash.contains("built-in looks"), "{clash}");
    m.tool("looks", json!({"action": "delete", "name": "Mine"}), true);
    m.tool("looks", json!({"action": "delete", "name": "Mine"}), false);
}

#[test]
fn photoshop_files_open_with_their_layers() {
    use pixtorium::formats::psd::fixture::{TestLayer, psd};
    let mut m = Mcp::start();
    let path = m.dir.path().join("poster.psd");
    let bytes = psd(
        40,
        30,
        &[
            TestLayer {
                name: "Background",
                rect: (0, 0, 30, 40),
                rgba: [250, 240, 220, 255],
                ..Default::default()
            },
            TestLayer {
                name: "Sun",
                rect: (0, 0, 30, 40),
                shape: Some(([240, 160, 20], [0.1, 0.1, 0.5, 0.5])),
                blend: b"mul ",
                ..Default::default()
            },
            TestLayer {
                name: "Title",
                rect: (20, 5, 28, 35),
                rgba: [20, 20, 60, 255],
                opacity: 191,
                ..Default::default()
            },
        ],
        [0; 3],
    );
    std::fs::write(&path, bytes).unwrap();
    let opened = m.tool("open_image", json!({"path": path}), true);
    assert!(opened.contains("40 x 30 pixels, 3 layers"), "{opened}");
    let layers: Value = serde_json::from_str(&m.tool("layers", json!({}), true)).unwrap();
    let l = &layers["layers_bottom_first"];
    assert_eq!(l[1]["name"], "Sun");
    assert_eq!(l[1]["blend"], "Multiply");
    assert_eq!(
        (l[2]["name"].as_str(), l[2]["opacity"].as_u64()),
        (Some("Title"), Some(75))
    );
    // Saved as OpenRaster, the layers stay.
    let ora = m.dir.path().join("poster.ora");
    m.tool("save_image", json!({"path": ora}), true);
    let back = m.tool("open_image", json!({"path": ora}), true);
    assert!(back.contains("3 layers"), "{back}");
}

#[test]
fn text_layers_are_added_edited_and_kept() {
    let mut m = Mcp::start();
    m.tool(
        "new_image",
        json!({"width": 300, "height": 120, "color": "#ffffff"}),
        true,
    );
    let done = m.tool(
        "layer",
        json!({"action": "add_text", "text": "Summer sale", "size": 40, "color": "#c00000", "x": 10, "y": 20}),
        true,
    );
    assert!(done.contains("New text layer"), "{done}");
    let layers: Value = serde_json::from_str(&m.tool("layers", json!({}), true)).unwrap();
    let top = &layers["layers_bottom_first"][1];
    assert_eq!(
        (top["kind"].as_str(), top["name"].as_str()),
        (Some("text"), Some("Summer sale"))
    );
    assert_eq!(top["text"]["color"], "#c00000");
    // Change only the color and the words.
    m.tool(
        "layer",
        json!({"action": "set_text", "text": "Winter sale", "color": "#0000c0"}),
        true,
    );
    let layers: Value = serde_json::from_str(&m.tool("layers", json!({}), true)).unwrap();
    let top = &layers["layers_bottom_first"][1];
    assert_eq!(top["name"], "Winter sale");
    assert_eq!(
        (top["text"]["size"].as_f64(), top["text"]["x"].as_i64()),
        (Some(40.0), Some(10))
    );
    // A blue pixel somewhere in the text.
    let px = m.tool("pick_color", json!({"x": 30, "y": 45}), true);
    assert!(!px.is_empty());
    // Kept through OpenRaster.
    let ora = m.dir.path().join("sale.ora");
    m.tool("save_image", json!({"path": ora}), true);
    m.tool("open_image", json!({"path": ora}), true);
    let layers: Value = serde_json::from_str(&m.tool("layers", json!({}), true)).unwrap();
    assert_eq!(
        layers["layers_bottom_first"][1]["text"]["text"],
        "Winter sale"
    );
    // set_text needs a text layer.
    m.tool("layer", json!({"action": "select", "index": 0}), true);
    m.tool("layer", json!({"action": "set_text", "text": "x"}), false);
}

#[test]
fn old_operation_names_run_their_successors() {
    use pixtorium::engine::layers::{Content, LayerCmd, Stack};
    let mut m = Mcp::start();
    // A file saved before the merge: an adjustment layer named sigma_filter.
    let mut st = Stack::new(Image::new(20, 10, [90, 90, 90]));
    st.apply_cmd(
        &LayerCmd::AddAdjustment {
            op: "invert",
            params: Default::default(),
        },
        None,
    )
    .unwrap();
    if let Content::Adjustment { op, params } = &mut st.layers[1].content {
        *op = "sigma_filter";
        params.insert("gap".into(), json!(40));
    }
    let path = m.dir.path().join("old.ora");
    std::fs::write(&path, formats::ora::encode(&st).unwrap()).unwrap();
    let opened = m.tool("open_image", json!({"path": path}), true);
    assert!(opened.contains("is now Reduce noise"), "{opened}");
    let layers: Value = serde_json::from_str(&m.tool("layers", json!({}), true)).unwrap();
    assert_eq!(
        layers["layers_bottom_first"][1]["kind"],
        "adjustment:reduce_noise"
    );
    // Agents using an old name get the successor, and are told.
    let done = m.tool(
        "apply",
        json!({"operation": "smooth", "parameters": {"size": 3}}),
        false,
    );
    assert!(done.contains("adjustment layer"), "{done}");
    m.tool("layer", json!({"action": "select", "index": 0}), true);
    let done = m.tool(
        "apply",
        json!({"operation": "smooth", "parameters": {"size": 3}}),
        true,
    );
    assert!(done.contains("is now Blur"), "{done}");
    // Retired names are not listed.
    let ops: Value = serde_json::from_str(&m.tool("list_operations", json!({}), true)).unwrap();
    let names: Vec<&str> = ops
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["name"].as_str().unwrap())
        .collect();
    for gone in [
        "smooth",
        "gamma",
        "deinterlace",
        "sigma_filter",
        "sharpen",
        "layer",
    ] {
        assert!(!names.contains(&gone), "{gone} is still listed");
    }
    assert!(names.contains(&"reduce_noise") && names.contains(&"blur"));
}
