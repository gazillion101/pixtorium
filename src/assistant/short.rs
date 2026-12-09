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
- Do only what was asked; an adjustment is one call with a reasonable amount (the user can undo or ask for more or less). Do not call view_image first for an adjustment.\n\
- The request comes with a small view of the picture as it is now: when what to do depends on it (is it too dark, tilted, black and white, is there sky, a cat), decide from what you see; if it does not need the change, change nothing and say why. A question or a request for advice is still answered in words, offering to do it, even when you see what to fix.\n\
- Every request ends with a [The editor looked at the picture: ...] line: what the editor found wrong, each with the call that fixes it, and what it did not find. Answer a question about the picture's exposure, color or noise in words from it, offering the fix and changing nothing until asked; for 'fix what is wrong' or 'make it look better', make the calls it names. A request to change something is done as asked, whatever the line says. Each change's reply says what the editor found in the result (no longer found, still found, new): say what you changed as it says; when a fix you made did not work or made something new wrong, fix that with the call it names; a change the person asked for stays.\n\
- Reply in the language the person wrote in, in one or two short sentences saying what you changed.\n\
- Never guess coordinates or where a thing is.\n\
- What you cannot do, say so and name the nearest thing you can do; never apply another effect instead, and never say you did something you did not do.\n";

/// The requests that take more than one call, or a call that is easy to
/// get wrong (the recipes of AS-80 to AS-106, shortened).
pub const RECIPES: &str = "Recipes:\n\
- A change to one part of the picture: select it first, then apply the edit. The sky: select {shape: sky, feather: 20}. Hair, a face, skin, clothes: select {shape: person_part, part: hair | face_skin | skin | clothes, feather: 4}. The person: select {shape: subject, feather: 10}; the background: that, then select {shape: invert}.\n\
- Blur the background: apply lens_blur (focus on the subject). Cut out the subject (remove the background): select {shape: subject}, then layer {action: add_mask}.\n\
- Remove a thing or a person: select it, then apply remove_object {expand: 18}. Remove text or a watermark: apply remove_text.\n\
- Add, replace or change a thing (add a boat to the lake, a hat on him, make the wall brick, use AI to add): select where (select {shape: words, words: '...'} in English, or a rectangle), then generate {prompt: in English, what should be there and how it fits the light, colors and perspective}; never apply an effect instead. A sky in a named style (sunset, dusk, overcast, dramatic): apply replace_sky. Words on the picture: layer {action: add_text}. When generate refuses, say what it said.\n\
- Hide or cover (faces, a plate, text): select it (select {shape: faces} for faces), then apply redact.\n\
- Warmer or cooler: white_balance {method: manual, temperature: 30 or -30}. Brighter or darker: light {exposure: 0.5 or -0.5}. A color: color_balance. More colorful: vibrance. Tilted: straighten {auto: true}. Upside down: flip {axis: vertical}.\n\
- Sharpen: unsharp_mask. A border: border. A square or another shape: crop. A pen or pencil drawing: line_drawing. In a painter's style (Van Gogh, Kandinsky): styles_ai. A named look (old film, vintage, cinematic): looks {action: apply, name}.\n\
- Every request ends with [State of ...]: the picture's History numbered, oldest first, and the selection in force. Read 'undo X' and 'keep Y' from it; undo {to: \"<step>\"} goes back to before a step by its name.\n\
- 'More', 'less' and 'undo that' are about the newest change; when the request has a line [Since your last reply the person did: ...], that change is the newest of those steps, made by the person themselves.\n\
- A passport photo: passport_photo. Will a store accept it: marketplace_check. Every picture in a folder: one convert_folder {from, to, ...} call.\n\
- How to use Pixtorium (where is X, how do I, a shortcut): help {question: the thing's name, lang}, answer from it, never from memory. Photo advice: answer from what you know and offer the edit. A polite request for a change ('could you...', 'is it possible to...', 'can you...', in any language) is a request: do it, do not look it up.\n";

/// AS-99: with the finding models, things are selected by their words.
pub const WORDS: &str =
    "- To select a thing the person names, call select {shape: words, words: '...'} in English.\n";

/// Words of an operation's description its index line keeps.
const GLOSS_WORDS: usize = 10;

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

/// AS-127: every finding model, as the short prompt is written for.
pub const EVERY: Eyes = Eyes {
    words: true,
    parts: true,
    text: true,
};

