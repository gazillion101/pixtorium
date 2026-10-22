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
        match self {
            Step::Tool { tool, arguments } => {
                let a = |k: &str| arguments[k].as_str().unwrap_or("").replace('_', " ");
                match tool.as_str() {
                    "apply" => a("operation"),
                    "select" => format!("select {}", a("shape")),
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

/// UX-206: the ready-made macros: the whole picture
/// through the Dust cleaner twice, a coarse pass and a fine one.
pub fn ready_made() -> Vec<Macro> {
    let pass = |dark: bool, gap: i32, strength: i32| {
        Step::tool(
            "apply",
            json!({"operation": "dust_cleaner", "parameters": {"dust": if dark { "dark" } else { "light" }, "gap": gap, "strength": strength}}),
        )
    };
    [("Heavy black dust", true), ("Heavy white dust", false)]
        .into_iter()
        .map(|(name, dark)| Macro {
            name: name.into(),
            steps: vec![
                Step::tool("select", json!({"shape": "none"})),
                pass(dark, 20, 5),
                pass(dark, 12, 2),
            ],
        })
        .collect()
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

/// Keeps `m`, replacing one of the same name.
pub fn keep(m: Macro) -> Result<(), String> {
    let mut all = load();
    all.retain(|x| !x.name.eq_ignore_ascii_case(&m.name));
    all.push(m);
    save(&all)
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
}
