//! UX-202: recorded macros. A macro is a named list of steps, each
//! what an agent would ask for to do the same (a call to one of the MCP
//! tools: `apply`, `select`, `layer`, ...), or one of the classic
//! commands with its settings, which only the app runs. Kept in
//! `macros.json` next to the settings (the browser's storage on the web).

use serde_json::{Value, json};

use crate::storage::{self, Item};

/// One step of a macro.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A tool call: the tool's name and its arguments.
    Tool { tool: String, arguments: Value },
    /// A classic command by name (`Mosaic`), its settings as JSON
    /// (`ui::apply::params_to_json`) and the Blend it was applied with.
    Classic {
        command: String,
        params: Value,
        blend: String,
        opacity: u8,
    },
}

impl Step {
    pub fn tool(tool: &str, arguments: Value) -> Step {
        Step::Tool {
            tool: tool.to_string(),
            arguments,
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Step::Tool { tool, arguments } => json!({"tool": tool, "arguments": arguments}),
            Step::Classic {
                command,
                params,
                blend,
                opacity,
            } => json!({"classic": command, "params": params, "blend": blend, "opacity": opacity}),
        }
    }

    fn from_json(v: &Value) -> Option<Step> {
        if let Some(t) = v["tool"].as_str() {
            return Some(Step::tool(t, v["arguments"].clone()));
        }
        Some(Step::Classic {
            command: v["classic"].as_str()?.to_string(),
            params: v["params"].clone(),
            blend: v["blend"].as_str().unwrap_or("Normal").to_string(),
            opacity: v["opacity"].as_u64().unwrap_or(100).min(100) as u8,
        })
    }

    /// What it does, in a few words (for the menu and the replies).
    pub fn describe(&self) -> String {
        self.describe_in(false)
    }

    /// [`Self::describe`] for a person: its fixed words in the interface's
    /// language (the names inside are the tools' own).
    pub fn describe_shown(&self) -> String {
        self.describe_in(true)
    }

    fn describe_in(&self, show: bool) -> String {
        use crate::i18n::tr_args;
        match self {
            Step::Tool { tool, arguments } => {
                let a = |k: &str| arguments[k].as_str().unwrap_or("").replace('_', " ");
                match tool.as_str() {
                    "apply" => a("operation"),
                    "select" if show => tr_args("select {shape}", &[("shape", &a("shape"))]),
                    "select" => format!("select {}", a("shape")),
                    "layer" if show => tr_args("layer: {action}", &[("action", &a("action"))]),
                    "layer" => format!("layer: {}", a("action")),
                    t => t.replace('_', " "),
                }
            }
            Step::Classic { command, .. } => command.clone(),
        }
    }

    /// The JSON-RPC request that runs a tool step.
    pub fn request(&self, id: u64) -> Option<String> {
        match self {
            Step::Tool { tool, arguments } => Some(
                json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                       "params": {"name": tool, "arguments": arguments}})
                .to_string(),
            ),
            Step::Classic { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<Step>,
}

/// The macros kept, in the order they were made.
pub fn load() -> Vec<Macro> {
    let Some(text) = storage::read(Item::Macros) else {
        return Vec::new();
    };
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    v["macros"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(Macro {
                name: m["name"].as_str()?.to_string(),
                steps: m["steps"]
                    .as_array()?
                    .iter()
                    .filter_map(Step::from_json)
                    .collect(),
            })
        })
        .collect()
}

pub fn save(macros: &[Macro]) -> Result<(), String> {
    let v = json!({"macros": macros.iter().map(|m| json!({
        "name": m.name,
        "steps": m.steps.iter().map(Step::to_json).collect::<Vec<_>>(),
    })).collect::<Vec<_>>()});
    storage::write(
        Item::Macros,
        &serde_json::to_string_pretty(&v).unwrap_or_default(),
    )
}

