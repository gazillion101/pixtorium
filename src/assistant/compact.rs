//! AS-107: the compact prompt for a model tuned on the editor's own calls.
//!
//! The full prompt (`super::SYSTEM` and the tools' long descriptions) teaches
//! a general model the editor's recipes; a model tuned on traces of those
//! recipes has them in its weights, so it gets a few lines of policy and the
//! tools cut down to their names and parameters. The training data is made
//! with exactly this text (`pixtorium --assistant-prompt`), so what the model
//! saw in training is what it is sent.

use super::ToolDef;
use super::eyes::Eyes;
use serde_json::{Map, Value, json};

thread_local! {
    /// Whether this thread's requests carry the compact prompt (the
    /// `PROMPT=compact` setting); each run is on a thread of its own.
    static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sets whether this thread's requests carry the compact prompt.
pub fn set(on: bool) {
    ON.with(|c| c.set(on));
}

/// Whether this thread's requests carry the compact prompt.
pub fn on() -> bool {
    ON.with(|c| c.get())
}

/// The policy a tuned model still needs to be told.
pub const SYSTEM: &str = "You are the assistant inside Pixtorium, an image editor. \
You edit the user's open images by calling its tools; the user watches the result live.\n\
- Do only what was asked; an adjustment is one call with a reasonable amount (the user can undo or ask for more or less).\n\
- Reply in the language the person wrote in, in one or two short sentences saying what you changed.\n\
- Never guess coordinates or where a thing is.\n\
- What you cannot do, say so and name the nearest thing you can do; never apply another effect instead, and never say you did something you did not do.\n\
- list_operations describes every operation and its parameters.\n";

/// AS-99: with the finding models, things are selected by their words.
pub const WORDS: &str =
    "- To select a thing the person names, call select {shape: words, words: '...'} in English.\n";

/// Without a picture model, what to say to a request to add or change content.
pub const NO_GENERATING: &str = "- Generating pictures is not set up: to a request to add or change content, say that a picture model can be set up under Pictures in the Assistant panel.\n";

/// The compact system prompt.
pub fn system(can_generate: bool, eyes: Eyes) -> String {
    let mut s = SYSTEM.to_string();
    if eyes.words {
        s.push_str(WORDS);
    }
    if !can_generate {
        s.push_str(NO_GENERATING);
    }
    s
}

/// The tools cut down: the first sentence of each description and the
/// names of its parameters, nothing about their types, ranges or choices
/// (learned from the training; the editor still checks every call, AS-98).
pub fn tools(defs: &[ToolDef]) -> Vec<ToolDef> {
    defs.iter()
        .map(|d| ToolDef {
            name: d.name.clone(),
            description: first_sentence(&d.description),
            schema: names(&d.schema),
        })
        .collect()
}

/// The first sentence of `s` (up to its first full stop followed by a
/// space), and of a long one only its first clause (up to a `;` or `:` past
/// `LONG` characters).
fn first_sentence(s: &str) -> String {
    let s = match s.find(". ") {
        Some(i) => &s[..=i],
        None => s,
    };
    if s.len() <= LONG {
        return s.to_string();
    }
    match s[LONG..].find([';', ':']) {
        Some(i) => format!("{}.", s[..LONG + i].trim_end()),
        None => s.to_string(),
    }
}

/// A description longer than this is cut at its next clause.
const LONG: usize = 120;

/// A schema with only its parameters' names (and which are required).
fn names(v: &Value) -> Value {
    let props: Map<String, Value> = v["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| (name.clone(), json!({})))
        .collect();
    let mut out = json!({"type": "object", "properties": props});
    if let Some(r) = v.get("required") {
        out["required"] = r.clone();
    }
    out
}

/// `pixtorium --assistant-prompt`: the compact system prompt and tools as
/// JSON, for this computer's finding models and no picture model (as the
/// training runs have it): `{"system": ..., "tools": [{name, description,
/// parameters}]}`.
pub fn dump() -> String {
    let defs = super::parse_tools(&json!({"tools": crate::mcp::tool_list()}));
    let eyes = Eyes::here();
    let tools: Vec<Value> = tools(&super::model_tools(&defs, false, eyes))
        .into_iter()
        .map(|t| json!({"name": t.name, "description": t.description, "parameters": t.schema}))
        .collect();
    serde_json::to_string_pretty(&json!({"system": system(false, eyes), "tools": tools}))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_tools() -> Vec<ToolDef> {
        super::super::parse_tools(&json!({"tools": crate::mcp::tool_list()}))
    }

    #[test]
    fn the_compact_prompt_keeps_every_name() {
        let full = full_tools();
        let small = tools(&full);
        assert_eq!(full.len(), small.len());
        let size = |t: &[ToolDef]| -> usize {
            t.iter()
                .map(|d| d.description.len() + d.schema.to_string().len())
                .sum()
        };
        // A fraction of the full tools.
        assert!(
            size(&small) * 3 < size(&full),
            "{} of {}",
            size(&small),
            size(&full)
        );
        for (f, s) in full.iter().zip(&small) {
            assert_eq!(f.name, s.name);
            let names = |d: &ToolDef| -> Vec<String> {
                d.schema["properties"]
                    .as_object()
                    .map(|p| p.keys().cloned().collect())
                    .unwrap_or_default()
            };
            assert_eq!(names(f), names(s), "{}", f.name);
            assert!(
                !s.schema.to_string().contains("\"description\""),
                "{}",
                s.name
            );
        }
        let apply = small.iter().find(|d| d.name == "apply").unwrap();
        // Names only: no operation list, no choices.
        assert_eq!(apply.schema["properties"]["operation"], json!({}));
        assert!(!small.iter().any(|d| d.schema.to_string().contains("enum")));
        // The system prompt is a fraction of the full one.
        let s = system(false, Eyes::default());
        assert!(s.len() * 5 < super::super::system_prompt(false, Eyes::default()).len());
        assert!(s.contains("Generating pictures is not set up"));
        assert!(!system(true, Eyes::default()).contains("not set up"));
        let words = Eyes {
            words: true,
            ..Eyes::default()
        };
        assert!(system(true, words).contains("shape: words"));
    }

    #[test]
    fn first_sentences() {
        assert_eq!(
            first_sentence("Selects an area. Shapes: all."),
            "Selects an area."
        );
        assert_eq!(first_sentence("No full stop"), "No full stop");
        assert_eq!(
            first_sentence("Version 1.5 only. More."),
            "Version 1.5 only."
        );
        let long = format!("{}; then more words", "x".repeat(130));
        assert_eq!(first_sentence(&long), format!("{}.", "x".repeat(130)));
    }

    /// A model that answers at once and keeps what it was sent.
    struct Seen {
        system: String,
        tools: Vec<ToolDef>,
    }

    impl super::super::provider::Provider for Seen {
        fn chat(
            &mut self,
            turns: &[super::super::provider::Turn],
            tools: &[ToolDef],
        ) -> Result<super::super::provider::Reply, String> {
            if let Some(super::super::provider::Turn::System(s)) = turns.first() {
                self.system = s.clone();
            }
            self.tools = tools.to_vec();
            Ok(super::super::provider::Reply {
                text: "Nothing to do.".into(),
                calls: vec![],
            })
        }
        fn describe(&self) -> String {
            "seen".into()
        }
    }

    fn sent() -> Seen {
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            crate::core::Image::new(8, 8, [1, 2, 3]),
            None,
        ));
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let mut model = Seen {
            system: String::new(),
            tools: vec![],
        };
        let _ = super::super::run(
            &mut model,
            &mut Vec::new(),
            "hello",
            &mut mcp,
            &mut |_| {},
            &std::sync::atomic::AtomicBool::new(false),
        );
        model
    }

    #[test]
    fn a_compact_run_sends_the_compact_prompt() {
        set(true);
        let compact = sent();
        set(false);
        let full = sent();
        assert!(compact.system.starts_with(SYSTEM));
        assert!(compact.system.len() * 5 < full.system.len());
        let apply = |s: &Seen| s.tools.iter().find(|t| t.name == "apply").cloned().unwrap();
        assert_eq!(apply(&compact).schema["properties"]["operation"], json!({}));
        assert!(
            apply(&full).schema["properties"]["operation"]
                .get("enum")
                .is_some()
        );
        assert_eq!(compact.tools.len(), full.tools.len());
    }

    #[test]
    fn the_dump_is_what_a_compact_run_sends() {
        let d: Value = serde_json::from_str(&dump()).unwrap();
        assert!(
            d["system"]
                .as_str()
                .unwrap()
                .starts_with("You are the assistant")
        );
        let names: Vec<&str> = d["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"apply") && names.contains(&"select"));
    }
}
