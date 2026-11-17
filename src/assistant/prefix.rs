//! AS-109: the built-in model's reading of the fixed part of the prompt
//! (the system prompt and the tools), kept on disk so that a start does not
//! read it again. llama-server saves and loads it as a slot.

use super::provider::{ToolDef, Turn, openai_messages, openai_tools};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The ending of a saved reading's file.
const ENDING: &str = ".bin";

/// Where readings are kept: `prompt-cache/` in the data folder.
pub fn dir() -> Option<PathBuf> {
    super::local::data_dir().map(|d| d.join("prompt-cache"))
}

/// A request to the server: a path, and a body to POST (none: GET).
pub type Call<'a> = dyn FnMut(&str, Option<&Value>) -> Result<Value, String> + 'a;

/// What [`prepare`] did.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// No system prompt: nothing fixed to keep.
    Skipped,
    /// A saved reading was loaded.
    Loaded,
    /// The fixed part was read and saved.
    Saved,
    /// Something did not work; the request goes on as before.
    Failed(String),
}

/// The longest common start of two texts, ending on a character boundary.
pub fn common_start<'a>(a: &'a str, b: &str) -> &'a str {
    let n = a
        .char_indices()
        .zip(b.chars())
        .take_while(|((_, x), y)| x == y)
        .last()
        .map_or(0, |((i, c), _)| i + c.len_utf8());
    &a[..n]
}

/// The name of the saved reading of `prefix` by `model` with this server.
pub fn file_name(model: &str, server: &str, prefix: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for part in [model, server, prefix] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    let hex: String = h.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{hex}{ENDING}")
}

/// A server reply that is not an error.
fn ok(r: Result<Value, String>) -> Result<Value, String> {
    let v = r?;
    match v.get("error") {
        Some(e) => Err(e
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(|| e.to_string(), String::from)),
        None => Ok(v),
    }
}

/// The fixed part of the prompt as the server's chat template writes it:
/// the system prompt and the tools, up to where a person's words begin
/// (found as what two requests with different words have in common).
pub fn fixed_part(call: &mut Call, system: &str, tools: &[ToolDef]) -> Result<String, String> {
    let mut render = |words: &str| -> Result<String, String> {
        let turns = [Turn::System(system.into()), Turn::User(words.into())];
        let mut body = json!({"messages": openai_messages(&turns)});
        // As the chat request has them: no tools, no list.
        if !tools.is_empty() {
            body["tools"] = Value::Array(openai_tools(tools));
        }
        ok(call("/apply-template", Some(&body)))?["prompt"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| "the server wrote no prompt".to_string())
    };
    let (a, b) = (render("X")?, render("Y")?);
    let fixed = common_start(&a, &b);
    if fixed.is_empty() || fixed.len() == a.len() {
        return Err("the prompt has no fixed part".into());
    }
    Ok(fixed.to_string())
}

/// Makes the server hold its reading of the fixed part of `turns` (with
/// `tools`): loaded from `dir` when saved before, else read and saved there,
/// removing any other reading.
pub fn prepare(
    call: &mut Call,
    dir: &Path,
    model: &str,
    turns: &[Turn],
    tools: &[ToolDef],
) -> Outcome {
    let Some(Turn::System(system)) = turns.first() else {
        return Outcome::Skipped;
    };
    match prepare_system(call, dir, model, system, tools) {
        Ok(o) => o,
        Err(e) => Outcome::Failed(e),
    }
}

fn prepare_system(
    call: &mut Call,
    dir: &Path,
    model: &str,
    system: &str,
    tools: &[ToolDef],
) -> Result<Outcome, String> {
    let fixed = fixed_part(call, system, tools)?;
    let props = ok(call("/props", None))?;
    let server = format!(
        "{} ctx {}",
        props["build_info"].as_str().unwrap_or("?"),
        props["default_generation_settings"]["n_ctx"]
    );
    let name = file_name(model, &server, &fixed);
    let path = dir.join(&name);
    if path.exists() {
        if ok(call(
            "/slots/0?action=restore",
            Some(&json!({"filename": name})),
        ))
        .is_ok()
        {
            return Ok(Outcome::Loaded);
        }
        // Made by another build, or cut short: read it again.
        let _ = std::fs::remove_file(&path);
    }
    ok(call(
        "/completion",
        Some(&json!({"prompt": fixed, "n_predict": 0, "cache_prompt": true})),
    ))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    ok(call(
        "/slots/0?action=save",
        Some(&json!({"filename": name})),
    ))?;
    remove_all(dir, Some(&name));
    Ok(Outcome::Saved)
}