/// The short system prompt, the same on every computer (AS-127): what is
/// not installed is refused by its tool, not left out of the prompt.
pub fn system() -> String {
    let mut s = SYSTEM.to_string();
    s.push_str(WORDS);
    s.push_str(RECIPES);
    s.push_str(&index());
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

/// AS-127: the short prompt's tools from the editor's, the same on every
/// computer: the finding tools and `generate` are always there.
pub fn fixed_tools(defs: &[ToolDef]) -> Vec<ToolDef> {
    tools(&super::model_tools(defs, true, EVERY))
}

/// `pixtorium --assistant-prompt`: the short system prompt and tools as
/// JSON, as every computer sends them (AS-127): `{"system": ..., "tools":
/// [{name, description, parameters}]}`.
pub fn dump() -> String {
    let defs = super::parse_tools(&json!({"tools": crate::mcp::tool_list()}));
    let tools: Vec<Value> = fixed_tools(&defs)
        .into_iter()
        .map(|t| json!({"name": t.name, "description": t.description, "parameters": t.schema}))
        .collect();
    serde_json::to_string_pretty(&json!({"system": system(), "tools": tools})).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_tools() -> Vec<ToolDef> {
        super::super::parse_tools(&json!({"tools": crate::mcp::tool_list()}))
    }

    #[test]
    fn the_recipes_name_real_operations() {
        for name in [
            "unsharp_mask",
            "border",
            "crop",
            "line_drawing",
            "styles_ai",
            "lens_blur",
            "remove_object",
            "redact",
            "white_balance",
        ] {
            assert!(RECIPES.contains(name), "{name} not on the card");
            assert!(
                crate::engine::catalog::all().any(|o| o.name == name),
                "{name} is not an operation"
            );
        }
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
        let s = system();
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
        assert!(!s.contains("not set up") && s.contains("shape: words"));
    }

    /// AS-146: the short prompt says how a thing is added or changed
    /// (select where, then generate), and what stays an ordinary edit.
    #[test]
    fn adding_a_thing_is_generated() {
        let s = system();
        assert!(s.contains("then generate {prompt"));
        assert!(s.contains("never apply an effect instead"));
        assert!(s.contains("apply replace_sky") && s.contains("layer {action: add_text}"));
        assert!(s.contains("When generate refuses, say what it said."));
    }

    /// AS-129: both prompts say a polite request for a change is a request.
    #[test]
    fn a_polite_request_is_a_request() {
        assert!(system().contains("A polite request for a change"));
        let full = super::super::system_prompt(false, Eyes::default());
        assert!(full.contains("is a request: make the change"), "{full}");
    }

    /// AS-127: the short prompt's tools do not depend on what is installed:
    /// the finding tools and `generate` are there (they refuse when their
    /// model is not), so its reading fits every computer.
    #[test]
    fn the_short_prompt_is_the_same_on_every_computer() {
        let defs = super::super::parse_tools(&json!({"tools": crate::mcp::tool_list()}));
        let names: Vec<String> = fixed_tools(&defs).into_iter().map(|t| t.name).collect();
        for n in [
            "find",
            "describe",
            "read_text",
            "generate",
            "select",
            "help",
        ] {
            assert!(names.contains(&n.to_string()), "{n} in {names:?}");
        }
        assert_eq!(dump(), dump());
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
        /// AS-132: the pictures the request came with.
        glances: usize,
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
            self.glances = turns
                .iter()
                .filter(|t| matches!(t, super::super::provider::Turn::UserImage { .. }))
                .count();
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

    /// A model tuned on the short prompt, as the built-in ones are.
    struct Tuned(Seen);

    impl super::super::provider::Provider for Tuned {
        fn chat(
            &mut self,
            turns: &[super::super::provider::Turn],
            tools: &[ToolDef],
        ) -> Result<super::super::provider::Reply, String> {
            self.0.chat(turns, tools)
        }
        fn describe(&self) -> String {
            "tuned".into()
        }
        fn short_prompt(&self) -> bool {
            true
        }
    }

    /// AS-141: with nothing set, a request to a model tuned on the short
    /// prompt is what the model was tuned on: the short prompt, its tools
    /// and the view of the picture, exactly as a run with the setting.
    #[test]
    fn a_tuned_model_gets_what_it_was_tuned_on_without_a_setting() {
        set(true);
        let asked = sent();
        set(false);
        let mut session = crate::engine::Session::default();
        session.add(crate::engine::Document::new(
            crate::core::Image::new(8, 8, [1, 2, 3]),
            None,
        ));
        let mut mcp = |body: &str| crate::mcp::handle(&mut session, body);
        let mut model = Tuned(Seen {
            system: String::new(),
            tools: vec![],
            glances: 0,
        });
        let _ = super::super::run(
            &mut model,
            &mut Vec::new(),
            "hello",
            &mut mcp,
            &mut |_| {},
            &std::sync::atomic::AtomicBool::new(false),
        );
        let tuned = model.0;
        assert_eq!(tuned.system, system());
        assert_eq!(tuned.system, asked.system);
        assert_eq!(tuned.glances, 1);
        let names = |s: &Seen| s.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&tuned), names(&asked));
        let schemas = |s: &Seen| s.tools.iter().map(|t| t.schema.clone()).collect::<Vec<_>>();
        assert_eq!(schemas(&tuned), schemas(&asked));
        // What every computer sends is what `--assistant-prompt` prints,
        // which the model is trained with (AS-127).
        let d: Value = serde_json::from_str(&dump()).unwrap();
        assert_eq!(d["system"], json!(tuned.system));
        let printed: Vec<&str> = d["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(printed, names(&tuned));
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
            glances: 0,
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

    /// AS-132: with the short prompt (the built-in model) the request comes
    /// with a view of the picture; with the full prompt it does not.
    #[test]
    fn the_built_in_model_sees_the_picture_with_the_request() {
        set(true);
        let short = sent();
        set(false);
        let full = sent();
        assert_eq!(short.glances, 1);
        assert_eq!(full.glances, 0);
        assert!(short.system.contains("small view of the picture"));
        assert!(
            short
                .system
                .contains("a request for advice is still answered in words")
        );
        // AS-133: both prompts say what the measured line is for.
        assert!(
            short
                .system
                .contains("A request to change something is done as asked, whatever the line says")
        );
        assert!(
            super::super::system_prompt(false, Eyes::default())
                .contains("[The editor looked at the picture: ...]")
        );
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
        // AS-127: every tool the full run has, and only those that need a
        // model besides (always listed in the short prompt).
        let names = |s: &Seen| s.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        let (short, full) = (names(&short), names(&full));
        assert!(
            full.iter().all(|n| short.contains(n)),
            "{full:?} in {short:?}"
        );
        let extra: Vec<&String> = short.iter().filter(|n| !full.contains(n)).collect();
        assert!(
            extra
                .iter()
                .all(|n| ["find", "describe", "read_text", "generate"].contains(&n.as_str())),
            "{extra:?}"
        );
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
