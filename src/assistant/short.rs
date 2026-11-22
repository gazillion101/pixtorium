//! AS-107: the short prompt, for any model.
//!
//! The full prompt (`super::SYSTEM` and the tools' long descriptions) is
//! about 13,900 tokens. The short one keeps what a model needs told rather
//! than learned: a few lines of policy, a recipe card of the requests that
//! take several steps, an index of the operations (each name and a few words
//! on what it does), and the tools cut down to their names and parameters'
//! names. A model tuned on the editor's calls is trained with exactly this
//! text (`pixtorium --assistant-prompt`); a general model is judged with it
//! against the full prompt before it is used for one.

use super::ToolDef;
use super::eyes::Eyes;
use serde_json::{Map, Value, json};

thread_local! {
    /// Whether this thread's requests carry the short prompt (the
    /// `PROMPT=short` setting); each run is on a thread of its own.
    static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// AS-125: and whether it is the tiny one (`PROMPT=tiny`).
    static TINY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// AS-125: sets whether this thread's short prompt is the tiny one.
pub fn set_tiny(on: bool) {
    TINY.with(|c| c.set(on));
}

/// AS-125: whether this thread's short prompt is the tiny one.
pub fn tiny() -> bool {
    TINY.with(|c| c.get())
}

/// Sets whether this thread's requests carry the short prompt.
pub fn set(on: bool) {
    ON.with(|c| c.set(on));
}

/// Whether this thread's requests carry the short prompt.
pub fn on() -> bool {
    ON.with(|c| c.get())
}

/// The policy.
pub const SYSTEM: &str = "You are the assistant inside Pixtorium, an image editor. \
You edit the user's open images by calling its tools; the user watches the result live.\n\
- Do only what was asked; an adjustment is one call with a reasonable amount (the user can undo or ask for more or less). Do not look at the picture first for an adjustment.\n\
- Reply in the language the person wrote in, in one or two short sentences saying what you changed.\n\
- Never guess coordinates or where a thing is.\n\
- What you cannot do, say so and name the nearest thing you can do; never apply another effect instead, and never say you did something you did not do.\n";

/// The requests that take more than one call, or a call that is easy to
/// get wrong (the recipes of AS-80 to AS-106, shortened).
pub const RECIPES: &str = "Recipes:\n\
- A change to one part of the picture: select it first, then apply the edit. The sky: select {shape: sky, feather: 20}. Hair, a face, skin, clothes: select {shape: person_part, part: hair | face_skin | skin | clothes, feather: 4}. The person: select {shape: subject, feather: 10}; the background: that, then select {shape: invert}.\n\
- Blur the background: apply lens_blur (focus on the subject). Cut out the subject (remove the background): select {shape: subject}, then layer {action: add_mask}.\n\
- Remove a thing or a person: select it, then apply remove_object {expand: 18}. Remove text or a watermark: apply remove_text.\n\
- Hide or cover (faces, a plate, text): select it (select {shape: faces} for faces), then apply redact.\n\
- Warmer or cooler: white_balance {method: manual, temperature: 30 or -30}. Brighter or darker: light {exposure: 0.5 or -0.5}. A color: color_balance. More colorful: vibrance. Tilted: straighten {auto: true}. Upside down: flip {axis: vertical}.\n\
- Every request ends with [State of ...]: the picture's History numbered, oldest first, and the selection in force. Read 'undo X' and 'keep Y' from it; undo {to: \"<step>\"} goes back to before a step by its name.\n\
- 'More', 'less' and 'undo that' are about the newest change; when the request has a line [Since your last reply the person did: ...], that change is the newest of those steps, made by the person themselves.\n\
- A passport photo: passport_photo. Will a store accept it: marketplace_check. A style: looks {action: apply, name}. Every picture in a folder: one convert_folder {from, to, ...} call.\n\
- How to use Pixtorium (where is X, how do I, a shortcut): help {question: the thing's name, lang}, answer from it, never from memory. Photo advice: answer from what you know and offer the edit.\n";

/// AS-99: with the finding models, things are selected by their words.
pub const WORDS: &str =
    "- To select a thing the person names, call select {shape: words, words: '...'} in English.\n";

/// Without a picture model, what to say to a request to add or change content.
pub const NO_GENERATING: &str = "- Generating pictures is not set up: to a request to add or change content, say that a picture model can be set up under Pictures in the Assistant panel.\n";

/// Words of an operation's description its index line keeps.
const GLOSS_WORDS: usize = 7;

/// The operations, a line each: the name and the start of its description
/// (`list_operations` gives the parameters).
pub fn index() -> String {
    let mut s = String::from("Operations for apply {operation, parameters}:\n");
    for o in crate::engine::catalog::all() {
        let first = o
            .description
            .split(['.', ';', ':', '('])
            .next()
            .unwrap_or("");
        let gloss: Vec<&str> = first.split_whitespace().take(GLOSS_WORDS).collect();
        s.push_str(&format!("{}: {}\n", o.name, gloss.join(" ")));
    }
    s
}

/// The short system prompt.
pub fn system(can_generate: bool, eyes: Eyes) -> String {
    let mut s = SYSTEM.to_string();
    if eyes.words {
        s.push_str(WORDS);
    }
    if !can_generate {
        s.push_str(NO_GENERATING);
    }
    s.push_str(RECIPES);
    // AS-125: a tuned model has learned the operations (list_operations and
    // help give their descriptions).
    if !tiny() {
        s.push_str(&index());
    }
    s
}

/// The tools cut down: the first sentence of each description and the
/// names of its parameters, nothing about their types, ranges or choices
/// (learned from the training; the editor still checks every call, AS-98).
pub fn tools(defs: &[ToolDef]) -> Vec<ToolDef> {
    defs.iter()
        .map(|d| {
            let mut schema = names(&d.schema);
            // AS-122: a folder is `convert_folder`; macro's folder arguments
            // (still taken) are not shown, so there is one way to say it.
            if d.name == "macro"
                && let Some(p) = schema["properties"].as_object_mut()
            {
                p.retain(|k, _| matches!(k.as_str(), "image" | "action" | "name" | "steps"));
            }
            ToolDef {
                name: d.name.clone(),
                description: first_sentence(&d.description),
                schema,
            }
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

/// `pixtorium --assistant-prompt`: the short system prompt and tools as
/// JSON, for this computer's finding models and no picture model (as the
/// training runs have it): `{"system": ..., "tools": [{name, description,
/// parameters}]}`.
/// AS-125: [`dump`] of the tiny prompt.
pub fn dump_tiny() -> String {
    let was = tiny();
    set_tiny(true);
    let out = dump();
    set_tiny(was);
    out
}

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
    fn the_short_prompt_keeps_every_name() {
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
            // macro's folder arguments are left out (AS-122).
            if f.name != "macro" {
                assert_eq!(names(f), names(s), "{}", f.name);
            }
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
        // The prompt and tools together are well under half the full ones,
        // and the index names every operation.
        let s = system(false, Eyes::default());
        let full_system = super::super::system_prompt(false, Eyes::default());
        assert!(
            (s.len() + size(&small)) * 2 < full_system.len() + size(&full),
            "{} of {}",
            s.len() + size(&small),
            full_system.len() + size(&full)
        );
        for o in crate::engine::catalog::all() {
            assert!(s.contains(&format!("\n{}: ", o.name)), "{}", o.name);
        }
        assert!(s.contains("select {shape: sky, feather: 20}"));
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
                ..Default::default()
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
    fn a_short_run_sends_the_short_prompt() {
        set(true);
        let short = sent();
        set(false);
        let full = sent();
        assert!(short.system.starts_with(SYSTEM));
        assert!(short.system.contains("posterize: "));
        let apply = |s: &Seen| s.tools.iter().find(|t| t.name == "apply").cloned().unwrap();
        assert_eq!(apply(&short).schema["properties"]["operation"], json!({}));
        assert!(
            apply(&full).schema["properties"]["operation"]
                .get("enum")
                .is_some()
        );
        assert_eq!(short.tools.len(), full.tools.len());
    }

    /// AS-122: the small model sees one folder tool: macro shows none of the
    /// folder arguments, convert_folder shows its folders as needed.
    #[test]
    fn a_folder_has_one_tool_in_the_short_list() {
        let d: Value = serde_json::from_str(&dump()).unwrap();
        let tool = |n: &str| {
            d["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == n)
                .unwrap()
                .clone()
        };
        let macro_args: Vec<String> = tool("macro")["parameters"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert!(
            macro_args
                .iter()
                .all(|k| ["image", "action", "name", "steps"].contains(&k.as_str())),
            "{macro_args:?}"
        );
        let folder = tool("convert_folder");
        assert_eq!(folder["parameters"]["required"], json!(["from", "to"]));
        assert!(
            folder["parameters"]["properties"]
                .as_object()
                .unwrap()
                .contains_key("preset")
        );
    }

    /// AS-125: the tiny prompt is the short one without the operations'
    /// glossary: the rules and recipes kept, the tools the same.
    #[test]
    fn the_tiny_prompt_leaves_out_the_glossary() {
        let short: Value = serde_json::from_str(&dump()).unwrap();
        let small: Value = serde_json::from_str(&dump_tiny()).unwrap();
        let (s, t) = (
            short["system"].as_str().unwrap(),
            small["system"].as_str().unwrap(),
        );
        assert!(t.starts_with(SYSTEM) && t.contains(RECIPES.trim_end()));
        assert!(
            s.contains("curves: ") && !t.contains("curves: "),
            "the glossary is out"
        );
        assert!(t.len() * 3 < s.len(), "{} of {}", t.len(), s.len());
        assert_eq!(short["tools"], small["tools"]);
        assert!(!tiny(), "dump_tiny leaves the thread as it was");
    }

    #[test]
    fn the_dump_is_what_a_short_run_sends() {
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