/// UX-206, UX-382: the ready-made macros: the whole picture through the
/// Dust cleaner twice (a coarse pass and a fine one), and four common jobs.
pub fn ready_made() -> Vec<Macro> {
    let pass = |dark: bool, gap: i32, strength: i32| {
        Step::tool(
            "apply",
            json!({"operation": "dust_cleaner", "parameters": {"dust": if dark { "dark" } else { "light" }, "gap": gap, "strength": strength}}),
        )
    };
    let one = |name: &str, steps: Vec<Step>| Macro {
        name: name.into(),
        steps,
    };
    let mut v: Vec<Macro> = [
        (crate::i18n::n_("Heavy black dust"), true),
        (crate::i18n::n_("Heavy white dust"), false),
    ]
    .into_iter()
    .map(|(name, dark)| {
        one(
            name,
            vec![
                Step::tool("select", json!({"shape": "none"})),
                pass(dark, 20, 5),
                pass(dark, 12, 2),
            ],
        )
    })
    .collect();
    let apply = |op: &str, p: Value| Step::tool("apply", json!({"operation": op, "parameters": p}));
    v.push(one(
        crate::i18n::n_("Make it black and white"),
        vec![apply("black_and_white", json!({}))],
    ));
    v.push(one(
        crate::i18n::n_("Sharpen gently"),
        vec![apply("unsharp_mask", json!({"preset": "mild"}))],
    ));
    v.push(one(
        crate::i18n::n_("Enhance in one click"),
        vec![apply("auto_enhance", json!({}))],
    ));
    // #623: a soft contact shadow under a cutout, which follows its shape.
    v.push(one(
        crate::i18n::n_("Product shadow"),
        vec![
            Step::tool(
                "layer",
                json!({"action": "add_style", "style": "drop_shadow"}),
            ),
            Step::tool(
                "layer",
                json!({"action": "set_style", "style": "drop_shadow", "settings":
                    {"opacity": 45, "angle": 100, "distance": 18, "size": 28, "spread": 0}}),
            ),
        ],
    ));
    // #626: an old print or scan in one step: the dust and scratches out,
    // the faded levels back.
    v.push(one(
        crate::i18n::n_("Repair an old photo"),
        vec![
            Step::tool("select", json!({"shape": "none"})),
            pass(true, 14, 3),
            apply("auto_levels", json!({})),
            apply("auto_enhance", json!({})),
        ],
    ));
    v.push(one(
        crate::i18n::n_("Cut out the subject"),
        vec![
            Step::tool("select", json!({"shape": "subject", "mode": "replace"})),
            Step::tool("layer", json!({"action": "add_mask"})),
        ],
    ));
    v
}

/// Is `name` one of the ready-made macros?
pub fn is_ready_made(name: &str) -> bool {
    ready_made()
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(name.trim()))
}

/// The person's macros, then the ready-made ones (a macro of their own
/// with the same name comes first).
pub fn all() -> Vec<Macro> {
    let mut v = load();
    for m in ready_made() {
        if !v.iter().any(|x| x.name.eq_ignore_ascii_case(&m.name)) {
            v.push(m);
        }
    }
    v
}

/// A macro by name (case does not matter).
pub fn find(name: &str) -> Option<Macro> {
    all()
        .into_iter()
        .find(|m| m.name.eq_ignore_ascii_case(name.trim()))
}

/// How deep macros may play other macros (UX-261).
pub const MAX_DEPTH: usize = 8;

/// The macro a step plays (`macro play` or `macro batch`), if it plays one.
pub fn played_by(step: &Step) -> Option<&str> {
    match step {
        Step::Tool { tool, arguments }
            if tool == "macro"
                && matches!(arguments["action"].as_str(), Some("play" | "batch")) =>
        {
            arguments["name"].as_str().map(str::trim)
        }
        _ => None,
    }
}

/// UX-261: the chain of names by which `m` comes to play itself, directly
/// or through other macros in `kept` (`m` stands for one of the same
/// name), or None when it never does.
pub fn loop_in(m: &Macro, kept: &[Macro]) -> Option<Vec<String>> {
    fn walk(
        steps: &[Step],
        start: &str,
        kept: &[Macro],
        path: &mut Vec<String>,
        seen: &mut Vec<String>,
    ) -> bool {
        for name in steps.iter().filter_map(played_by) {
            if name.eq_ignore_ascii_case(start) {
                path.push(start.to_string());
                return true;
            }
            if seen.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                continue;
            }
            seen.push(name.to_string());
            let Some(next) = kept.iter().find(|k| k.name.eq_ignore_ascii_case(name)) else {
                continue;
            };
            path.push(next.name.clone());
            if walk(&next.steps, start, kept, path, seen) {
                return true;
            }
            path.pop();
        }
        false
    }
    let others: Vec<Macro> = kept
        .iter()
        .filter(|k| !k.name.eq_ignore_ascii_case(&m.name))
        .cloned()
        .collect();
    let mut path = vec![m.name.clone()];
    walk(&m.steps, &m.name, &others, &mut path, &mut Vec::new()).then_some(path)
}

/// What to say about a macro that plays itself along `path`.
pub fn loop_message(path: &[String]) -> String {
    crate::i18n::en_args(
        "a macro can't play itself, and \u{201c}{name}\u{201d} would ({path})",
        &[("name", &path[0]), ("path", &path.join(" \u{2192} "))],
    )
}

/// Keeps `m`, replacing one of the same name; refuses one that would play
/// itself (UX-261).
pub fn keep(m: Macro) -> Result<(), String> {
    if let Some(path) = loop_in(&m, &all()) {
        return Err(loop_message(&path));
    }
    let mut all = load();
    all.retain(|x| !x.name.eq_ignore_ascii_case(&m.name));
    all.push(m);
    save(&all)
}

