//! AS-120: a local model's answer held to the tools' contract (AS-108).
//!
//! llama-server takes a grammar with a request to `/completion`. The one
//! made here is for the answer of a model whose chat template writes a tool
//! call as
//!
//! ```text
//! <tool_call>
//! <function=NAME>
//! <parameter=ARG>
//! VALUE
//! </parameter>
//! </function>
//! </tool_call>
//! ```
//!
//! and starts at `<tool_call>` (a lazy grammar), so plain text stays free.
//! [`build`] writes it from the tools' schemas; [`parse`] reads the answer
//! back into text and calls.

use super::provider::ToolCall;
use serde_json::{Map, Value, json};

/// What starts a tool call, and where the grammar takes over.
pub const TRIGGER: &str = "<tool_call>";

/// The part of a grammar every tool shares: JSON for an object or a list.
const JSON: &str = r#"
json-value ::= json-object | json-array | json-string | json-number | "true" | "false" | "null"
json-object ::= "{" ws (json-pair ("," ws json-pair)*)? "}"
json-pair ::= json-string ws ":" ws json-value ws
json-array ::= "[" ws (json-value ws ("," ws json-value ws)*)? "]"
json-string ::= "\"" ([^"\\\x7F\x00-\x1F] | "\\" (["\\bfnrt] | "u" [0-9a-fA-F]{4}))* "\""
json-number ::= "-"? ([0-9] | [1-9] [0-9]{0,15}) ("." [0-9]+)? ([eE] [-+]? [0-9]+)?
ws ::= | " " | "\n" [ \t]{0,20}
text ::= [^<]+
"#;

/// A rule name for `s`: lower case letters, digits and dashes.
fn name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