/// Removes the saved readings in `dir` but `keep`; the bytes freed.
pub fn remove_all(dir: &Path, keep: Option<&str>) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut freed = 0;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(ENDING) && Some(name.as_str()) != keep {
            let size = e.metadata().map_or(0, |m| m.len());
            if std::fs::remove_file(e.path()).is_ok() {
                freed += size;
            }
        }
    }
    freed
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATE_HEAD: &str =
        "<|im_start|>system\nBe brief.\n# Tools\n{apply}<|im_end|>\n<|im_start|>user\n";

    /// A stand-in for llama-server: the calls it was sent, and replies to
    /// them (a restore that fails when `restore_fails`).
    struct Fake {
        calls: Vec<(String, Option<Value>)>,
        restore_fails: bool,
    }

    impl Fake {
        fn new() -> Self {
            Fake {
                calls: vec![],
                restore_fails: false,
            }
        }
        fn paths(&self) -> Vec<&str> {
            self.calls.iter().map(|(p, _)| p.as_str()).collect()
        }
        fn answer(&mut self, path: &str, body: Option<&Value>) -> Result<Value, String> {
            self.calls.push((path.into(), body.cloned()));
            Ok(match path {
                "/apply-template" => {
                    let words = body.unwrap()["messages"][1]["content"]
                        .as_str()
                        .unwrap()
                        .to_string();
                    json!({"prompt": format!("{TEMPLATE_HEAD}{words}<|im_end|>\n<|im_start|>assistant\n")})
                }
                "/props" => {
                    json!({"build_info": "b11515", "default_generation_settings": {"n_ctx": 16384}})
                }
                "/slots/0?action=restore" if self.restore_fails => {
                    json!({"error": {"message": "file is not a slot"}})
                }
                _ => json!({}),
            })
        }
    }

    fn turns() -> Vec<Turn> {
        vec![
            Turn::System("Be brief.".into()),
            Turn::User("make it warmer".into()),
        ]
    }

    fn tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "apply".into(),
            description: "Applies an operation.".into(),
            schema: json!({}),
        }]
    }

    fn run(fake: &mut Fake, dir: &Path) -> Outcome {
        prepare(
            &mut |p, b| fake.answer(p, b),
            dir,
            "model.gguf",
            &turns(),
            &tools(),
        )
    }

    #[test]
    fn the_fixed_part_holds_no_words_of_the_request() {
        let mut fake = Fake::new();
        let fixed = fixed_part(&mut |p, b| fake.answer(p, b), "Be brief.", &tools()).unwrap();
        assert_eq!(fixed, TEMPLATE_HEAD);
        // The tools are rendered as the chat request sends them.
        assert_eq!(
            fake.calls[0].1.as_ref().unwrap()["tools"][0]["function"]["name"],
            "apply"
        );
        assert_eq!(common_start("añb", "añc"), "añ");
        assert_eq!(common_start("ñ", "n"), "");
    }

    #[test]
    fn a_new_prefix_is_read_saved_and_the_old_removed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("0123.bin"), b"old").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"kept").unwrap();
        let mut fake = Fake::new();
        assert_eq!(run(&mut fake, dir.path()), Outcome::Saved);
        assert_eq!(
            fake.paths(),
            [
                "/apply-template",
                "/apply-template",
                "/props",
                "/completion",
                "/slots/0?action=save"
            ]
        );
        let read = fake.calls[3].1.as_ref().unwrap();
        assert_eq!(read["prompt"], TEMPLATE_HEAD);
        assert_eq!(read["n_predict"], 0);
        let saved = fake.calls[4].1.as_ref().unwrap()["filename"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            saved,
            file_name("model.gguf", "b11515 ctx 16384", TEMPLATE_HEAD)
        );
        assert!(!dir.path().join("0123.bin").exists());
        assert!(dir.path().join("notes.txt").exists());
    }

    #[test]
    fn a_saved_prefix_is_loaded_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let name = file_name("model.gguf", "b11515 ctx 16384", TEMPLATE_HEAD);
        std::fs::write(dir.path().join(&name), b"reading").unwrap();
        let mut fake = Fake::new();
        assert_eq!(run(&mut fake, dir.path()), Outcome::Loaded);
        assert_eq!(fake.paths().last(), Some(&"/slots/0?action=restore"));
        assert!(!fake.paths().contains(&"/completion"));
        // Another model, server or prompt is another reading.
        assert_ne!(
            name,
            file_name("other.gguf", "b11515 ctx 16384", TEMPLATE_HEAD)
        );
        assert_ne!(
            name,
            file_name("model.gguf", "b11600 ctx 16384", TEMPLATE_HEAD)
        );
        assert_ne!(
            name,
            file_name("model.gguf", "b11515 ctx 16384", "Be long.")
        );
    }

    #[test]
    fn a_prefix_that_will_not_load_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let name = file_name("model.gguf", "b11515 ctx 16384", TEMPLATE_HEAD);
        std::fs::write(dir.path().join(&name), b"cut short").unwrap();
        let mut fake = Fake::new();
        fake.restore_fails = true;
        assert_eq!(run(&mut fake, dir.path()), Outcome::Saved);
        assert!(fake.paths().contains(&"/completion"));
        assert_eq!(fake.paths().last(), Some(&"/slots/0?action=save"));
    }

    #[test]
    fn nothing_fixed_or_a_refusing_server_leaves_the_request_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut calls = 0;
        let only_user = [Turn::User("hi".into())];
        let o = prepare(
            &mut |_, _| {
                calls += 1;
                Ok(json!({}))
            },
            dir.path(),
            "m",
            &only_user,
            &[],
        );
        assert_eq!((o, calls), (Outcome::Skipped, 0));
        let o = prepare(
            &mut |_, _| Ok(json!({"error": {"message": "not supported"}})),
            dir.path(),
            "m",
            &turns(),
            &tools(),
        );
        assert_eq!(o, Outcome::Failed("not supported".into()));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// Against a real llama-server (`PIXTORIUM_PREFIX_SERVER` its root, as http and the port on 127.0.0.1,
    /// started with `--slot-save-path` = `PIXTORIUM_PREFIX_DIR`): the reading
    /// is saved, then loaded, and a request after it reads only its words.
    #[test]
    #[ignore]
    fn a_real_server_keeps_the_reading() {
        let root = std::env::var("PIXTORIUM_PREFIX_SERVER").unwrap();
        let dir = PathBuf::from(std::env::var("PIXTORIUM_PREFIX_DIR").unwrap());
        // The prompt as `pixtorium --assistant-prompt` prints it.
        let prompt: Value = serde_json::from_str(
            &std::fs::read_to_string(std::env::var("PIXTORIUM_PREFIX_PROMPT").unwrap()).unwrap(),
        )
        .unwrap();
        let system = prompt["system"].as_str().unwrap().to_string();
        let tools: Vec<ToolDef> = prompt["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let f = t.get("function").unwrap_or(t);
                ToolDef {
                    name: f["name"].as_str().unwrap().into(),
                    description: f["description"].as_str().unwrap_or("").into(),
                    schema: f["parameters"].clone(),
                }
            })
            .collect();
        let turns = vec![Turn::System(system), Turn::User("make it warmer".into())];
        let mut call = |p: &str, b: Option<&Value>| {
            super::super::provider::call_json_within(&format!("{root}{p}"), &[], b, 600)
        };
        remove_all(&dir, None);
        assert_eq!(
            prepare(&mut call, &dir, "m", &turns, &tools),
            Outcome::Saved
        );
        assert_eq!(
            prepare(&mut call, &dir, "m", &turns, &tools),
            Outcome::Loaded
        );
        let body = json!({"messages": openai_messages(&turns), "tools": openai_tools(&tools), "max_tokens": 8});
        let r = call("/v1/chat/completions", Some(&body)).unwrap();
        let (read, cached) = (&r["timings"]["prompt_n"], &r["timings"]["cache_n"]);
        eprintln!("read {read}, from the reading {cached}");
        assert!(read.as_u64().unwrap() < 100, "{r}");
    }
}