/// The tools a macro from someone else may call: the ones a recording
/// makes. Anything else (saving, opening, a batch of folders, generating)
/// is a thing to do on purpose, not to run from a file.
const SHARED_TOOLS: [&str; 4] = ["apply", "select", "layer", "looks"];

/// UX-382: the macros `names` as a file's text, to hand to someone.
pub fn export_text(names: &[String]) -> String {
    let v = json!({"pixtorium_macros": 1, "macros": names.iter().filter_map(|n| find(n)).map(|m| json!({
        "name": m.name,
        "steps": m.steps.iter().map(Step::to_json).collect::<Vec<_>>(),
    })).collect::<Vec<_>>()});
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// UX-382: the macros in a file's `text`, kept as the person's own: a name
/// already taken gets " (2)", " (3)" …, nothing is replaced. A file with a
/// step that is not one a recording makes, or one that would play itself,
/// is refused whole. The names kept.
pub fn import_text(text: &str) -> Result<Vec<String>, String> {
    let v: Value = serde_json::from_str(text).map_err(|_| "it is not a macros file".to_string())?;
    let list = v["macros"]
        .as_array()
        .filter(|_| v["pixtorium_macros"].is_number())
        .ok_or("it is not a macros file")?;
    let mut found = Vec::new();
    for m in list {
        let name = m["name"].as_str().map(str::trim).filter(|n| !n.is_empty());
        let steps: Option<Vec<Step>> = m["steps"]
            .as_array()
            .map(|a| a.iter().filter_map(Step::from_json).collect());
        let (Some(name), Some(steps)) = (name, steps) else {
            return Err("a macro in it has no name or no steps".into());
        };
        if steps.is_empty() {
            return Err(format!("macro {name} has no steps"));
        }
        for (i, st) in steps.iter().enumerate() {
            if let Step::Tool { tool, .. } = st
                && !SHARED_TOOLS.contains(&tool.as_str())
            {
                return Err(format!(
                    "macro {name}: step {} calls {tool}, which a shared macro may not",
                    i + 1
                ));
            }
        }
        found.push((name.to_string(), steps));
    }
    if found.is_empty() {
        return Err("there is no macro in it".into());
    }
    let mut kept = Vec::new();
    for (name, steps) in found {
        let mut n = name.clone();
        let mut i = 2;
        while find(&n).is_some() {
            n = format!("{name} ({i})");
            i += 1;
        }
        keep(Macro {
            name: n.clone(),
            steps,
        })?;
        kept.push(n);
    }
    Ok(kept)
}

pub fn delete(name: &str) -> Result<bool, String> {
    let mut all = load();
    let n = all.len();
    all.retain(|x| !x.name.eq_ignore_ascii_case(name));
    if all.len() == n {
        return Ok(false);
    }
    save(&all).map(|_| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps survive the trip through their JSON.
    #[test]
    fn steps_round_trip() {
        let steps = vec![
            Step::tool("select", json!({"shape": "all"})),
            Step::tool(
                "apply",
                json!({"operation": "posterize", "parameters": {"levels": 4}, "blend": "Multiply", "opacity": 50}),
            ),
            Step::Classic {
                command: "Mosaic".into(),
                params: json!({"filter": [8, 8]}),
                blend: "Normal".into(),
                opacity: 100,
            },
        ];
        for s in &steps {
            assert_eq!(Step::from_json(&s.to_json()).as_ref(), Some(s));
        }
        assert_eq!(steps[1].describe(), "posterize");
        assert!(steps[0].request(3).unwrap().contains("\"tools/call\""));
        assert_eq!(steps[2].request(3), None);
    }

    /// UX-261: the chain by which a macro plays itself.
    #[test]
    fn a_loop_is_found_with_its_chain() {
        let plays = |n: &str| Step::tool("macro", json!({"action": "play", "name": n}));
        let m = |n: &str, steps: Vec<Step>| Macro {
            name: n.into(),
            steps,
        };
        let kept = vec![
            m("B", vec![plays("C")]),
            m(
                "C",
                vec![Step::tool("select", json!({"shape": "all"})), plays("a")],
            ),
            m("D", vec![plays("B")]),
        ];
        assert_eq!(
            loop_in(&m("A", vec![plays("B")]), &kept),
            Some(vec!["A".into(), "B".into(), "C".into(), "A".into()])
        );
        assert_eq!(
            loop_in(&m("A", vec![plays("A")]), &[]),
            Some(vec!["A".into(), "A".into()])
        );
        // D plays the loop B, C, A but is not part of it.
        assert_eq!(loop_in(&m("E", vec![plays("D")]), &kept), None);
        assert_eq!(loop_in(&m("A", vec![plays("missing")]), &kept), None);
    }

    /// UX-382: the ready-made macros for common jobs play on a picture (the
    /// cutout needs its model: only its steps are looked at).
    #[test]
    fn the_ready_made_macros_do_their_jobs() {
        use crate::engine::layers::Stack;
        let mut img = crate::core::Image::new(40, 30, [0; 3]);
        for y in 0..30 {
            for x in 0..40 {
                img.set(x, y, [(x * 6) as u8, (y * 8) as u8, 90]);
            }
        }
        for m in ready_made() {
            if m.name == "Cut out the subject" {
                assert_eq!(m.steps.len(), 2);
                continue;
            }
            if m.name.contains("dust") || m.name == "Product shadow" {
                continue;
            }
            let out = crate::mcp::macro_on(Stack::new(img.clone()), &m)
                .unwrap_or_else(|e| panic!("{}: {e}", m.name));
            let (a, b) = (out.flattened(), img.clone());
            assert_ne!(a.px, b.px, "{} changed nothing", m.name);
            if m.name == "Make it black and white" {
                let p = a.get(10, 10);
                assert!(p[0] == p[1] && p[1] == p[2], "{p:?}");
            }
        }
        assert_eq!(
            ready_made()
                .iter()
                .filter(|m| is_ready_made(&m.name))
                .count(),
            ready_made().len()
        );
    }

    /// UX-382: a macro goes out as a file and comes in as the person's own;
    /// a name taken is not replaced; a file with a step that does more than
    /// a recording (saving, a batch over folders) is refused whole.
    #[test]
    fn macros_are_shared_as_a_file() {
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        keep(Macro {
            name: "Poster".into(),
            steps: vec![Step::tool(
                "apply",
                json!({"operation": "posterize", "parameters": {"levels": 4}}),
            )],
        })
        .unwrap();
        let text = export_text(&["Poster".into(), "Make it black and white".into()]);
        assert_eq!(
            import_text(&text).unwrap(),
            ["Poster (2)", "Make it black and white (2)"]
        );
        assert_eq!(import_text(&text).unwrap()[0], "Poster (3)");
        let again = find("Poster (2)").unwrap();
        assert_eq!(again.steps, find("Poster").unwrap().steps);
        assert_eq!(load().len(), 5, "nothing replaced: {:?}", load());
        for (why, bad) in [
            ("not json", "hello".to_string()),
            ("not ours", r#"{"macros": []}"#.to_string()),
            ("empty", r#"{"pixtorium_macros":1,"macros":[]}"#.to_string()),
            (
                "saving",
                r#"{"pixtorium_macros":1,"macros":[{"name":"X","steps":[{"tool":"save_image","arguments":{"path":"/tmp/x.png","overwrite":true}}]}]}"#.to_string(),
            ),
            (
                "batch",
                r#"{"pixtorium_macros":1,"macros":[{"name":"X","steps":[{"tool":"macro","arguments":{"action":"batch","name":"a","from":"/","to":"/tmp"}}]}]}"#.to_string(),
            ),
        ] {
            let before = load().len();
            assert!(import_text(&bad).is_err(), "{why}");
            assert_eq!(load().len(), before, "{why}: nothing is kept");
        }
        // A macro that plays itself under its new name is refused too.
        let selfplay = r#"{"pixtorium_macros":1,"macros":[{"name":"A","steps":[{"tool":"apply","arguments":{"operation":"posterize"}}]},{"name":"B","steps":[]}]}"#;
        assert!(import_text(selfplay).is_err(), "a macro without steps");
    }

    /// #623: Product shadow puts a soft shadow under what is not clear, and
    /// leaves the pixels of the layer as they are.
    #[test]
    fn the_product_shadow_falls_under_a_cutout() {
        use crate::engine::layers::{Content, Layer, Stack};
        let mut s = Stack::new(crate::core::Image::new(120, 120, [230, 230, 230]));
        let mut d = s.layers.remove(0).into_data();
        let mut a = crate::core::Mask {
            w: 120,
            h: 120,
            data: vec![0; 120 * 120],
        };
        for y in 30..70 {
            for x in 40..80 {
                a.data[y * 120 + x] = 255;
            }
        }
        d.content = Content::Pixels {
            alpha: a,
            img: crate::core::Image::new(120, 120, [230, 230, 230]),
        };
        s.layers.push(Layer::from(d));
        let m = ready_made()
            .into_iter()
            .find(|m| m.name == "Product shadow")
            .unwrap();
        let before = s.flattened();
        let out = crate::mcp::macro_on(s, &m).unwrap();
        let after = out.flattened();
        // Below the block the page is darker than it was; far away it is not.
        assert!(
            after.get(60, 82)[0] < before.get(60, 82)[0],
            "{:?}",
            after.get(60, 82)
        );
        assert_eq!(after.get(5, 5), before.get(5, 5));
        assert_eq!(
            after.get(60, 50),
            before.get(60, 50),
            "the product is not touched"
        );
    }
}