/// A grammar literal.
fn literal(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What a value of the schema `p` looks like, as a grammar's right side.
fn value(p: &Value) -> String {
    if let Some(choices) = p["enum"].as_array().filter(|e| !e.is_empty()) {
        return choices
            .iter()
            .map(|c| literal(&c.as_str().map_or_else(|| c.to_string(), String::from)))
            .collect::<Vec<_>>()
            .join(" | ");
    }
    match p["type"].as_str() {
        Some("integer") => r#""-"? [0-9]+"#.into(),
        Some("number") => r#""-"? [0-9]+ ("." [0-9]+)?"#.into(),
        // The template writes a yes or no as Python does.
        Some("boolean") => r#""True" | "False" | "true" | "false""#.into(),
        Some("object") => "json-object".into(),
        Some("array") => "json-array".into(),
        _ => "text".into(),
    }
}

/// The grammar for the answers of a model with these tools (by name, from
/// the editor's own contract, [`crate::mcp::tool_list`]): one or more tool
/// calls, each naming one tool and the arguments it takes. `None` when no
/// tool is known.
pub fn build(names: &[&str]) -> Option<String> {
    let all = crate::mcp::tool_list();
    let mut tools = Vec::new();
    for t in &all {
        let n = t["name"].as_str()?;
        if names.contains(&n) {
            let needed: Vec<String> = t["inputSchema"]["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r.as_str().map(String::from))
                .collect();
            tools.push((
                n.to_string(),
                t["inputSchema"]["properties"].as_object()?.clone(),
                needed,
            ));
        }
    }
    if tools.is_empty() {
        return None;
    }
    let mut rules = String::new();
    let mut calls = Vec::new();
    for (tool, props, needed) in &tools {
        let t = name(tool);
        let mut params = Vec::new();
        let mut must = Vec::new();
        for (arg, p) in props {
            let v = format!("v-{t}-{}", name(arg));
            let a = format!("a-{t}-{}", name(arg));
            rules.push_str(&format!("{v} ::= {}\n", value(p)));
            rules.push_str(&format!(
                "{a} ::= {} {v} {}\n",
                literal(&format!("<parameter={arg}>\n")),
                literal("\n</parameter>\n")
            ));
            if needed.contains(arg) {
                must.push((arg.clone(), a));
            } else {
                params.push(a);
            }
        }
        rules.push_str(&format!("t-{t} ::= {}\n", literal(&format!("{tool}>\n"))));
        // The needed arguments, each once, in the order the tuned models
        // write them (by name); the others, any number of times, between.
        let between = if params.is_empty() {
            String::new()
        } else {
            format!(" ({})*", params.join(" | "))
        };
        must.sort();
        let mut args = between.clone();
        for (_, a) in &must {
            args.push_str(&format!(" {a}{between}"));
        }
        rules.push_str(&format!("c-{t} ::= t-{t}{args}\n"));
        calls.push(format!("c-{t}"));
    }
    Some(format!(
        "root ::= call (\"\\n\" call)*\ncall ::= {} ({}) {}\n{rules}{JSON}",
        literal("<tool_call>\n<function="),
        calls.join(" | "),
        literal("</function>\n</tool_call>"),
    ))
}

/// A value written as text, as the kind the tool's schema gives it.
fn typed(text: &str, p: Option<&Value>) -> Value {
    let kind = p.and_then(|p| p["type"].as_str());
    match kind {
        Some("integer") => text
            .trim()
            .parse::<i64>()
            .map_or_else(|_| json!(text), |n| json!(n)),
        Some("number") => text
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|f| serde_json::Number::from_f64(f).map(Value::Number))
            .unwrap_or_else(|| json!(text)),
        Some("boolean") => match text.trim() {
            "True" | "true" => json!(true),
            "False" | "false" => json!(false),
            _ => json!(text),
        },
        Some("object" | "array") => {
            serde_json::from_str(text.trim()).unwrap_or_else(|_| json!(text))
        }
        _ => json!(text),
    }
}

/// What the model said: the words before its first tool call, and the calls
/// in it (a call that does not read is left out, its words kept).
pub fn parse(answer: &str) -> (String, Vec<ToolCall>) {
    let Some(first) = answer.find(TRIGGER) else {
        return (answer.trim().to_string(), Vec::new());
    };
    let text = answer[..first].trim().to_string();
    let mut calls = Vec::new();
    for block in answer[first..].split(TRIGGER).skip(1) {
        let Some(rest) = block.trim_start().strip_prefix("<function=") else {
            continue;
        };
        let Some((tool, mut rest)) = rest.split_once('>') else {
            continue;
        };
        let schemas = crate::mcp::argument_schemas(tool.trim());
        let mut args = Map::new();
        while let Some(i) = rest.find("<parameter=") {
            let after = &rest[i + "<parameter=".len()..];
            let Some((arg, body)) = after.split_once('>') else {
                break;
            };
            let (raw, next) = body.split_once("</parameter>").unwrap_or((body, ""));
            // The template puts a line break either side of the value.
            let v = raw.strip_prefix('\n').unwrap_or(raw);
            let v = v.strip_suffix('\n').unwrap_or(v);
            let arg = arg.trim();
            // The first of an argument given twice.
            if !args.contains_key(arg) {
                args.insert(
                    arg.to_string(),
                    typed(v, schemas.as_ref().and_then(|s| s.get(arg))),
                );
            }
            rest = next;
        }
        calls.push(ToolCall {
            id: format!("call_{}", calls.len()),
            name: tool.trim().to_string(),
            arguments: Value::Object(args),
        });
    }
    (text, calls)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grammar() -> String {
        build(&["apply", "macro", "select", "undo"]).unwrap()
    }

    /// AS-120: the grammar names only the tools it was made for, each with
    /// its own arguments, and a closed list of values is a list.
    #[test]
    fn the_grammar_is_made_from_the_contract() {
        let g = grammar();
        assert!(g.starts_with("root ::= call"));
        assert!(g.contains(r#""macro>\n""#) && g.contains(r#""undo>\n""#));
        assert!(!g.contains(r#""layer>\n""#), "a tool it was not made for");
        assert!(g.contains(r#""<parameter=long_side>\n""#));
        assert!(
            !g.contains(r#""<parameter=max_width>\n""#),
            "no argument macro lacks"
        );
        // fit_for: its targets and nothing else.
        let fit = g
            .lines()
            .find(|l| l.starts_with("v-macro-fit-for ::="))
            .unwrap();
        assert!(
            fit.contains(r#""product_photo""#) && !fit.contains("aspect_ratio"),
            "{fit}"
        );
        assert!(g.contains("v-macro-long-side ::= \"-\"? [0-9]+"));
        assert!(g.contains(r#"v-macro-white-background ::= "True" | "False""#));
        assert!(g.contains("v-apply-parameters ::= json-object"));
        // apply's operation: the catalog's names.
        let op = g
            .lines()
            .find(|l| l.starts_with("v-apply-operation ::="))
            .unwrap();
        assert!(
            op.contains(r#""black_and_white""#) && !op.contains(r#""grayscale""#),
            "{op}"
        );
        assert_eq!(build(&["nothing"]), None);
        // What a tool needs is in every call to it, once, in the order by name.
        let folder = build(&["convert_folder"]).unwrap();
        let c = folder
            .lines()
            .find(|l| l.starts_with("c-convert-folder ::="))
            .unwrap();
        assert_eq!(c.matches("a-convert-folder-from").count(), 1, "{c}");
        assert_eq!(c.matches("a-convert-folder-to").count(), 1, "{c}");
        let from_at = c.find("a-convert-folder-from").unwrap();
        let to_at = c.find("a-convert-folder-to").unwrap();
        assert!(from_at < to_at, "{c}");
        assert!(
            c.contains("a-convert-folder-format"),
            "an optional one is allowed: {c}"
        );
        // macro needs its action.
        let m = g.lines().find(|l| l.starts_with("c-macro ::=")).unwrap();
        assert_eq!(m.matches("a-macro-action").count(), 1, "{m}");
    }

    /// Every rule it uses is defined, and its names are plain.
    #[test]
    fn every_rule_it_uses_is_defined() {
        let g = grammar();
        let defined: std::collections::HashSet<&str> = g
            .lines()
            .filter_map(|l| l.split_once(" ::= ").map(|(n, _)| n))
            .collect();
        for l in g.lines() {
            let Some((n, rhs)) = l.split_once(" ::= ") else {
                continue;
            };
            assert!(
                n.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{n}"
            );
            // Words outside quotes and brackets are rule names.
            let mut plain = String::new();
            let (mut quoted, mut bracket, mut esc) = (false, false, false);
            for c in rhs.chars() {
                match (quoted, bracket, esc, c) {
                    (_, _, true, _) => esc = false,
                    (true, _, false, '\\') | (false, true, false, '\\') => esc = true,
                    (_, false, false, '"') => quoted = !quoted,
                    (false, false, false, '[') => bracket = true,
                    (false, true, false, ']') => bracket = false,
                    (false, false, false, c) => plain.push(c),
                    _ => {}
                }
            }
            for w in plain.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
                if w.chars().any(|c| c.is_ascii_alphabetic()) {
                    assert!(defined.contains(w), "{n} uses {w}, which is not defined");
                }
            }
        }
    }

    /// AS-120: the answer is read back into words and calls, with each
    /// value the kind the schema gives, the first of a repeated argument,
    /// and a line break either side of a value dropped.
    #[test]
    fn an_answer_is_read_back_into_calls() {
        let answer = "Making copies.\n\n<tool_call>\n<function=macro>\n<parameter=action>\nbatch\n</parameter>\n\
            <parameter=long_side>\n800\n</parameter>\n<parameter=long_side>\n900\n</parameter>\n\
            <parameter=white_background>\nTrue\n</parameter>\n<parameter=from>\n/tmp/a b/in\n</parameter>\n\
            </function>\n</tool_call>\n<tool_call>\n<function=undo>\n</function>\n</tool_call>";
        let (text, calls) = parse(answer);
        assert_eq!(text, "Making copies.");
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "macro");
        assert_eq!(
            calls[0].arguments,
            json!({"action": "batch", "long_side": 800, "white_background": true, "from": "/tmp/a b/in"})
        );
        assert_eq!(
            (calls[1].name.as_str(), calls[1].arguments.clone()),
            ("undo", json!({}))
        );
        assert_ne!(calls[0].id, calls[1].id);
        // No call: the words.
        assert_eq!(parse("  Done.  "), ("Done.".to_string(), Vec::new()));
        // JSON for an object, text kept as written.
        let (_, c) = parse(
            "<tool_call>\n<function=apply>\n<parameter=operation>\nlight\n</parameter>\n<parameter=parameters>\n{\"exposure\": 0.4}\n</parameter>\n</function>\n</tool_call>",
        );
        assert_eq!(
            c[0].arguments,
            json!({"operation": "light", "parameters": {"exposure": 0.4}})
        );
    }
}
