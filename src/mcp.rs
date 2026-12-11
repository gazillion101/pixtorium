//! A Model Context Protocol server over stdio: every editing command as a
//! tool, so an agent (Claude Code, Claude Desktop, ...) can edit images
//! from a prompt. Messages are newline-delimited JSON-RPC 2.0.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::core::{Image, Rect};
use crate::engine::workspace::{self, Workspace};
use crate::engine::{self, Combine, Session, catalog};
use crate::formats::{self, Format};

const PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Pixtorium is an image editor. Open an image (open_image), \
look at it (view_image, image_info), optionally select an area (select), apply operations \
(apply; list_operations shows them with their parameters), check the result with view_image, \
undo what you don't like, and save (save_image). Operations apply to the selection, with soft \
edges if it was feathered, or to the whole image when nothing is selected. To change one area (the \
sky, the background), select it with feather about 2% of the picture's width so no line shows \
where the edit stops. Coordinates are \
pixels from the top-left corner of the full-size image, not of the preview. \
To find something in the picture: view_image {ruler: true} draws labeled lines and names every \
cell (A1 top left); then select {shape: object, cells: [\"F2\", \"F3\"]} with the cells the thing \
covers (or box: [x, y, width, height], or points on it); the result shows the selection, so \
check it before acting. Remove it with apply remove_object {expand: 18} and look at the result; \
if parts, smears or a seam remain, remove it once more with expand 25, then stop and say what you see; \
a selection covering far more than one thing means the cells were off. Add or replace content \
with your own picture model: generate_material gives the area and the mask, generate_place \
puts the result back as a masked layer. Every call's structuredContent says which History \
steps it made and how much is selected. \
Operations that combine images (layer, calculate, stitch, combine_channels) take the ids of \
other open images as parameters.";

/// The stdio server: a headless [`Session`] of documents.
pub struct Server {
    session: Session,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Self {
        Server {
            session: Session::default(),
        }
    }

    /// Serves until stdin closes.
    pub fn run_stdio(&mut self) -> io::Result<()> {
        self.serve(io::stdin().lock(), io::stdout().lock())
    }

    /// Serves newline-delimited messages from `input` until it ends. A
    /// line that is not UTF-8 gets a parse error; the server keeps serving.
    pub fn serve(&mut self, mut input: impl BufRead, mut out: impl Write) -> io::Result<()> {
        let mut buf = Vec::new();
        while let Some(line) = read_message(&mut input, &mut buf)? {
            let reply = match line {
                Ok(line) if line.trim().is_empty() => continue,
                Ok(line) => self.handle_line(line),
                Err(()) => Some(not_utf8()),
            };
            if let Some(reply) = reply {
                writeln!(out, "{reply}")?;
                out.flush()?;
            }
        }
        Ok(())
    }

    /// Handles one JSON-RPC message; returns the reply, if any.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        handle(&mut self.session, line)
    }
}

/// Reads the next newline-delimited message into `buf`: `None` at the end
/// of the input, `Some(Err(()))` for a line that is not UTF-8.
pub fn read_message<'a>(
    input: &mut impl BufRead,
    buf: &'a mut Vec<u8>,
) -> io::Result<Option<Result<&'a str, ()>>> {
    buf.clear();
    if input.read_until(b'\n', buf)? == 0 {
        return Ok(None);
    }
    while matches!(buf.last(), Some(b'\n' | b'\r')) {
        buf.pop();
    }
    Ok(Some(std::str::from_utf8(buf).map_err(|_| ())))
}

/// The answer to a line that is not UTF-8.
pub fn not_utf8() -> String {
    error(
        Value::Null,
        -32700,
        "parse error: the message is not valid UTF-8",
    )
    .to_string()
}

/// Handles one JSON-RPC message against `ws`; returns the reply, if any
/// (notifications get none).
pub fn handle(ws: &mut dyn Workspace, line: &str) -> Option<String> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(error(Value::Null, -32700, &format!("parse error: {e}")).to_string());
        }
    };
    // JSON-RPC: a message is an object (a batch or a bare value is not one).
    if !msg.is_object() {
        return Some(
            error(
                Value::Null,
                -32600,
                "invalid request: expected a JSON object",
            )
            .to_string(),
        );
    }
    if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        return Some(error(id, -32600, "invalid request: jsonrpc must be \"2.0\"").to_string());
    }
    let id = msg.get("id").cloned()?;
    // An id is a string or a whole number this side can give back exactly.
    if !(id.is_string() || id.is_i64() || id.is_u64() || id.is_null()) {
        return Some(
            error(
                Value::Null,
                -32600,
                "invalid request: id must be a string or a whole number",
            )
            .to_string(),
        );
    }
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => Ok(call(ws, &params)),
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}).to_string(),
        Err((code, m)) => error(id, code, &m).to_string(),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("");
    let version = PROTOCOLS
        .iter()
        .find(|v| **v == asked)
        .copied()
        .unwrap_or(PROTOCOLS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "pixtorium", "version": env!("CARGO_PKG_VERSION")},
        "instructions": INSTRUCTIONS,
    })
}

fn call(ws: &mut dyn Workspace, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let empty = Map::new();
    let args = params
        .get("arguments")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    // AS-78: an argument the tool does not take refuses the call, before
    // anything is done.
    let checked = match check_args(name, args) {
        Ok(c) => c,
        Err(r) => {
            return json!({"content": [text(&r.text)], "isError": true,
                          "structuredContent": {"refused": r.data}});
        }
    };
    let args = checked.as_ref().unwrap_or(args);
    // The History and the selection before, so the result can say which
    // steps the call made and where (docs/requirements/assistant.md, AS-6,
    // AS-20); `structuredContent` is the MCP field for such data.
    let doc_id = args.get("image").and_then(Value::as_str);
    let before = ws.doc(doc_id).ok().map(|(id, d)| {
        let region = d.selection().and_then(|m| catalog::mask_bounds(&m));
        (id, d.history(), region)
    });
    match tool(ws, name, args) {
        Ok(content) => {
            // AS-108: a call that goes through ends the count of its refusals.
            REFUSED.with(|m| m.borrow_mut().retain(|(t, _), _| t != name));
            let mut r = json!({"content": content, "isError": false});
            if let Some((id, history, region)) = before {
                let (after, selected) = ws
                    .doc(Some(&id))
                    .map(|(_, d)| (d.history(), d.selection().map(|m| coverage(&m))))
                    .unwrap_or_default();
                let steps = steps_made(&history, &after);
                // AS-53: "Applied …" for a call that made no History step
                // would let a caller report a change that did not happen.
                if steps.is_empty()
                    && let Some(t) = r["content"][0]["text"].as_str()
                    && t.starts_with("Applied ")
                {
                    let said = t.split(" Use view_image").next().unwrap_or(t);
                    r["content"][0]["text"] = json!(format!(
                        "{said} It changed nothing: the picture is the same as before (the effect was too weak, or there was nothing for it to act on). Try other settings, or tell the person so."
                    ));
                }
                let mut data = json!({"steps": steps});
                if let Some(rg) = region {
                    data["region"] = json!({"x": rg.x, "y": rg.y, "width": rg.w, "height": rg.h});
                }
                // How much of the picture is selected now, in percent.
                data["selected"] = json!(selected.unwrap_or(100.0));
                r["structuredContent"] = data;
            }
            r
        }
        Err(e) => json!({"content": [text(&e)], "isError": true}),
    }
}

/// AS-108: a tool's arguments and their schemas (its full contract, as
/// `tools/list` gives it), for a client that reads a model's calls.
pub fn argument_schemas(tool: &str) -> Option<Map<String, Value>> {
    tools()
        .into_iter()
        .find(|t| t["name"] == tool)
        .and_then(|t| t["inputSchema"]["properties"].as_object().cloned())
}

/// AS-78, AS-108: a call refused for its arguments: the words, and the
/// same as data (`argument`, `given`, `allowed`, `instead`).
struct Refusal {
    text: String,
    data: Value,
}

impl From<Refusal> for String {
    fn from(r: Refusal) -> String {
        r.text
    }
}

thread_local! {
    /// AS-108: the values of each (tool, argument) refused in this thread of
    /// calls (an assistant run, an MCP connection) since that tool last
    /// went through.
    static REFUSED: std::cell::RefCell<std::collections::HashMap<(String, String), Vec<String>>> =
        Default::default();
}

/// AS-78, AS-108: the arguments of a call to `name` checked against the
/// tool's contract before it runs: a name it does not have, a value of the
/// wrong kind, outside its choices or its range refuses the call, saying
/// so, what it takes and, for a known mistake, what to do instead; a second
/// refusal of one argument says to stop guessing. null is left to the tool
/// (it refuses it in its own words). The arguments come back changed
/// (`Some`) when a whole number was written as 800.0 (as 800). A tool that
/// lists nothing is not checked.
fn check_args(
    name: &str,
    args: &Map<String, Value>,
) -> Result<Option<Map<String, Value>>, Refusal> {
    let all = tools();
    let def = all.iter().find(|t| t["name"] == name);
    let Some(props) = def.and_then(|t| t["inputSchema"]["properties"].as_object()) else {
        return Ok(None);
    };
    let takes = || {
        props
            .iter()
            .map(|(k, p)| format!("{k} ({})", kind_of(p)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let refuse = |arg: &str,
                  given: &Value,
                  what: String,
                  allowed: Value,
                  instead: Option<String>| {
        let shown = match given {
            Value::String(t) => t.clone(),
            other => other.to_string(),
        };
        let twice = REFUSED.with(|m| {
            let mut m = m.borrow_mut();
            let seen = m.entry((name.to_string(), arg.to_string())).or_default();
            let again = seen.iter().any(|v| *v != shown);
            if !seen.contains(&shown) {
                seen.push(shown.clone());
            }
            again
        });
        let mut text = format!("{name}: {what}, so nothing was done.");
        if let Some(i) = &instead {
            text.push_str(&format!(" {i}"));
        }
        text.push_str(&format!(" It takes: {}.", takes()));
        if twice {
            text.push_str(&format!(
                " `{arg}` was refused twice now: do not try another value; tell the person what could not be done (and do the rest of the request)."
            ));
        }
        let mut data = json!({"argument": arg, "given": given, "allowed": allowed});
        if given.is_null() {
            data["missing"] = json!(true);
        }
        if let Some(i) = instead {
            data["instead"] = json!(i);
        }
        if twice {
            data["again"] = json!(true);
        }
        Refusal { text, data }
    };
    let mut changed: Option<Map<String, Value>> = None;
    for (k, v) in args {
        let Some(p) = props.get(k) else {
            let near = nearest_arg(k, props);
            let instead = instead_of(name, k, None, props)
                .or_else(|| near.map(|n| format!("Did you mean `{n}` ({})?", kind_of(&props[n]))));
            // Counted under the argument it most likely meant.
            return Err(refuse(
                near.unwrap_or(k),
                &json!(k),
                format!("`{k}` is not an argument of {name}"),
                json!(props.keys().collect::<Vec<_>>()),
                instead,
            ));
        };
        if v.is_null() {
            continue;
        }
        if let Some(why) = wrong_kind(v, p) {
            return Err(refuse(
                k,
                v,
                format!("`{k}` {why}"),
                json!(kind_of(p)),
                instead_of(name, k, Some(v), props),
            ));
        }
        // An operation's old name still runs as its successor (the
        // catalog's): not outside the choices.
        let known_op = k == "operation"
            && v.as_str().is_some_and(|o| {
                catalog::find(o).is_some() || catalog::resolve(o, &Map::new()).is_ok()
            });
        let unknown_op = k == "operation" && name == "apply" && v.is_string() && !known_op;
        if unknown_op {
            return Err(refuse(
                k,
                v,
                format!("`{}` is not an operation", v.as_str().unwrap_or_default()),
                json!("an operation's name (list_operations)"),
                instead_of(name, k, Some(v), props),
            ));
        }
        if let Some(why) = outside(v, p).filter(|_| !known_op) {
            return Err(refuse(
                k,
                v,
                format!("`{k}` {why}"),
                p.get("enum").cloned().unwrap_or_else(|| json!(kind_of(p))),
                instead_of(name, k, Some(v), props),
            ));
        }
        // 800.0 where a whole number goes: as 800, which the tools read.
        if p["type"] == "integer"
            && let Some(f) = v.as_f64()
            && !v.is_i64()
            && !v.is_u64()
        {
            changed
                .get_or_insert_with(|| args.clone())
                .insert(k.clone(), json!(f as i64));
        }
    }
    // AS-122: what the schema lists as needed is needed.
    for r in def
        .and_then(|t| t["inputSchema"]["required"].as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if args.get(r).is_none_or(Value::is_null) {
            let kind = props.get(r).map_or_else(|| "a value".into(), kind_of);
            return Err(refuse(
                r,
                &Value::Null,
                format!("`{r}` is needed"),
                json!(kind),
                needed_hint(name, r),
            ));
        }
    }
    Ok(changed)
}

/// AS-122: what a needed argument is, for the ones callers lose.
fn needed_hint(tool: &str, arg: &str) -> Option<String> {
    match (tool, arg) {
        ("convert_folder", "from") => {
            Some("`from` is the folder whose pictures are converted.".into())
        }
        ("convert_folder", "to") => {
            Some("`to` is the folder the copies are written to (made if it is not there).".into())
        }
        _ => None,
    }
}

/// AS-108: why `v` is outside the choices or the range of `p`, or `None`.
fn outside(v: &Value, p: &Value) -> Option<String> {
    let shown = match v {
        Value::String(t) => format!("`{t}`"),
        other => other.to_string(),
    };
    if let Some(e) = p["enum"].as_array()
        && !e
            .iter()
            .any(|c| c == v || (c.as_f64().is_some() && c.as_f64() == v.as_f64()))
    {
        let names: Vec<String> = e
            .iter()
            .map(|c| c.as_str().map_or_else(|| c.to_string(), str::to_string))
            .collect();
        if names.len() <= 16 {
            return Some(format!("is one of {}, not {shown}", or_list(&names)));
        }
        let given = v.as_str().unwrap_or_default();
        let close = closest(given, &names, 3);
        return Some(if close.is_empty() {
            format!("is one of its {} choices, not {shown}", names.len())
        } else {
            format!(
                "is one of its {} choices, not {shown}; the closest are {}",
                names.len(),
                or_list(&close)
            )
        });
    }
    let n = v.as_f64()?;
    let (lo, hi) = (p["minimum"].as_f64(), p["maximum"].as_f64());
    let num = |x: f64| {
        if x.fract() == 0.0 {
            format!("{}", x as i64)
        } else {
            format!("{x}")
        }
    };
    match (lo, hi) {
        (Some(lo), Some(hi)) if n < lo || n > hi => Some(format!(
            "is from {} to {}, not {}",
            num(lo),
            num(hi),
            num(n)
        )),
        (Some(lo), None) if n < lo => Some(format!("is at least {}, not {}", num(lo), num(n))),
        (None, Some(hi)) if n > hi => Some(format!("is at most {}, not {}", num(hi), num(n))),
        _ => None,
    }
}

/// "a, b or c".
fn or_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// Up to `n` of `names` nearest to `given`: the same letters written
/// differently, one inside the other, or a near spelling.
fn closest(given: &str, names: &[String], n: usize) -> Vec<String> {
    let plain = |s: &str| s.to_lowercase().replace(['_', '-', ' '], "");
    let g = plain(given);
    if g.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, &String)> = names
        .iter()
        .map(|c| {
            let p = plain(c);
            let d = if p == g || (g.len() >= 4 && (p.contains(&g) || g.contains(&p))) {
                0
            } else {
                levenshtein(&p, &g)
            };
            (d, c)
        })
        .filter(|(d, c)| *d <= 2.max(c.len() / 3))
        .collect();
    scored.sort();
    scored.into_iter().take(n).map(|(_, c)| c.clone()).collect()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (row[j] + 1)
                .min(row[j - 1] + 1)
                .min(prev + usize::from(a[i - 1] != b[j - 1]));
            prev = cur;
        }
    }
    row[b.len()]
}

/// AS-108: operation names callers made up (written plain: lower case, no
/// `_`), and the operation each meant.
const MADE_UP_OPERATIONS: &[(&str, &str)] = &[
    ("grayscale", "black_and_white"),
    ("greyscale", "black_and_white"),
    ("monochrome", "black_and_white"),
    ("brightness", "light"),
    ("exposure", "light"),
    ("warm", "white_balance"),
    ("warmer", "white_balance"),
    ("temperature", "white_balance"),
    ("saturation", "vibrance"),
    ("bokeh", "lens_blur"),
    ("addframe", "border"),
    ("frame", "border"),
    ("blurfaces", "redact"),
    ("enhance", "auto_enhance"),
    ("tint", "color_balance"),
    ("sharpen", "unsharp_mask"),
];

/// AS-137: file formats a caller may write in `preset`.
const FORMAT_WORDS: [&str; 10] = [
    "png", "jpg", "jpeg", "webp", "tif", "tiff", "heic", "avif", "gif", "bmp",
];

#[cfg(not(target_arch = "wasm32"))]
/// AS-137: why `op` cannot be done to each picture of a folder, or `None`
/// when it is an operation.
fn not_a_folder_operation(op: &str) -> Option<String> {
    if catalog::resolve(op, &Map::new()).is_ok() {
        return None;
    }
    if FIT_FOR.contains(&op) {
        return Some(format!(
            "`{op}` is a `preset`, not an operation: give `preset: {op}`, so nothing was done."
        ));
    }
    if all_tools().iter().any(|t| t["name"] == op) {
        return Some(format!(
            "`{op}` is a tool of its own for one open picture, not something done to each picture in a folder, so nothing was done."
        ));
    }
    let hint = instead_of(
        "macro",
        "operation",
        Some(&Value::String(op.into())),
        &Map::new(),
    )
    .map(|h| format!(" {h}"))
    .unwrap_or_default();
    Some(format!(
        "`{op}` is not an operation, so nothing was done.{hint}"
    ))
}

/// AS-108: what to do instead, for the mistakes callers were seen to make:
/// `arg` given as `v` (None: `arg` is a name the tool does not have).
fn instead_of(
    tool: &str,
    arg: &str,
    v: Option<&Value>,
    props: &Map<String, Value>,
) -> Option<String> {
    let plain = arg.to_lowercase().replace(['_', '-', ' '], "");
    match (arg, v) {
        // AS-137: a file format written where the target goes.
        ("fit_for" | "preset", Some(Value::String(f)))
            if FORMAT_WORDS.contains(&f.trim_start_matches('.').to_lowercase().as_str()) =>
        {
            let f = f.trim_start_matches('.').to_lowercase();
            Some(format!("`{f}` is a file format: give `format: {f}`."))
        }
        ("fit_for" | "preset", Some(_)) if props.contains_key("long_side") => Some(format!(
            "`{arg}` is a target (a post, a story, a store photo); to give the copies a size, use `long_side` (the longest side in pixels); to keep each picture's shape, leave `{arg}` out."
        )),
        ("operation", Some(v)) if tool == "apply" || tool == "macro" => {
            let given = v.as_str()?;
            match catalog::resolve(given, &Map::new()) {
                Err(e) if e.contains("retired") => Some(format!("{e}.")),
                _ => {
                    let names: Vec<String> = catalog::all().map(|o| o.name.to_string()).collect();
                    let mut close = closest(given, &names, 3);
                    // Names callers were seen to make up for an operation.
                    let plain = given.to_lowercase().replace(['_', '-', ' '], "");
                    if let Some((_, op)) = MADE_UP_OPERATIONS.iter().find(|(w, _)| *w == plain)
                        && catalog::find(op).is_some()
                    {
                        close.retain(|c| c != op);
                        close.insert(0, op.to_string());
                    }
                    (!close.is_empty())
                        .then(|| format!("The closest operations are {}; see list_operations.", or_list(&close)))
                }
            }
        }
        (_, None)
            if (tool == "macro" || tool == "convert_folder")
                && ["grayscale", "greyscale", "blackandwhite", "bw", "monochrome", "gray", "grey"].contains(&plain.as_str()) =>
        {
            Some("To make every picture black and white, give `operation: black_and_white`.".into())
        }
        (_, None)
            if props.contains_key("long_side")
                && ["width", "height", "maxwidth", "maxheight", "size", "maxsize", "maxside", "resize", "dimension", "dimensions", "longedge", "longestside", "maxdimension", "pixels"]
                    .contains(&plain.as_str()) =>
        {
            Some("Did you mean `long_side` (the longest side in pixels; a width or height limit is the same for a picture wider or taller than it is)?".into())
        }
        _ => None,
    }
}

/// What an argument takes, in words, from its schema.
fn kind_of(p: &Value) -> String {
    if let Some(e) = p["enum"].as_array() {
        let names: Vec<String> = e
            .iter()
            .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
            .collect();
        return format!("one of {}", names.join(", "));
    }
    match p["type"].as_str() {
        Some("integer") => "a whole number".into(),
        Some("number") => "a number".into(),
        Some("boolean") => "true or false".into(),
        Some("string") => "text".into(),
        Some("object") => "an object".into(),
        Some("array") => "a list".into(),
        _ => "any value".into(),
    }
}

/// Why `v` is not what the schema `p` takes, or `None` when it is.
fn wrong_kind(v: &Value, p: &Value) -> Option<String> {
    let shown = match v {
        Value::String(t) => format!("\"{t}\""),
        other => other.to_string(),
    };
    let ok = match p["type"].as_str() {
        Some("integer") => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        Some("number") => v.is_number(),
        Some("boolean") => v.is_boolean(),
        Some("string") => v.is_string(),
        Some("object") => v.is_object(),
        Some("array") => v.is_array(),
        _ => true,
    };
    if !ok {
        // A number or yes/no written as text says how to write it.
        let hint = match (p["type"].as_str(), v.as_str()) {
            (Some("integer" | "number"), Some(t))
                if t.trim().parse::<f64>().is_ok_and(f64::is_finite) =>
            {
                format!(": write {}, not \"{t}\"", t.trim())
            }
            (Some("boolean"), Some(t)) => {
                let b = matches!(
                    t.trim().to_lowercase().as_str(),
                    "yes" | "true" | "on" | "1"
                );
                format!(": write {b}, not \"{t}\"")
            }
            _ => String::new(),
        };
        return Some(format!("must be {}, not {shown}{hint}", kind_of(p)));
    }
    None
}

/// The argument a caller most likely meant by `k`: a size word for the
/// tool's size, the same name written differently, or a near spelling.
fn nearest_arg<'a>(k: &str, props: &'a Map<String, Value>) -> Option<&'a str> {
    let plain = |s: &str| s.to_lowercase().replace(['_', '-', ' '], "");
    let key = plain(k);
    const SIZE: [&str; 14] = [
        "width",
        "height",
        "maxwidth",
        "maxheight",
        "size",
        "maxsize",
        "maxside",
        "resize",
        "dimension",
        "dimensions",
        "longedge",
        "longestside",
        "maxdimension",
        "pixels",
    ];
    if SIZE.contains(&key.as_str()) {
        for n in ["long_side", "width", "height", "size"] {
            if n != k && props.contains_key(n) {
                return props.get_key_value(n).map(|(n, _)| n.as_str());
            }
        }
    }
    props
        .keys()
        .map(|n| {
            let p = plain(n);
            let d = if p == key || (key.len() >= 4 && (p.contains(&key) || key.contains(&p))) {
                0
            } else {
                levenshtein(&p, &key)
            };
            (d, n.as_str())
        })
        .filter(|(d, _)| *d <= 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| n)
}

/// The share of the picture a selection covers, in percent.
pub fn coverage(m: &crate::core::Mask) -> f64 {
    let n = m.data.iter().filter(|&&v| v >= 128).count();
    let pct = n as f64 * 100.0 / m.data.len().max(1) as f64;
    let rounded = (pct * 10.0).round() / 10.0;
    // A few pixels are not "0.0 %" (AS-98): their share, unrounded.
    if n > 0 && rounded == 0.0 {
        pct
    } else {
        rounded
    }
}

/// A History step's name without its parameters ("Light {\"contrast\":30}"
/// is "Light").
pub fn step_name(step: &str) -> &str {
    step.split(" {").next().unwrap_or(step).trim_end()
}

/// AS-114, AS-118: the step that made the selection in force: the newest
/// selection step of the History.
pub fn selection_made_by(history: &[String]) -> Option<&str> {
    history
        .iter()
        .rev()
        .find(|s| s.to_lowercase().contains("select") && !s.starts_with("Selective"))
        .map(String::as_str)
}

/// How much is selected, in words: a share of the image, or for a tiny
/// selection the number of pixels.
fn coverage_words(m: &crate::core::Mask) -> String {
    let n = m.data.iter().filter(|&&v| v >= 128).count();
    let pct = coverage(m);
    if n > 0 && pct < 0.1 {
        format!(
            "{n} pixel{}, under 0.1% of the image",
            if n == 1 { "" } else { "s" }
        )
    } else {
        format!("{pct:.1}% of the image")
    }
}

/// The History steps between two readings of it, by name: the new steps,
/// or the undone ones as "Undo: <step>".
pub fn steps_made(before: &[String], after: &[String]) -> Vec<String> {
    let common = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = before[common..]
        .iter()
        .rev()
        .map(|s| format!("Undo: {s}"))
        .collect();
    out.extend(after[common..].iter().cloned());
    out
}

fn tool(ws: &mut dyn Workspace, name: &str, a: &Map<String, Value>) -> Result<Vec<Value>, String> {
    // AS-122: a folder is `macro batch` with its own name and arguments.
    if name == "convert_folder" {
        let mut m = a.clone();
        if let Some(v) = m.remove("preset") {
            m.insert("fit_for".into(), v);
        }
        if let Some(v) = m.remove("macro") {
            m.insert("name".into(), v);
        }
        m.insert("action".into(), json!("batch"));
        return tool(ws, "macro", &m).map_err(|e| {
            e.replace("macro batch:", "convert_folder:")
                .replace("fit_for", "preset")
                .replace("`name`", "`macro`")
        });
    }
    // AS-113: a person's part written where the shape goes.
    if name == "select"
        && let Some((fixed, note)) = part_as_shape(a)
    {
        let mut out = tool(ws, name, &fixed)?;
        match out.first_mut().and_then(|v| v.get_mut("text")) {
            Some(Value::String(t)) => t.push_str(&note),
            _ => out.push(text(note.trim())),
        }
        return Ok(out);
    }
    let doc_id = match a.get("image") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(v) => {
            return Err(format!(
                "`image` is an open image's id, a string like \"untitled-1\" (see list_images), not {v}"
            ));
        }
    };
    // W-35: an agent's edit is held to the same memory as a person's: it
    // is refused, in words, rather than the system killing the editor.
    let makes_copies = match name {
        "apply" | "passport_photo" => true,
        // A fixed copy of a picture (a copy of its product, a cut and a mask).
        "marketplace_check" => a.get("fix").and_then(Value::as_bool).unwrap_or(false),
        "layer" => matches!(
            a.get("action").and_then(Value::as_str),
            Some("new" | "duplicate")
        ),
        _ => false,
    };
    if makes_copies && let Ok((_, d)) = ws.doc(doc_id) {
        let (w, h) = d.size();
        let need = (w as u64 * h as u64)
            .saturating_mul(crate::mem::EDIT_PER_PIXEL * crate::mem::EDIT_PEAK);
        crate::mem::room_for(need).map_err(|e| crate::i18n::shown(&e))?;
    }
    match name {
        // UX-202: recorded macros.
        "macro" => {
            use crate::engine::macros::{self, Macro, Step};
            let name_of = || {
                a.get("name")
                    .and_then(Value::as_str)
                    .filter(|n| !n.trim().is_empty())
                    .ok_or("macro: give the macro's `name` (see action list)".to_string())
            };
            match a.get("action").and_then(Value::as_str).unwrap_or("list") {
                "list" => {
                    let list: Vec<Value> = macros::all()
                        .iter()
                        .map(|m| json!({"name": m.name, "steps": m.steps.iter().map(Step::describe).collect::<Vec<_>>()}))
                        .collect();
                    Ok(vec![text(&json!({"macros": list}).to_string())])
                }
                "play" => {
                    let n = name_of()?;
                    let m = macros::find(n).ok_or(format!("macro: there is no macro `{n}`"))?;
                    let said = play_macro(ws, doc_id, &m)?;
                    Ok(vec![text(&format!(
                        "Played macro \"{}\": {}.",
                        m.name,
                        said.join(", ")
                    ))])
                }
                // UX-178, UX-202: Batch convert, with a saved macro (`name`),
                // steps given here (`steps`), or none.
                #[cfg(not(target_arch = "wasm32"))]
                "batch" => {
                    // One operation for every picture is the usual case and
                    // is given flat; `steps` is for several.
                    let inline = match (a.get("operation"), a.get("steps")) {
                        (Some(_), Some(_)) => {
                            return Err("macro batch: give `operation` or `steps`, not both".into());
                        }
                        (Some(op), None) => {
                            let op = op
                                .as_str()
                                .ok_or("macro batch: `operation` is an operation's name")?;
                            // AS-137: a wrong name is refused before any
                            // picture is read, not once per picture.
                            if let Some(why) = not_a_folder_operation(op) {
                                return Err(format!("macro batch: {why}"));
                            }
                            let mut arguments = json!({"operation": op});
                            if let Some(p) = a.get("parameters") {
                                arguments["parameters"] = p.clone();
                            }
                            Some(vec![Step::tool("apply", arguments)])
                        }
                        (None, Some(_)) => Some(steps_of(a, "macro batch")?),
                        (None, None) => None,
                    };
                    let named = a
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|n| !n.trim().is_empty());
                    let m = match (named, inline) {
                        (Some(n), None) => {
                            let m =
                                macros::find(n).ok_or(format!("macro: there is no macro `{n}`"))?;
                            if let Some(path) = macros::loop_in(&m, &macros::all()) {
                                return Err(format!(
                                    "macro {}: {}",
                                    m.name,
                                    macros::loop_message(&path)
                                ));
                            }
                            Some(m)
                        }
                        (None, Some(steps)) => Some(Macro {
                            name: "steps".into(),
                            steps,
                        }),
                        (None, None) => None,
                        (Some(_), Some(_)) => {
                            return Err("macro batch: give a saved macro's `name` or what to do (`operation` or `steps`), not both; with neither, the pictures are only converted".into());
                        }
                    };
                    let folder = |k: &str| {
                        a.get(k)
                            .and_then(Value::as_str)
                            .map(PathBuf::from)
                            .ok_or(format!("macro batch: give the `{k}` folder"))
                    };
                    let (from, to) = (folder("from")?, folder("to")?);
                    // #672: the results go where the person can find them.
                    #[cfg(not(target_arch = "wasm32"))]
                    let to = written_path(
                        &to.to_string_lossy(),
                        from.is_absolute().then(|| from.parent()).flatten(),
                        "macro batch: the `to` folder",
                    )?;
                    let mut e = crate::formats::Export::PRESETS[0].1;
                    if let Some(f) = a.get("format").and_then(Value::as_str) {
                        e.format = Format::from_path(std::path::Path::new(&format!("x.{f}")))
                            .ok_or(format!("macro batch: unknown format `{f}`"))?;
                    }
                    if let Some(q) = a.get("quality").and_then(Value::as_u64) {
                        e.quality = q.clamp(1, 100) as u8;
                    }
                    if let Some(l) = a.get("long_side").and_then(Value::as_u64) {
                        e.long_side = l as usize;
                    }
                    if let Some(s) = a.get("sharpen").and_then(Value::as_str) {
                        e.sharpen = match s {
                            "none" => 0,
                            "low" => 1,
                            "standard" => 2,
                            "high" => 3,
                            other => {
                                return Err(format!(
                                    "macro batch: sharpen is none, low, standard or high, not `{other}`"
                                ));
                            }
                        };
                    }
                    if let Some(s) = a.get("strip_metadata").and_then(Value::as_bool) {
                        e.strip_metadata = s;
                    }
                    if let Some(s) = a.get("strip_location").and_then(Value::as_bool) {
                        e.strip_location = s;
                    }
                    let opts = crate::ui::batch::Options {
                        subfolders: a
                            .get("subfolders")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        suffix: a
                            .get("suffix")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        max_kb: a.get("max_kb").and_then(Value::as_u64).unwrap_or(0) as u32,
                        fit: match a.get("fit_for").and_then(Value::as_str) {
                            None => None,
                            Some(n) => {
                                let i = FIT_FOR.iter().position(|f| *f == n).ok_or_else(|| {
                                    format!(
                                        "macro batch: fit_for `{n}` is not one of {}",
                                        FIT_FOR.join(", ")
                                    )
                                })?;
                                if a.get("long_side").and_then(Value::as_u64).unwrap_or(0) > 0 {
                                    return Err("macro batch: fit_for gives the copies' size; leave long_side out".into());
                                }
                                let (_, w, h, _) = crate::ui::crop::FITS[i];
                                Some((w, h))
                            }
                        },
                        white: a
                            .get("white_background")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        match_to: a.get("match_to").and_then(Value::as_str).map(|p| {
                            (
                                PathBuf::from(p),
                                a.get("match_strength")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(80)
                                    .min(100) as u8,
                            )
                        }),
                        whole: if a.get("keep_whole").and_then(Value::as_bool) == Some(true) {
                            Some(
                                a.get("margin_percent")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(10)
                                    .min(40) as u8,
                            )
                        } else {
                            None
                        },
                    };
                    if opts.whole.is_some() && opts.fit.is_none() {
                        return Err("macro batch: keep_whole needs fit_for (the target it is kept whole in)".into());
                    }
                    if opts.suffix.contains(['/', '\\']) {
                        return Err("macro batch: `suffix` is part of a file name".into());
                    }
                    // AS-119: the reply says what the copies were made as.
                    let mut made = vec![e.format.extensions()[0].to_uppercase()];
                    match (opts.fit, a.get("fit_for").and_then(Value::as_str)) {
                        (Some((w, h)), Some(n)) => made.push(format!(
                            "fitted to {n}, {w} x {h} px{}",
                            if opts.whole.is_some() {
                                ", kept whole"
                            } else {
                                ""
                            }
                        )),
                        _ if e.long_side > 0 => made.push(format!("long side {} px", e.long_side)),
                        _ => made.push("size kept".into()),
                    }
                    if opts.white {
                        made.push("white background".into());
                    }
                    if let Some(op) = a.get("operation").and_then(Value::as_str) {
                        made.push(op.replace('_', " "));
                    } else if let Some(n) = named {
                        made.push(format!("macro \"{}\"", n.trim()));
                    } else if let Some(st) = a.get("steps").and_then(Value::as_array) {
                        made.push(format!("{} steps", st.len()));
                    }
                    if opts.max_kb > 0 {
                        made.push(format!("at most {} KB", opts.max_kb));
                    }
                    if e.strip_metadata {
                        made.push("photo details left out".into());
                    } else if e.strip_location {
                        made.push("location left out".into());
                    }
                    if opts.subfolders {
                        made.push("folders inside included".into());
                    }
                    if let Some((p, _)) = &opts.match_to {
                        made.push(format!("matched to {}", p.display()));
                    }
                    let progress = std::sync::Arc::new(crate::ui::batch::Progress::default());
                    let report = crate::ui::batch::convert_folder(
                        &from,
                        &to,
                        &e,
                        m.as_ref(),
                        &opts,
                        &progress,
                    )?;
                    // Said as it is: nothing written is an error, never a success.
                    let said = report.summary();
                    if report.written.is_empty() {
                        return Err(format!("macro batch: nothing was written. {said}"));
                    }
                    Ok(vec![text(&format!(
                        "{said}\nMade as: {}.\nWritten to {}: {}",
                        made.join(", "),
                        to.display(),
                        report
                            .written
                            .iter()
                            .filter_map(|p| p.strip_prefix(&to).ok())
                            .map(|p| p.display().to_string())
                            .take(12)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))])
                }
                "save" => {
                    let n = name_of()?;
                    let steps = steps_of(a, "macro save")?;
                    let count = steps.len();
                    macros::keep(Macro {
                        name: n.trim().to_string(),
                        steps,
                    })
                    .map_err(|e| format!("macro save: {e}"))?;
                    Ok(vec![text(&format!(
                        "Kept macro \"{}\" ({count} steps).",
                        n.trim()
                    ))])
                }
                "delete" => {
                    let n = name_of()?;
                    if macros::delete(n)? {
                        Ok(vec![text(&format!("Deleted macro \"{n}\"."))])
                    } else {
                        Err(format!("macro: there is no macro `{n}`"))
                    }
                }
                other => Err(format!(
                    "macro: action is list, play, batch, save or delete, not `{other}`"
                )),
            }
        }
        "list_operations" => {
            let ops: Vec<Value> = catalog::all()
                .map(|o| {
                    json!({
                        "name": o.name, "title": o.title, "group": o.group,
                        "description": o.description,
                        "uses_selection": o.reach == catalog::Reach::Pixels,
                        "parameters": catalog::schema(o)["properties"],
                    })
                })
                .collect();
            Ok(vec![text(
                &serde_json::to_string_pretty(&ops).unwrap_or_default(),
            )])
        }
        "open_image" => {
            let path = PathBuf::from(str_arg(a, "path")?);
            // #651: an SVG drawing or a PDF page at a size and page asked.
            let page = opt_int(a, "page", 1, 100_000)?;
            let long = opt_int(a, "long_side", 16, 20_000)?.map(|v| v as usize);
            if page.is_some() || long.is_some() {
                let bytes = formats::read_file(&path)
                    .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
                if page.is_some() && !formats::vector::is_pdf(&bytes) {
                    return Err("page: only a PDF has pages".into());
                }
                if formats::vector::is_pdf(&bytes) || formats::vector::is_svg(&bytes) {
                    let (img, cover) = if formats::vector::is_pdf(&bytes) {
                        let img = formats::vector::render_pdf(
                            &bytes,
                            page.map_or(0, |p| p as usize - 1),
                            long,
                        )
                        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
                        (img, None)
                    } else {
                        formats::vector::render_svg(
                            &bytes,
                            long.unwrap_or(formats::vector::SVG_SIDE),
                        )
                        .map_err(|e| format!("cannot open {}: {e}", path.display()))?
                    };
                    let (w, h) = (img.w, img.h);
                    let mut stack = crate::engine::layers::Stack::new(img.clone());
                    if let Some(c) = cover {
                        let mut d = stack.layers.remove(0).into_data();
                        d.content = crate::engine::layers::Content::Pixels { alpha: c, img };
                        stack.layers.push(crate::engine::layers::Layer::from(d));
                    }
                    let id = ws.add_layers(stack, Some(path));
                    return Ok(vec![text(&format!(
                        "Opened as \"{id}\": {w} x {h} pixels."
                    ))]);
                }
            }
            let (stack, notes) = formats::open_layers_path_noted(&path)
                .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
            let (w, h, n) = (stack.w, stack.h, stack.layers.len());
            let id = ws.add_layers(stack, Some(path));
            let layers = if n > 1 {
                format!(", {n} layers")
            } else {
                String::new()
            };
            let notes = if notes.is_empty() {
                String::new()
            } else {
                format!(" {}", notes.join(" "))
            };
            Ok(vec![text(&format!(
                "Opened as \"{id}\": {w} x {h} pixels{layers}.{notes}"
            ))])
        }
        // #614: a passport photo of the largest face, as a new image.
        "passport_photo" => {
            #[cfg(target_arch = "wasm32")]
            {
                Err("passport_photo needs the desktop app (it runs models on this computer)".into())
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let name = a
                    .get("standard")
                    .and_then(Value::as_str)
                    .unwrap_or("passport_35x45");
                let which = crate::ai::passport::STANDARDS
                    .iter()
                    .position(|(n, _)| {
                        let want = match name {
                            "passport_2x2" => "Passport photo, 2 × 2 in",
                            "passport_35x45" => "Passport photo, 35 × 45 mm",
                            "passport_50x70" => "Passport photo, 50 × 70 mm",
                            "passport_33x48" => "Passport photo, 33 × 48 mm",
                            _ => "",
                        };
                        *n == want
                    })
                    .ok_or_else(|| format!("standard: `{name}` is not one of passport_2x2, passport_35x45, passport_50x70, passport_33x48"))?;
                let (_, w, h) = crate::ui::crop::FITS
                    .iter()
                    .find(|f| f.0 == crate::ai::passport::STANDARDS[which].0)
                    .map(|f| (f.0, f.1, f.2))
                    .ok_or("the standard has no size")?;
                let white = a
                    .get("white_background")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let (src_id, photo) = {
                    let (src_id, d) = ws.doc(doc_id)?;
                    let photo = crate::ai::passport::make(&d.image(), which, (w, h), white)?;
                    (src_id, photo)
                };
                let id = ws.add(photo, None);
                Ok(vec![text(&format!(
                    "Created \"{id}\": a {w} x {h} px passport photo of \"{src_id}\" (standard {name}{}). The head size is estimated: check it against the rules. Save it with save_image (max_kb for a size limit).",
                    if white { ", on white" } else { "" }
                ))])
            }
        }
        // #631: the picture against a store's rules, and optionally fixed.
        "marketplace_check" => {
            use crate::engine::marketplace as mk;
            let store = a.get("store").and_then(Value::as_str).unwrap_or("amazon");
            let rules = match store {
                "amazon" => &mk::STORES[0],
                "ebay" => &mk::STORES[1],
                "etsy" => &mk::STORES[2],
                "shopify" => &mk::STORES[3],
                other => {
                    return Err(format!(
                        "store: `{other}` is not one of amazon, ebay, etsy, shopify"
                    ));
                }
            };
            let (src_id, stack) = {
                let (id, d) = ws.doc(doc_id)?;
                (id, d.stack())
            };
            let mut lines: Vec<String> = mk::check(&stack, rules)
                .iter()
                .map(|f| {
                    format!(
                        "{}: {}: {}",
                        if f.ok { "pass" } else { "fails" },
                        f.what,
                        f.said
                    )
                })
                .collect();
            if let Some(v) = a.get("fix")
                && !v.is_boolean()
                && !v.is_null()
            {
                return Err(format!("fix: true or false, not {v}"));
            }
            if a.get("fix").and_then(Value::as_bool).unwrap_or(false) {
                match mk::fix(&stack, rules) {
                    Some(fixed) => {
                        let (w, h) = (fixed.w, fixed.h);
                        let id = ws.add(fixed.flattened(), None);
                        lines.push(format!(
                            "Created \"{id}\": {w} x {h} px, the product centered on pure white."
                        ));
                    }
                    None => lines.push(
                        "No fix: no product was found (the picture is all white or clear).".into(),
                    ),
                }
            }
            Ok(vec![text(&format!(
                "\"{src_id}\" against {}:\n{}",
                rules.name,
                lines.join("\n")
            ))])
        }
        // #644: the open pictures as one PDF.
        "save_pdf" => {
            #[cfg(target_arch = "wasm32")]
            {
                Err("save_pdf needs the desktop app".into())
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let path = written_path(
                    a.get("path")
                        .and_then(Value::as_str)
                        .ok_or("give the `path` of the .pdf to write")?,
                    current_folder(ws).as_deref(),
                    "path",
                )?;
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    != Some("pdf".into())
                {
                    return Err("path: the file must end in .pdf".into());
                }
                if path.exists() && !a.get("overwrite").and_then(Value::as_bool).unwrap_or(false) {
                    return Err(format!(
                        "{} exists; pass overwrite: true to replace it",
                        path.display()
                    ));
                }
                let ids: Vec<String> = match a.get("images") {
                    Some(Value::Array(v)) => v
                        .iter()
                        .map(|x| {
                            x.as_str()
                                .map(String::from)
                                .ok_or("images: ids are strings")
                        })
                        .collect::<Result<_, _>>()?,
                    _ => ws.list().into_iter().map(|d| d.id).collect(),
                };
                if ids.is_empty() {
                    return Err(if a.get("images").is_some() {
                        "images: the list is empty; name the images (ids from list_images) or leave it out for every open image".into()
                    } else {
                        "no open images to put in a PDF".into()
                    });
                }
                let mut pages = Vec::new();
                for id in &ids {
                    pages.push(
                        ws.image(id)
                            .ok_or_else(|| format!("no open image `{id}`"))?,
                    );
                }
                let dpi = opt_int(a, "dpi", 36, 1200)?.unwrap_or(200) as f32;
                let quality = opt_int(a, "quality", 1, 100)?.unwrap_or(85) as u8;
                let bytes = formats::pdf::write(&pages, dpi, quality)
                    .map_err(|e| format!("cannot write the PDF: {e}"))?;
                std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(vec![text(&format!(
                    "Wrote {} ({} page{}, {} KB).",
                    path.display(),
                    pages.len(),
                    if pages.len() == 1 { "" } else { "s" },
                    bytes.len() / 1000
                ))])
            }
        }
        "new_image" => {
            let (w, h) = (int_arg(a, "width")?, int_arg(a, "height")?);
            if w < 1 || h < 1 {
                return Err(format!("{w} x {h}: width and height must be at least 1"));
            }
            // The size asked for, refused as asked (it was cut to 30000 a
            // side first: 50000 x 10 made 30000 x 10, and 100000 x 100000
            // said "30000 x 30000 is too large").
            size_within_limits(w, h)?;
            let (w, h) = (w as usize, h as usize);
            let c = color_arg(a, "color")?.unwrap_or([255, 255, 255]);
            let id = ws.add(Image::new(w, h, c), None);
            Ok(vec![text(&format!("Created \"{id}\": {w} x {h} pixels."))])
        }
        "list_images" => {
            let cur = ws.current();
            let rows: Vec<Value> = ws
                .list()
                .into_iter()
                .map(|d| {
                    json!({"image": d.id, "current": cur.as_deref() == Some(d.id.as_str()),
                           "width": d.width, "height": d.height,
                           "path": d.path.as_ref().map(|p| p.display().to_string()),
                           "unsaved_changes": d.dirty})
                })
                .collect();
            Ok(vec![text(&Value::Array(rows).to_string())])
        }
        // AS-87: lessons the assistant teaches.
        // AS-124: help from the app's own menus and operations.
        "help" => {
            let question = a
                .get("question")
                .and_then(Value::as_str)
                .ok_or("help: give the `question`")?;
            let lang = a
                .get("lang")
                .and_then(Value::as_str)
                .and_then(crate::i18n::Lang::from_tag)
                .unwrap_or_else(crate::i18n::current);
            // AS-131: the person's words, which the assistant fills in.
            let request = a.get("request").and_then(Value::as_str);
            Ok(vec![text(&crate::help::answer_with(
                question, request, lang,
            ))])
        }
        "lesson" => {
            use crate::engine::lessons;
            let which = || {
                let id = a.get("lesson").and_then(Value::as_str).unwrap_or("").trim();
                let ids = lessons::LESSONS
                    .iter()
                    .map(|l| l.id)
                    .collect::<Vec<_>>()
                    .join(", ");
                if id.is_empty() {
                    return Err(format!("lesson: say which lesson: one of {ids}"));
                }
                lessons::find(id).ok_or(format!(
                    "lesson: there is no lesson `{id}`; the lessons are {}",
                    lessons::LESSONS
                        .iter()
                        .map(|l| format!("{} ({})", l.id, l.title))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            };
            match a.get("action").and_then(Value::as_str).unwrap_or("list") {
                "list" => {
                    let list: Vec<Value> = lessons::LESSONS
                        .iter()
                        .map(|l| json!({"lesson": l.id, "title": l.title}))
                        .collect();
                    Ok(vec![text(&Value::Array(list).to_string())])
                }
                "start" => {
                    let l = which()?;
                    let id = ws.add_named(lessons::picture(l), &format!("Lesson: {}", l.title));
                    // AS-87: the first step is opened for the person here,
                    // so it does not depend on the model remembering to.
                    let opened = match l.first {
                        lessons::Step::Operation(name, params) => {
                            let params: serde_json::Map<String, Value> =
                                serde_json::from_str(params).unwrap_or_default();
                            catalog::resolve(name, &params).ok().and_then(|(op, p, _)| {
                                ws.show_panel(Some("operation"), Some((op, p)), None)
                                    .ok()
                                    .map(|_| {
                                        format!(
                                            "{} is open in the Operation panel for the first step",
                                            op.title
                                        )
                                    })
                            })
                        }
                        lessons::Step::Tool(t) => ws
                            .show_panel(None, None, Some(t))
                            .ok()
                            .map(|_| format!("the {t} tool is chosen for the first step")),
                    };
                    let next = match opened {
                        Some(o) => format!("{o}: now explain in two or three short sentences what it does and which control to try; the person applies it."),
                        None => "Teach the first step: open its operation for the person with show_panel (with the settings you suggest) and explain in two or three short sentences what it does and which control to try; the person applies it.".into(),
                    };
                    Ok(vec![text(&format!(
                        "Opened the lesson picture as \"{id}\"; {next} The problem: {} What to teach: {} \
Teach one step at a time, in Guide me's way: open each next operation with show_panel. \
Do not apply edits yourself unless the person asks you to. When they say they are done, or ask how it went, check their result with the lesson tool (action check, lesson {}) and tell them in words what it measured; then the next step, or praise and a one-line recap when it passes. Never write a tool call in your answer.",
                        l.problem, l.teach, l.id
                    ))])
                }
                "check" => {
                    let l = which()?;
                    let (id, d) = ws.doc(doc_id)?;
                    let now = d.stack().flattened();
                    let (ok, measure) = lessons::check(l, &now);
                    Ok(vec![text(&format!(
                        "{} ({id}): {measure}",
                        if ok { "Fixed" } else { "Not fixed yet" }
                    ))])
                }
                other => Err(format!(
                    "lesson: action is list, start or check, not `{other}`"
                )),
            }
        }
        "close_image" => {
            let (id, _) = ws.doc(doc_id)?;
            ws.close(&id);
            Ok(vec![text(&format!("Closed \"{id}\"."))])
        }
        "layers" => {
            let (id, d) = ws.doc(doc_id)?;
            let list: Vec<Value> = d
                .layers()
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    let mut v = json!({"index": i, "name": l.name, "kind": l.kind, "visible": l.visible,
                           "opacity": l.opacity, "blend": l.blend, "mask": l.mask, "active": l.active, "locks": l.locks, "clipped": l.clipped,
                           "depth": l.depth, "expanded": l.expanded});
                    if l.bits > 0 {
                        v["bits"] = l.bits.into();
                    }
                    if !l.styles.is_empty() {
                        v["styles"] = Value::Array(l.styles.clone());
                    }
                    if let Some(t) = &l.text {
                        v["text"] = t.clone();
                    }
                    v
                })
                .collect();
            Ok(vec![text(
                &serde_json::to_string_pretty(&{
                    let mut v = json!({"image": id, "layers_bottom_first": list});
                    // F-4: the color space, when it is not sRGB.
                    if let Some(p) = d.profile_name() {
                        v["profile"] = p.into();
                    }
                    v
                })
                .unwrap_or_default(),
            )])
        }
        "looks" => {
            use crate::engine::layers::LayerCmd as C;
            use crate::engine::looks;
            let action = a.get("action").and_then(Value::as_str).unwrap_or("list");
            let name = || {
                a.get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| format!("{action}: give the look's name"))
            };
            match action {
                "list" => {
                    let built_in: Vec<Value> = looks::LOOKS
                        .iter()
                        .map(|l| json!({"name": l.name, "title": l.title, "description": l.description}))
                        .collect();
                    let mine: Vec<Value> = looks::load_user()
                        .iter()
                        .map(|u| json!({"name": u.name, "adjustments": u.steps.iter().map(|s| s.op.name).collect::<Vec<_>>()}))
                        .collect();
                    Ok(vec![text(
                        &json!({"built_in": built_in, "yours": mine}).to_string(),
                    )])
                }
                "apply" => {
                    let n = name()?;
                    let (id, mut d) = ws.doc(doc_id)?;
                    let cmd = if let Some(l) = looks::LOOKS
                        .iter()
                        .find(|l| l.name == n || l.title.eq_ignore_ascii_case(n))
                    {
                        let mut params = Map::new();
                        params.insert("look".into(), json!(l.name));
                        if let Some(s) = a.get("strength").and_then(Value::as_u64) {
                            params.insert("strength".into(), json!(s.min(100)));
                        }
                        C::AddAdjustment { op: "look", params }
                    } else {
                        let u = looks::load_user()
                            .into_iter()
                            .find(|u| u.name.eq_ignore_ascii_case(n))
                            .ok_or_else(|| no_such_look(n))?;
                        C::AddLook {
                            name: u.name,
                            steps: u.steps.into_iter().map(|s| (s.op.name, s.params)).collect(),
                        }
                    };
                    let label = d.layer(&cmd)?.unwrap_or_else(|| "Nothing changed".into());
                    Ok(vec![text(&format!(
                        "{id}: {label}. {} layers.",
                        d.layers().len()
                    ))])
                }
                "save" => {
                    let n = name()?;
                    let (_, d) = ws.doc(doc_id)?;
                    let steps = looks::look_steps(&d.stack());
                    if steps.is_empty() {
                        return Err(
                            "save: the image has no visible adjustment layers to save as a look"
                                .into(),
                        );
                    }
                    let count = steps.len();
                    let replaced = looks::has_user(n);
                    looks::save_user(looks::UserLook {
                        name: n.to_string(),
                        steps,
                    })?;
                    Ok(vec![text(&format!(
                        "Saved the look `{n}` ({count} adjustment{}).{}",
                        if count == 1 { "" } else { "s" },
                        if replaced {
                            " It replaced your earlier look of that name."
                        } else {
                            ""
                        }
                    ))])
                }
                "delete" => {
                    let n = name()?;
                    if looks::delete_user(n)? {
                        Ok(vec![text(&format!("Deleted the look `{n}`."))])
                    } else {
                        Err(format!("you have no look called `{n}`"))
                    }
                }
                other => Err(format!(
                    "unknown action `{other}`; one of list, apply, save, delete"
                )),
            }
        }
        "layer" => {
            use crate::engine::blend::BlendMode;
            use crate::engine::layers::LayerCmd as C;
            let (id, mut d) = ws.doc(doc_id)?;
            let action = a
                .get("action")
                .and_then(Value::as_str)
                .ok_or("give an action")?;
            if action == "add_lightroom_file" {
                // UX-157: a Lightroom preset as adjustment layers.
                let path = str_arg(a, "path")?;
                let bytes = formats::read_file(std::path::Path::new(path))
                    .map_err(|e| format!("cannot read {path}: {e}"))?;
                let preset =
                    formats::presets::parse_lightroom_xmp(&String::from_utf8_lossy(&bytes))
                        .map_err(|e| format!("{path}: {e}"))?;
                let stem = preset.name.clone().unwrap_or_else(|| {
                    std::path::Path::new(path)
                        .file_stem()
                        .map_or("Preset".to_string(), |s| s.to_string_lossy().into_owned())
                });
                let left = if preset.left_out.is_empty() {
                    String::new()
                } else {
                    format!(" Not applied: {}.", preset.left_out.join(", "))
                };
                if preset.layers.is_empty() {
                    return Ok(vec![text(&format!(
                        "{path} changes nothing Pixtorium applies, so no layer was added.{left}"
                    ))]);
                }
                let mut said = Vec::new();
                for (op, params) in &preset.layers {
                    d.layer(&C::AddAdjustment {
                        op,
                        params: params.clone(),
                    })?;
                    d.layer(&C::Rename(format!("{stem} ({op})")))?;
                    said.push(*op);
                }
                return Ok(vec![text(&format!(
                    "Added {} adjustment layer{} from the Lightroom preset {stem}: {}. Each can be changed or hidden in Layers.{left}",
                    said.len(),
                    if said.len() == 1 { "" } else { "s" },
                    said.join(", ")
                ))]);
            }
            if action == "add_levels_file" {
                // UX-156: a Photoshop levels preset as adjustment layers.
                let path = str_arg(a, "path")?;
                let bytes = formats::read_file(std::path::Path::new(path))
                    .map_err(|e| format!("cannot read {path}: {e}"))?;
                let sets =
                    formats::presets::parse_alv(&bytes).map_err(|e| format!("{path}: {e}"))?;
                if sets.is_empty() {
                    return Ok(vec![text(&format!(
                        "{path} holds only default levels (they change nothing), so no layer was added."
                    ))]);
                }
                let stem = std::path::Path::new(path)
                    .file_stem()
                    .map_or("Levels".to_string(), |s| s.to_string_lossy().into_owned());
                let mut said = Vec::new();
                for l in &sets {
                    let params = json!({
                        "channel": l.channel,
                        "in_black": l.in_black,
                        "in_white": l.in_white,
                        "gamma": l.gamma,
                        "out_black": l.out_black,
                        "out_white": l.out_white,
                    });
                    d.layer(&C::AddAdjustment {
                        op: "levels",
                        params: params.as_object().cloned().unwrap_or_default(),
                    })?;
                    d.layer(&C::Rename(format!("{stem} ({})", l.channel)))?;
                    said.push(l.channel);
                }
                return Ok(vec![text(&format!(
                    "Added {} levels adjustment layer{} from {stem}: {}. Each can be changed or hidden in Layers.",
                    sets.len(),
                    if sets.len() == 1 { "" } else { "s" },
                    said.join(", ")
                ))]);
            }
            if action == "add_curves_file" {
                // UX-153: a Photoshop curves preset as adjustment layers.
                let path = str_arg(a, "path")?;
                let bytes = formats::read_file(std::path::Path::new(path))
                    .map_err(|e| format!("cannot read {path}: {e}"))?;
                let curves =
                    formats::presets::parse_acv(&bytes).map_err(|e| format!("{path}: {e}"))?;
                if curves.is_empty() {
                    return Ok(vec![text(&format!(
                        "{path} holds only identity curves (they change nothing), so no layer was added."
                    ))]);
                }
                let stem = std::path::Path::new(path)
                    .file_stem()
                    .map_or("Curves".to_string(), |s| s.to_string_lossy().into_owned());
                let mut said = Vec::new();
                for c in &curves {
                    let params = json!({
                        "points": c.points.iter().map(|p| json!([p[0], p[1]])).collect::<Vec<_>>(),
                        "channel": c.channel,
                        "smooth": true,
                    });
                    d.layer(&C::AddAdjustment {
                        op: "curves",
                        params: params.as_object().cloned().unwrap_or_default(),
                    })?;
                    d.layer(&C::Rename(format!("{stem} ({})", c.channel)))?;
                    said.push(c.channel);
                }
                return Ok(vec![text(&format!(
                    "Added {} curves adjustment layer{} from {stem}: {}. Each can be changed or hidden in Layers.",
                    curves.len(),
                    if curves.len() == 1 { "" } else { "s" },
                    said.join(", ")
                ))]);
            }
            let index = || {
                a.get("index")
                    .and_then(Value::as_u64)
                    .map(|k| k as usize)
                    .ok_or_else(|| {
                        format!("{action}: give the layer's index (see the layers tool)")
                    })
            };
            let n = d.layers().len();
            // AS-51: where a text went, said back to the caller.
            let mut text_at: Option<String> = None;
            let cmd = match action {
                "new" => C::New,
                "duplicate" => C::Duplicate,
                // L-101: a group goes with its contents unless `contents`
                // is false (then only the group goes).
                "delete"
                    if d.stack().active_layer().is_group()
                        && a.get("contents").and_then(Value::as_bool) == Some(false) =>
                {
                    C::Ungroup
                }
                "delete" => C::Delete,
                "group" => C::Group,
                "ungroup" => {
                    if !d.stack().active_layer().is_group() {
                        return Err("ungroup: the active layer is not a group".into());
                    }
                    C::Ungroup
                }
                "fold" => {
                    let k = index()?;
                    if d.layers().get(k).is_none_or(|l| l.kind != "group") {
                        return Err(format!("fold: layer {k} is not a group"));
                    }
                    C::Fold(k)
                }
                // L-114: Image › Mode.
                "set_depth" => match a.get("bits").and_then(Value::as_u64) {
                    Some(8) => C::SetBits(crate::depth::Bits::B8),
                    Some(16) => C::SetBits(crate::depth::Bits::B16),
                    Some(32) => C::SetBits(crate::depth::Bits::B32),
                    _ => return Err("set_depth: give `bits`, 8, 16 or 32".into()),
                },
                // F-4: Image › Color profile › Convert to sRGB (a picture
                // operation, not a layer one).
                "convert_to_srgb" => {
                    let done = d.convert_to_srgb();
                    return Ok(vec![text(&match done {
                        Some(label) => format!("{label}: every layer is sRGB now."),
                        None => "The picture is sRGB already.".into(),
                    })]);
                }
                "move_up" => C::MoveUp,
                "move_down" => C::MoveDown,
                "merge_down" => C::MergeDown,
                "flatten" => C::Flatten,
                // L-19: Create / Release clipping mask.
                "clip" | "release_clip" => {
                    let on = d.stack().active_layer().clipped;
                    if on == (action == "clip") {
                        return Ok(vec![text(if on {
                            "The layer is already clipped."
                        } else {
                            "The layer is not clipped."
                        })]);
                    }
                    if d.stack().active == 0 {
                        return Err("clip: the bottom layer has nothing below to clip to".into());
                    }
                    C::Clip
                }
                // L-18: one lock of the active layer on or off.
                "lock" | "unlock" => {
                    let name = a.get("lock").and_then(Value::as_str).unwrap_or("all");
                    let k = crate::engine::layers::LockKind::parse(name).ok_or_else(|| {
                        format!("{action}: `lock` is alpha, pixels, position or all, not `{name}`")
                    })?;
                    let locks = d.stack().active_layer().lock;
                    // L-18: unlocking all turns off every lock that is on.
                    if action == "unlock" && k == crate::engine::layers::LockKind::All {
                        let on: Vec<_> = crate::engine::layers::LockKind::ALL
                            .into_iter()
                            .filter(|&k| locks.get(k))
                            .collect();
                        if on.is_empty() {
                            return Ok(vec![text("No lock was on.")]);
                        }
                        for &k in &on {
                            d.layer(&C::Lock(k))?;
                        }
                        let names: Vec<_> = on.iter().map(|k| k.title()).collect();
                        return Ok(vec![text(&format!(
                            "{id}: turned off {}.",
                            names.join(", ")
                        ))]);
                    }
                    let on = locks.get(k);
                    if on == (action == "lock") {
                        return Ok(vec![text(&format!(
                            "{} was already {}.",
                            k.title(),
                            if on { "on" } else { "off" }
                        ))]);
                    }
                    C::Lock(k)
                }
                "select" => C::Select(index()?),
                "show" | "hide" => {
                    let k = index()?;
                    let l = d
                        .layers()
                        .get(k)
                        .cloned()
                        .ok_or(format!("there is no layer {k} (layers are 0..{})", n - 1))?;
                    if l.visible == (action == "show") {
                        return Ok(vec![text(&format!(
                            "Layer {k} is already {}.",
                            if l.visible { "shown" } else { "hidden" }
                        ))]);
                    }
                    C::Toggle(k)
                }
                "rename" => {
                    let n = a
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or("rename: give a name")?;
                    if n.trim().is_empty() {
                        return Err("rename: the name is empty".into());
                    }
                    if n.chars().count() > MAX_NAME {
                        return Err(format!(
                            "rename: a layer's name is at most {MAX_NAME} characters"
                        ));
                    }
                    C::Rename(n.to_string())
                }
                "set_opacity" => C::Opacity(
                    a.get("opacity")
                        .and_then(Value::as_u64)
                        .ok_or("set_opacity: give opacity 0..100")?
                        .min(100) as u8,
                ),
                // L-131 to L-134: layer styles.
                "add_style" | "set_style" | "remove_style" => {
                    use crate::engine::styles::{LayerStyle, StyleKind};
                    let name = a.get("style").and_then(Value::as_str).ok_or_else(|| {
                        format!("{action}: give `style`, one of {}", style_names())
                    })?;
                    let kind = StyleKind::from_name(name).ok_or_else(|| {
                        format!("{action}: unknown style `{name}`; one of {}", style_names())
                    })?;
                    let have = d
                        .stack()
                        .active_layer()
                        .styles
                        .iter()
                        .find(|s| s.kind == kind)
                        .cloned();
                    match action {
                        "remove_style" => C::RemoveStyle(kind),
                        "add_style" => C::AddStyle(kind),
                        _ => {
                            let mut s = have.unwrap_or_else(|| LayerStyle::new(kind));
                            if let Some(set) = a.get("settings").and_then(Value::as_object) {
                                for (k, v) in set {
                                    if !kind.defaults().contains_key(k) {
                                        return Err(format!(
                                            "set_style: {name} has no setting `{k}`; it has {}",
                                            kind.defaults()
                                                .keys()
                                                .cloned()
                                                .collect::<Vec<_>>()
                                                .join(", ")
                                        ));
                                    }
                                    s.params.insert(k.clone(), v.clone());
                                }
                            }
                            if let Some(on) = a.get("enabled").and_then(Value::as_bool) {
                                s.enabled = on;
                            }
                            C::EditStyle(s)
                        }
                    }
                }
                "clear_styles" => C::ClearStyles,
                "set_blend" => {
                    let b = a
                        .get("blend")
                        .and_then(Value::as_str)
                        .ok_or("set_blend: give a blend mode")?;
                    C::Blend(BlendMode::from_name(b).ok_or_else(|| {
                        let all: Vec<_> = BlendMode::ALL.iter().map(|m| m.name()).collect();
                        format!("unknown blend mode `{b}`; one of {}", all.join(", "))
                    })?)
                }
                "add_adjustment" => {
                    let name = a
                        .get("operation")
                        .and_then(Value::as_str)
                        .ok_or("add_adjustment: give an operation")?;
                    if catalog::NOT_ADJUSTMENTS.contains(&name) {
                        let title = catalog::find(name).map_or(name, |o| o.title);
                        return Err(format!(
                            "{title} can't be an adjustment layer: it is slow and works on the picture itself. Use apply {name} instead."
                        ));
                    }
                    let (op, params, _) = catalog::resolve(
                        name,
                        &a.get("parameters")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default(),
                    )?;
                    C::AddAdjustment {
                        op: op.name,
                        params,
                    }
                }
                "set_adjustment" => C::SetAdjustment(
                    a.get("parameters")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default(),
                ),
                "add_mask" => C::MaskFromSelection,
                "delete_mask" => C::DeleteMask,
                "invert_mask" => C::InvertMask,
                "harden_mask" => C::HardenMask,
                "refine_mask" => C::RefineMask(
                    a.get("radius")
                        .and_then(Value::as_u64)
                        .unwrap_or(8)
                        .clamp(1, 64) as u8,
                ),
                "move" => {
                    let n =
                        |k: &str| num_arg(a, k, 0.0, -FAR_MOVE, FAR_MOVE).map(|v| v.round() as i64);
                    C::Offset(n("dx")?, n("dy")?)
                }
                // M-14: scale, turn and move about the content's center.
                "transform" => {
                    // A negative scale mirrors; its size is 1 % to 100 times.
                    let scale = |k: &str, or: f64| {
                        let v = num_arg(a, k, or, -100.0, 100.0)?;
                        if v.abs() < 0.01 {
                            return Err(format!(
                                "`{k}` must be from 0.01 to 100 (negative to mirror), not {v}"
                            ));
                        }
                        Ok::<f64, String>(v)
                    };
                    let s = scale("scale", 1.0)?;
                    let t = crate::ops::transform::Affine {
                        sx: scale("scale_x", s)?,
                        sy: scale("scale_y", s)?,
                        degrees: num_arg(a, "degrees", 0.0, -360.0, 360.0)?,
                        dx: num_arg(a, "dx", 0.0, -FAR_MOVE, FAR_MOVE)?,
                        dy: num_arg(a, "dy", 0.0, -FAR_MOVE, FAR_MOVE)?,
                    };
                    if !t.is_valid() {
                        return Err("transform: scale must not be 0".into());
                    }
                    C::Transform(t)
                }
                "add_text" | "set_text" => {
                    use crate::text::TextSpec;
                    let base = if action == "set_text" {
                        let l = d.layers();
                        let active = l.iter().find(|l| l.active).and_then(|l| l.text.clone());
                        let v = active.ok_or("set_text: the active layer is not a text layer")?;
                        TextSpec::from_json(&v, &TextSpec::default())?
                    } else {
                        let (w, h) = d.size();
                        TextSpec {
                            size: (h.min(w) as f32 / 10.0).clamp(12.0, 400.0),
                            x: (w / 20) as i32,
                            y: (h / 20) as i32,
                            ..TextSpec::default()
                        }
                    };
                    // AS-98: a size outside 4..2000 points is refused, not cut.
                    if let Some(n) = a.get("size") {
                        n.as_f64()
                            .filter(|n| (4.0..=2000.0).contains(n))
                            .ok_or(format!("size: give 4 to 2000 points, not {n}"))?;
                    }
                    let spec = TextSpec::from_json(&Value::Object(a.clone()), &base)?;
                    let mut said = where_text(spec.x, spec.y, d.size());
                    // UX-90 for agents too: say it before the person sees boxes.
                    let missing = crate::text::missing_letters(&spec.text, &spec.font);
                    if !missing.is_empty() {
                        let some: String = missing.iter().take(8).collect();
                        said.push_str(&format!(
                            " NOTE: this font has no letters for {some}: they show as empty boxes."
                        ));
                    }
                    if !crate::text::font_found(&spec.font) {
                        said.push_str(&format!(
                            " NOTE: no font called `{}` is installed, so the default font was used. Some that are: {}.",
                            spec.font,
                            crate::text::some_font_names(12).join(", ")
                        ));
                    }
                    text_at = Some(said);
                    if action == "add_text" {
                        C::NewText(spec)
                    } else {
                        C::SetText(spec)
                    }
                }
                "match_below" => C::MatchBelow(
                    a.get("strength")
                        .and_then(Value::as_u64)
                        .unwrap_or(80)
                        .min(100) as u8,
                ),
                other => return Err(format!("unknown action `{other}`")),
            };
            let had_selection = d.selection().is_some();
            let done = d.layer(&cmd)?;
            // M-11: the selection follows the pixels; gone with them off
            // the picture, that is said.
            if matches!(cmd, C::Transform(_) | C::Offset(..))
                && had_selection
                && d.selection().is_none()
            {
                text_at = Some(
                    "The selected pixels went off the picture, so nothing is selected now: operations would apply to the whole image.".into(),
                );
            }
            let layers = d.layers();
            let active = layers.iter().position(|l| l.active).unwrap_or(0);
            let what = match done {
                Some(label) => format!("{label}."),
                None if cmd.is_step() => "Nothing changed.".to_string(),
                None => "Done (not a history step).".to_string(),
            };
            Ok(vec![text(&format!(
                "{id}: {what} {} layer{}; active: {active} ({}).{}",
                layers.len(),
                if layers.len() == 1 { "" } else { "s" },
                layers[active].name,
                text_at.map(|t| format!(" {t}")).unwrap_or_default()
            ))])
        }
        "show_panel" => {
            let open = match a.get("operation").and_then(Value::as_str) {
                Some(name) => {
                    let (op, params, _) = catalog::resolve(
                        name,
                        &a.get("parameters")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default(),
                    )?;
                    // Checked now, so the user does not get a broken dialog;
                    // marks on the picture the user places in it (UX-429).
                    let marks = catalog::marks_missing(op.name, &params);
                    if !marks {
                        catalog::check(op, &params)?;
                    }
                    Some((op, params, marks))
                }
                None => None,
            };
            let panel = match (a.get("panel").and_then(Value::as_str), &open) {
                (Some(p), _) => Some(p),
                (None, Some(_)) => Some("operation"),
                (None, None) => None,
            };
            let tool = a.get("tool").and_then(Value::as_str);
            if panel.is_none() && tool.is_none() {
                return Err("give a panel, an operation or a tool".into());
            }
            let opened = open.as_ref().map(|(op, _, marks)| (op.title, *marks));
            ws.show_panel(panel, open.map(|(op, p, _)| (op, p)), tool)?;
            let mut said = Vec::new();
            if let Some((t, marks)) = opened {
                said.push(if marks {
                    format!(
                        "{t} is open in the Operation panel; the user places its marks on the picture there, then applies it."
                    )
                } else {
                    format!(
                        "{t} is open in the Operation panel with a live preview; the user can adjust and apply it."
                    )
                });
            } else if let Some(p) = panel {
                said.push(format!("The {p} panel is in front."));
            }
            if let Some(t) = tool {
                said.push(format!("The {t} tool is selected."));
            }
            Ok(vec![text(&said.join(" "))])
        }
        "image_info" => {
            let (id, d) = ws.doc(doc_id)?;
            let (img, sel) = (d.image(), d.selection());
            let bounds = sel.as_ref().and_then(catalog::mask_bounds);
            let info = json!({
                "image": id,
                "width": img.w, "height": img.h,
                "path": d.path().map(|p| p.display().to_string()),
                "unsaved_changes": d.dirty(),
                // AS-118: what made it and how much is selected.
                "selection": bounds.map(|r| json!({"x": r.x, "y": r.y, "width": r.w, "height": r.h,
                    "share": sel.as_ref().map(coverage_words),
                    "made_by": selection_made_by(&d.history()).map(step_name)})),
                "history": d.history(),
                "saved_selections": d.saved_selections(),
                "layers": d.layers().len(),
                "bits_per_channel": d.layers().iter().map(|l| l.bits).max().unwrap_or(8).max(8),
                "active_layer": d.layers().iter().position(|l| l.active),
                "whole_image": engine::stats(&img, None),
                // AS-133: brightness, color, noise, tilt, for questions.
                "measured": crate::assistant::measure::measure(&img),
                "inside_selection": sel.as_ref().map(|m| engine::stats(&img, Some(m))),
            });
            Ok(vec![text(
                &serde_json::to_string_pretty(&info).unwrap_or_default(),
            )])
        }
        "view_image" => {
            let (id, d) = ws.doc(doc_id)?;
            let ruler = a.get("ruler").and_then(Value::as_bool).unwrap_or(false);
            let (iw, ih) = d.size();
            // With the ruler, the preview is 1:1 where it fits (AS-10), so
            // preview positions are image coordinates.
            let max = a
                .get("max_size")
                .and_then(Value::as_u64)
                .unwrap_or(if ruler { iw.max(ih) as u64 } else { 1024 })
                .clamp(64, 2048) as usize;
            let show = a
                .get("show_selection")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let sel = d.selection();
            let mut img = match (&sel, show) {
                (Some(m), true) => engine::show_selection(&d.image(), m),
                _ => d.image(),
            };
            let (w, h) = d.size();
            let mut note = String::new();
            // The region as far as it is inside the picture (AS-20's check
            // asks for a grown area that may reach past the edges).
            let region = match rect_arg(a)? {
                Some(r) => Some(
                    crate::ops::transform::clamp_rect(r, w, h)
                        .ok_or("the region is outside the image")?,
                ),
                None => None,
            };
            if let Some(r) = region {
                img = img.crop(r);
                note = format!(" (region x={} y={} {}x{})", r.x, r.y, r.w, r.h);
            }
            let mut t = engine::thumbnail(&img, max);
            let scale = img.w as f64 / t.w as f64;
            let origin = region.map_or((0, 0), |r| (r.x, r.y));
            // AS-10: a coordinate ruler, so the model can point in image
            // pixels.
            let mut ruled = String::new();
            if ruler {
                let step = ruler_step(img.w.max(img.h));
                draw_ruler(&mut t, scale, origin, step);
                ruled = format!(
                    " Ruler: lines every {step} image pixels, labeled with their image coordinates (x along the top, y down the left); each cell is named at its center (A1 top left, columns are letters, rows numbers): select {{shape: object, cells: [\"F2\", ...]}} takes the names of the cells a thing covers. Coordinates you pass to tools are image pixels: read them from the labels, never from the preview's own pixel positions."
                );
            }
            let png = formats::encode(&t, Format::Png).map_err(|e| e.to_string())?;
            let dimmed = if sel.is_some() && show {
                " Outside the selection is dimmed; its edge is yellow."
            } else {
                ""
            };
            Ok(vec![
                json!({"type": "image", "data": base64(&png), "mimeType": "image/png"}),
                text(&format!(
                    "\"{id}\": {w} x {h} pixels{note}, shown at {} x {} (1 preview pixel = {scale:.2} image pixels).{dimmed}{ruled}",
                    t.w, t.h
                )),
            ])
        }
        "generate_material" => {
            // AS-30, AS-33: the area around the selection and the mask,
            // for a picture model.
            let (id, d) = ws.doc(doc_id)?;
            let sel = d.selection().ok_or(
                "generate: select where to generate first (select subject, object, a rectangle, or all)",
            )?;
            let (w, h) = d.size();
            let b = catalog::mask_bounds(&sel).ok_or("generate: the selection is empty")?;
            // AS-90: the whole picture, for a new border to continue it.
            let r = if a.get("whole").and_then(Value::as_bool).unwrap_or(false) {
                Rect { x: 0, y: 0, w, h }
            } else {
                generate_area(b, w, h)
            };
            let area = crate::ops::transform::clip(&d.image(), r).ok_or("the area is empty")?;
            let mut mask_img = Image::new(r.w, r.h, [0, 0, 0]);
            for y in 0..r.h {
                for x in 0..r.w {
                    let v = sel.data[(r.y + y) * w + r.x + x];
                    mask_img.set(x, y, [v, v, v]);
                }
            }
            // The model sees 512 to 1024 pixels across: a small area is
            // scaled up so it has room for detail, and scaled back on
            // placing (AS-30).
            let long = r.w.max(r.h) as f64;
            let k = if long > 1024.0 {
                1024.0 / long
            } else if long < 512.0 {
                512.0 / long
            } else {
                1.0
            };
            // Sides in multiples of 16: picture models round to them, and a
            // picture that came back 848 tall for 838 sent was stretched
            // on placing, showing as a ghosted band (AS-90).
            let to16 = |v: f64| ((v / 16.0).round() as usize * 16).max(16);
            let (sw, sh) = (to16(r.w as f64 * k), to16(r.h as f64 * k));
            let (area, mask_img) = if (sw, sh) != (r.w, r.h) {
                (
                    crate::ops::transform::resize(&area, sw, sh),
                    crate::ops::transform::resize(&mask_img, sw, sh),
                )
            } else {
                (area, mask_img)
            };
            // AS-90: a new border is shown as the gray the instruction names.
            let area = if a.get("whole").and_then(Value::as_bool).unwrap_or(false) {
                crate::assistant::generative::prefill_border(&area, &mask_img)
            } else {
                area
            };
            let png = |i: &Image| formats::encode(i, Format::Png).map_err(|e| e.to_string());
            let prompt = a.get("prompt").and_then(Value::as_str).unwrap_or("");
            Ok(vec![
                json!({"type": "image", "data": base64(&png(&area)?), "mimeType": "image/png"}),
                json!({"type": "image", "data": base64(&png(&mask_img)?), "mimeType": "image/png"}),
                text(&json!({
                    "image": id, "prompt": prompt,
                    "x": r.x, "y": r.y, "width": r.w, "height": r.h,
                    "sent_width": area.w, "sent_height": area.h,
                    "note": "The first picture is the area, the second the mask (white = generate here). Place the result with generate_place at x, y, width, height."
                }).to_string()),
            ])
        }
        "generate_place" => {
            let r = rect_arg(a)?.ok_or("give x, y, width and height (from generate_material)")?;
            size_within_limits(r.w as i64, r.h as i64)?;
            let data = str_arg(a, "png")?;
            let bytes = crate::assistant::picture::decode_base64(data)
                .ok_or("png: expected base64 picture data")?;
            let (img, alpha) = formats::load_bytes_rgba(&bytes, None)
                .map_err(|e| format!("the picture could not be read: {e}"))?;
            let alpha = alpha.unwrap_or_else(|| crate::core::Mask::full(img.w, img.h));
            // The model's picture, at the area's size.
            let (img, alpha) = if (img.w, img.h) != (r.w, r.h) {
                let mut am = Image::new(alpha.w, alpha.h, [0; 3]);
                for (p, &v) in am.px.iter_mut().zip(&alpha.data) {
                    *p = [v, v, v];
                }
                let am = crate::ops::transform::resize(&am, r.w, r.h);
                (
                    crate::ops::transform::resize(&img, r.w, r.h),
                    crate::core::Mask {
                        w: r.w,
                        h: r.h,
                        data: am.px.iter().map(|p| p[0]).collect(),
                    },
                )
            } else {
                (img, alpha)
            };
            let prompt = a
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("picture")
                .to_string();
            let (id, mut d) = ws.doc(doc_id)?;
            // RE-3: an area the model saw scaled down gets the fine texture
            // of the photo around the selection.
            let long = r.w.max(r.h) as f64;
            let mut grain_note = "";
            let img = match (
                a.get("match_grain")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                d.selection(),
            ) {
                (true, Some(sel)) if crate::assistant::generative::grain_applies(&r) => {
                    let (w, _) = d.size();
                    let orig =
                        crate::ops::transform::clip(&d.image(), r).ok_or("the area is empty")?;
                    let mut hole = crate::core::Mask::empty(r.w, r.h);
                    for y in 0..r.h {
                        for x in 0..r.w {
                            hole.data[y * r.w + x] = sel.data[(r.y + y) * w + r.x + x];
                        }
                    }
                    grain_note = " The photo's grain was matched.";
                    crate::assistant::generative::match_grain(
                        &orig,
                        &img,
                        &hole,
                        (1024.0 / long) as f32,
                    )
                }
                _ => img,
            };
            let label = d
                .layer(&crate::engine::layers::LayerCmd::Place {
                    img,
                    alpha,
                    at: (r.x, r.y),
                    prompt,
                })?
                .unwrap_or_else(|| "Generate".into());
            Ok(vec![text(&format!(
                "{label}: a new layer on \"{id}\", masked by the selection, {}x{} at ({}, {}). Use view_image to check it; undo or delete the layer to revert.{grain_note}",
                r.w, r.h, r.x, r.y
            ))])
        }
        #[cfg(not(target_arch = "wasm32"))]
        "find" => {
            use crate::ai::florence::{Task, ask, pick, place_in};
            let words = str_arg(a, "words")?;
            let (id, d) = ws.doc(doc_id)?;
            let img = d.image();
            let found = ask(&img, Task::Ground(words))?.found;
            let chosen = pick(&found, place_in(words), img.w, img.h);
            if chosen.is_empty() {
                return Ok(vec![text(&format!(
                    "Nothing found for \"{words}\" in \"{id}\"."
                ))]);
            }
            let lines: Vec<String> = chosen.iter().map(found_line).collect();
            Ok(vec![text(&format!(
                "Found in \"{id}\" ({} x {}):\n{}",
                img.w,
                img.h,
                lines.join("\n")
            ))])
        }
        // OM-5: the text in the picture, line by line.
        #[cfg(not(target_arch = "wasm32"))]
        "read_text" => {
            let (id, d) = ws.doc(doc_id)?;
            let img = d.image();
            let lines = crate::ai::ocr::read(&img)?;
            if lines.is_empty() {
                return Ok(vec![text(&format!("No text found in \"{id}\"."))]);
            }
            let rows: Vec<String> = lines
                .iter()
                .map(|l| {
                    let [x, y, w, h] = l.bounds();
                    format!("{} [{x}, {y}, {w}, {h}]", l.text)
                })
                .collect();
            Ok(vec![text(&format!(
                "Text in \"{id}\" ({} x {}), each line with its box [x, y, width, height]:\n{}",
                img.w,
                img.h,
                rows.join("\n")
            ))])
        }
        #[cfg(not(target_arch = "wasm32"))]
        "describe" => {
            use crate::ai::florence::{Task, ask};
            let (_, d) = ws.doc(doc_id)?;
            let img = d.image();
            let task = match a.get("detail").and_then(Value::as_str) {
                None | Some("brief") => Task::Caption,
                Some("detailed") => Task::Detailed,
                Some("paragraph") => Task::Paragraph,
                Some(o) => return Err(format!("detail: brief, detailed or paragraph, not {o}")),
            };
            let mut out = ask(&img, task)?.text;
            if a.get("objects").and_then(Value::as_bool) == Some(true) {
                let objects = ask(&img, Task::Objects)?.found;
                out.push_str(&format!("\nThings in it ({} x {}):", img.w, img.h));
                for f in &objects {
                    out.push('\n');
                    out.push_str(&found_line(f));
                }
            }
            Ok(vec![text(&out)])
        }
        "pick_color" => {
            let (_, d) = ws.doc(doc_id)?;
            let (x, y) = (int_arg(a, "x")?, int_arg(a, "y")?);
            let c = engine::pixel(&d.image(), x.max(0) as usize, y.max(0) as usize)
                .filter(|_| x >= 0 && y >= 0)
                .ok_or("the point is outside the image")?;
            Ok(vec![text(&format!(
                "{} (r={}, g={}, b={})",
                catalog::to_hex(c),
                c[0],
                c[1],
                c[2]
            ))])
        }
        "apply" => {
            let empty = Map::new();
            let parameters = match a.get("parameters") {
                None | Some(Value::Null) => &empty,
                Some(Value::Object(p)) => p,
                Some(v) => {
                    return Err(format!(
                        "`parameters` is an object of names and values, like {{\"radius\": 4}}, not {v}"
                    ));
                }
            };
            // Old names run their successors (commands-audit.md, C-7).
            let (o, resolved, renamed) = catalog::resolve(str_arg(a, "operation")?, parameters)?;
            let (op, params) = (o.name, &resolved);
            let mut images = catalog::Images::new();
            for r in catalog::image_refs(o, params) {
                let img = ws
                    .image(&r)
                    .ok_or(format!("no open image `{r}`; use list_images"))?;
                images.insert(r, img.clone());
            }
            let (id, mut d) = ws.doc(doc_id)?;
            let before = d.size();
            // AS-116: `target: whole` clears a selection left from before
            // first (a step of its own), so it cannot hold the edit in.
            let cleared = match a.get("target").and_then(Value::as_str) {
                None | Some("selection") => "",
                Some("whole") if d.selection().is_some() => {
                    d.set_selection("Deselect", None);
                    " The selection was cleared first (target whole)."
                }
                Some("whole") => "",
                Some(t) => {
                    return Err(format!(
                        "`target` is \"whole\" or \"selection\", not \"{t}\""
                    ));
                }
            };
            // AS-63: an agent's crop larger than the picture is almost always
            // a mistake ("a 1080 square" of a 477 x 567 picture), and the
            // panel is where the canvas is grown on purpose.
            if op == "crop" {
                let num = |k: &str| params.get(k).and_then(Value::as_i64).unwrap_or(0);
                let (cw, ch) = (num("width"), num("height"));
                let angle = params.get("angle").and_then(Value::as_f64).unwrap_or(0.0);
                if angle == 0.0 && (cw > before.0 as i64 || ch > before.1 as i64) {
                    let side = before.0.min(before.1);
                    return Err(format!(
                        "crop: {cw} x {ch} does not fit inside the {} x {} picture, so it would only add empty canvas. Choose a size inside it (the biggest square is {side} x {side}), or resize the picture first. Add border grows the canvas on purpose.",
                        before.0, before.1
                    ));
                }
            }
            // The Operation panel's Blend: `blend` (a mode's name) and
            // `opacity` (0..100), as recorded macros replay it.
            let mix = crate::engine::blend::Mix {
                mode: match a.get("blend").and_then(Value::as_str) {
                    Some(b) => crate::engine::blend::BlendMode::ALL
                        .into_iter()
                        .find(|m| m.name().eq_ignore_ascii_case(b))
                        .ok_or_else(|| format!("apply: unknown blend mode `{b}`"))?,
                    None => crate::engine::blend::BlendMode::Normal,
                },
                opacity: opt_int(a, "opacity", 0, 100)?.map_or(100, |o| o as u8),
            };
            // AS-134: the editor looks at the picture before and after, and
            // the reply says what the operation fixed, left or made.
            let was = crate::assistant::measure::problems(&d.image());
            let label = d.apply(op, params, &images, mix)?;
            let looked = crate::assistant::measure::after_line(
                &was,
                &crate::assistant::measure::problems(&d.image()),
            );
            // AS-114: which selection, and how much of the picture: the
            // reply is checked against it.
            let scope = match d.selection() {
                Some(m) => {
                    let made = selection_made_by(&d.history())
                        .map_or(String::new(), |s| format!("{}, ", step_name(s)));
                    format!("the selection ({made}{})", coverage_words(&m))
                }
                None => "the whole image".to_string(),
            };
            // AS-60: with layers, an operation changes the active one only.
            let layers = d.layers();
            let scope = match layers.iter().find(|l| l.active) {
                // (Geometry changes every layer together, L-80.)
                Some(l) if layers.len() > 1 && o.reach == catalog::Reach::Pixels => {
                    format!("{scope}, on the active layer \"{}\" only", l.name)
                }
                _ => scope.to_string(),
            };
            let renamed = renamed.map_or(String::new(), |n| format!(" ({n}.)"));
            let (nw, nh) = d.size();
            Ok(vec![text(&format!(
                "Applied {label} to {scope} of \"{id}\" (now {nw} x {nh}).{renamed}{cleared}{looked} Use view_image to check it, undo to revert."
            ))])
        }
        "select" => {
            // Cells, a box or points mean an object.
            let shape = match a.get("shape").and_then(Value::as_str) {
                Some(s) => s,
                None if a.get("cells").is_some() || a.get("box").is_some() => "object",
                None => return Err("missing `shape`".into()),
            };
            let how = match a.get("mode").and_then(Value::as_str) {
                None => Combine::Replace,
                Some(s) => {
                    Combine::parse(s).ok_or("mode must be replace, add, subtract or intersect")?
                }
            };
            let feather = opt_int(a, "feather", 0, 500)?.unwrap_or(0) as usize;
            let (id, mut d) = ws.doc(doc_id)?;
            let (w, h) = d.size();
            // Subtracting from or intersecting with no selection changes
            // nothing (spec/Selection.agda); only a selection that comes to
            // no pixel is warned of.
            let meant = d.selection().is_some() || matches!(how, Combine::Replace | Combine::Add);
            let (label, new) = match shape {
                "all" | "none" => (
                    if shape == "all" {
                        "Select all"
                    } else {
                        "Deselect"
                    }
                    .to_string(),
                    None,
                ),
                "invert" => (
                    "Invert selection".to_string(),
                    workspace::invert(d.selection()),
                ),
                "rectangle" | "ellipse" => {
                    // Partly outside the picture is cut to it; wholly
                    // outside selects nothing and is refused.
                    let (x, y, rw, rh) = shape_rect(a)?;
                    if x >= w as i64 || y >= h as i64 || x + rw <= 0 || y + rh <= 0 {
                        return Err(format!(
                            "the {shape} at x={x} y={y} {rw}x{rh} is outside the picture ({w} x {h}), so it would select nothing"
                        ));
                    }
                    let m = if shape == "rectangle" {
                        workspace::rect_mask_at(w, h, x, y, rw, rh)
                    } else {
                        workspace::ellipse_mask_at(w, h, x, y, rw, rh)
                    };
                    (
                        format!("Select {shape}"),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                "polygon" => {
                    let pts: Vec<(i32, i32)> = a
                        .get("points")
                        .and_then(Value::as_array)
                        .ok_or("give points: [[x, y], ...]")?
                        .iter()
                        .filter_map(|p| {
                            Some((p.get(0)?.as_i64()? as i32, p.get(1)?.as_i64()? as i32))
                        })
                        .collect();
                    if pts.len() < 3 {
                        return Err("a polygon needs at least 3 points".into());
                    }
                    let m = workspace::polygon_mask(w, h, &pts);
                    (
                        "Select polygon".to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                "color" => {
                    let (x, y) = (int_arg(a, "x")?, int_arg(a, "y")?);
                    if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
                        return Err("the point is outside the image".into());
                    }
                    let tol = a
                        .get("tolerance")
                        .and_then(Value::as_i64)
                        .unwrap_or(32)
                        .clamp(1, 255) as i32;
                    let contiguous = a.get("contiguous").and_then(Value::as_bool).unwrap_or(true);
                    let m = workspace::color_mask(
                        &d.image(),
                        (x as usize, y as usize),
                        tol,
                        contiguous,
                    );
                    (
                        "Select similar color".to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                "expand" | "contract" | "smooth" | "border" => {
                    // UX-148: Select › Modify.
                    let cur = d
                        .selection()
                        .ok_or_else(|| format!("{shape}: make a selection first"))?;
                    let amount = a
                        .get("amount")
                        .and_then(Value::as_u64)
                        .unwrap_or(4)
                        .clamp(1, 100) as usize;
                    let how = engine::Modify::parse(shape).expect("matched above");
                    (how.label(amount), workspace::modify(Some(cur), how, amount))
                }
                "color_range" => {
                    // UX-150: by closeness to a color, over the whole picture.
                    let img = d.image();
                    let color = match a.get("color").and_then(Value::as_str) {
                        Some(hex) => crate::engine::catalog::parse_color(hex)
                            .ok_or("color: give #rrggbb, or x and y to sample")?,
                        None => {
                            let (x, y) = (int_arg(a, "x")?, int_arg(a, "y")?);
                            if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
                                return Err("the point is outside the image".into());
                            }
                            img.get(x as usize, y as usize)
                        }
                    };
                    let fuzz = a
                        .get("fuzziness")
                        .and_then(Value::as_i64)
                        .unwrap_or(40)
                        .clamp(1, 255) as i32;
                    let m = workspace::color_range_mask(&img, color, fuzz);
                    (
                        "Select color range".to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                "linear_gradient" | "radial_gradient" => {
                    // UX-306: the area a graduated or radial filter covers, soft.
                    let num = |k: &str, d: f64, lo: f64, hi: f64| -> Result<f32, String> {
                        match a.get(k) {
                            None | Some(Value::Null) => Ok(d as f32),
                            Some(v) => v
                                .as_f64()
                                .map(|v| v.clamp(lo, hi) as f32)
                                .ok_or_else(|| format!("{shape}: {k} is a number")),
                        }
                    };
                    let radial = shape == "radial_gradient";
                    let g = engine::workspace::Gradient {
                        radial,
                        position: num("position", 50.0, 0.0, 100.0)?,
                        angle: num("angle", 0.0, -360.0, 360.0)?,
                        feather: num("feather_percent", 50.0, 0.0, 100.0)?,
                        x: num("center_x", 50.0, 0.0, 100.0)?,
                        y: num("center_y", 50.0, 0.0, 100.0)?,
                        width: num("oval_width", 60.0, 1.0, 200.0)?,
                        height: num("oval_height", 60.0, 1.0, 200.0)?,
                        invert: a.get("invert").and_then(Value::as_bool).unwrap_or(false),
                    };
                    let m = workspace::gradient_mask(w, h, &g);
                    (
                        if radial {
                            "Select radial gradient"
                        } else {
                            "Select gradient"
                        }
                        .to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                "save" => {
                    // UX-151: keep the selection under a name; no history step.
                    let name = str_arg(a, "name")?.trim().to_string();
                    if name.is_empty() {
                        return Err("save: give a name".into());
                    }
                    d.save_selection(&name)
                        .map_err(|e| format!("save: {e}; make a selection first"))?;
                    return Ok(vec![text(&format!(
                        "Saved the selection of \"{id}\" as \"{name}\"; load it with select {{shape: load, name: \"{name}\"}}. Kept: {}.",
                        d.saved_selections().join(", ")
                    ))]);
                }
                "load" => {
                    let name = str_arg(a, "name")?.trim().to_string();
                    let kept = d.saved_selections();
                    let m = d.load_selection(&name).ok_or_else(|| {
                        if kept.is_empty() {
                            "load: no saved selections; save one first with select {shape: save, name}".to_string()
                        } else {
                            format!("load: no saved selection \"{name}\"; kept: {}", kept.join(", "))
                        }
                    })?;
                    (
                        format!("Load selection {name}"),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                "refine" => {
                    let cur = d.selection().ok_or("refine: make a selection first")?;
                    let r = a
                        .get("radius")
                        .and_then(Value::as_u64)
                        .unwrap_or(8)
                        .clamp(1, 64) as usize;
                    let refined = crate::ops::develop::guided::refine_mask(&d.image(), &cur, r);
                    ("Refine edge".to_string(), Some(refined))
                }
                "sky" => {
                    let m = crate::ops::develop::sky::sky_mask(&d.image())?;
                    (
                        "Select sky".to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                #[cfg(not(target_arch = "wasm32"))]
                "subject" => {
                    let fine = a
                        .get("fine_edges")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let m = crate::ai::subject_mask_choice(&d.image(), fine)?;
                    (
                        "Select subject".to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                #[cfg(not(target_arch = "wasm32"))]
                "object" => {
                    let pts = |key: &str, on: bool| -> Vec<(f32, f32, bool)> {
                        a.get(key)
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(|p| {
                                Some((p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32, on))
                            })
                            .collect()
                    };
                    let mut all = pts("points", true);
                    // A box: [x, y, width, height] around the object.
                    let boxed = match a.get("box").and_then(Value::as_array) {
                        Some(b) if b.len() == 4 => {
                            let n = |i: usize| {
                                b[i].as_f64()
                                    .filter(|v| v.is_finite())
                                    .ok_or("box: give [x, y, width, height] as numbers")
                            };
                            let (x, y, bw, bh) = (n(0)?, n(1)?, n(2)?, n(3)?);
                            if bw < 1.0 || bh < 1.0 {
                                return Err("box: width and height must be at least 1".into());
                            }
                            // Within the picture; one wholly outside is refused.
                            let (x0, y0) = (x.max(0.0), y.max(0.0));
                            let (x1, y1) = ((x + bw).min(w as f64), (y + bh).min(h as f64));
                            if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
                                return Err(format!(
                                    "box: [{x}, {y}, {bw}, {bh}] is outside the picture ({w} x {h})"
                                ));
                            }
                            let (x0, y0) = (x0.round() as usize, y0.round() as usize);
                            Some(Rect {
                                x: x0.min(w - 1),
                                y: y0.min(h - 1),
                                w: ((x1.round() as usize).saturating_sub(x0))
                                    .clamp(1, w - x0.min(w - 1)),
                                h: ((y1.round() as usize).saturating_sub(y0))
                                    .clamp(1, h - y0.min(h - 1)),
                            })
                        }
                        Some(_) => return Err("box: give [x, y, width, height]".into()),
                        None => None,
                    };
                    let boxed = match a.get("cells").and_then(Value::as_array) {
                        Some(c) => {
                            let names: Vec<String> = c
                                .iter()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect();
                            Some(cells_box(&names, ruler_step(w.max(h)), w, h)?)
                        }
                        None => boxed,
                    };
                    if all.is_empty() && boxed.is_none() {
                        return Err(
                            "object: give the ruler cells it covers (cells: [\"F2\", ...]), a box [x, y, width, height] around it, or points on it: [[x, y], ...]"
                                .into(),
                        );
                    }
                    all.extend(pts("exclude", false));
                    let m = crate::ai::object_mask(&d.image(), &all, boxed)?;
                    (
                        "Select object".to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                // OM-2: what the words name.
                #[cfg(not(target_arch = "wasm32"))]
                "words" => {
                    let words = a.get("words").and_then(Value::as_str).ok_or(
                        "words: say what to select, like \"the sky\" or \"the person on the left\"",
                    )?;
                    let m = crate::ai::florence::words_mask(&d.image(), words)?;
                    (
                        format!("Select {words}"),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                // OM-5: every line of text.
                #[cfg(not(target_arch = "wasm32"))]
                "text" => {
                    let m = crate::ai::ocr::text_mask(&d.image())?;
                    (
                        "Select all text".to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                // #617: the face of every person.
                #[cfg(not(target_arch = "wasm32"))]
                "faces" => {
                    let m = crate::ai::faces::faces_mask(&d.image())?;
                    (
                        "Select all faces".to_string(),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                // OM-3: a part of every person.
                #[cfg(not(target_arch = "wasm32"))]
                "person_part" => {
                    use crate::ai::parts::Part;
                    let name = a.get("part").and_then(Value::as_str).unwrap_or("person");
                    let part = Part::from_id(name).ok_or_else(|| {
                        let all: Vec<&str> = Part::ALL.iter().map(|p| p.id()).collect();
                        format!("part: one of {}", all.join(", "))
                    })?;
                    let m = crate::ai::parts::part_mask(&d.image(), part)?;
                    (
                        format!("Select {}", part.title().to_lowercase()),
                        workspace::combine(d.selection(), m, how, feather),
                    )
                }
                #[cfg(target_arch = "wasm32")]
                "subject" | "object" | "words" | "person_part" | "text" | "faces" => {
                    return Err(format!(
                        "selecting the {shape} needs the desktop app (it runs a model on this computer)"
                    ));
                }
                other => return Err(format!("unknown shape {other:?}")),
            };
            d.set_selection(&label, new);
            let sel = d.selection();
            let msg = match sel
                .as_ref()
                .and_then(|m| catalog::mask_bounds(m).map(|r| (m, r)))
            {
                Some((m, r)) => format!(
                    "Selection on \"{id}\": bounds x={} y={} {}x{}, {}.",
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    coverage_words(m)
                ),
                None if meant && !matches!(shape, "all" | "none" | "invert") => {
                    // The spec (spec/Selection.agda): a result with no pixel
                    // selected deselects; said first, so an agent does not
                    // apply to the whole image thinking it has an area.
                    format!(
                        "No pixels are selected, so there is no selection on \"{id}\" now: operations would apply to the whole image. Select an area again before an operation meant for one."
                    )
                }
                None => {
                    let hint = if shape == "all" && how == Combine::Subtract {
                        // AS-48: everything minus anything is nothing.
                        " (Subtracting all leaves nothing. To select everything but an area: select the area, then select shape invert.)"
                    } else {
                        ""
                    };
                    format!(
                        "Nothing is selected on \"{id}\": operations apply to the whole image.{hint}"
                    )
                }
            };
            let mut out = vec![text(&msg)];
            // AS-11: a selection a model found shows itself, so the caller
            // sees what it got without a second call.
            if matches!(
                shape,
                "object" | "subject" | "color" | "sky" | "words" | "person_part" | "text" | "faces"
            ) && let Some((m, r)) = sel
                .as_ref()
                .and_then(|m| catalog::mask_bounds(m).map(|r| (m, r)))
            {
                let shown = engine::show_selection(&d.image(), m);
                let area = generate_area(r, w, h);
                if let Some(crop) = crate::ops::transform::clip(&shown, area) {
                    let t = engine::thumbnail(&crop, 512);
                    if let Ok(png) = formats::encode(&t, Format::Png) {
                        out.push(
                            json!({"type": "image", "data": base64(&png), "mimeType": "image/png"}),
                        );
                        out.push(text(&format!(
                            "The selection, dimmed outside (region x={} y={} {}x{}). If it is not the thing, select again.",
                            area.x, area.y, area.w, area.h
                        )));
                    }
                }
            }
            Ok(out)
        }
        "split_channels" => {
            use crate::ops::fx::texture_fill::channels::{ChannelModel, split};
            let (model, names) = match a.get("model").and_then(Value::as_str).unwrap_or("rgb") {
                "hsv" => (ChannelModel::Hsv, ["hue", "saturation", "value"]),
                "cmy" => (ChannelModel::Cmy, ["cyan", "magenta", "yellow"]),
                "rgb" => (ChannelModel::Rgb, ["red", "green", "blue"]),
                other => return Err(format!("model {other:?}: use rgb, hsv or cmy")),
            };
            let (id, d) = ws.doc(doc_id)?;
            let parts = split(&d.image(), model);
            let base = d.path();
            drop(d);
            let mut ids = Vec::new();
            for (img, n) in parts.into_iter().zip(names) {
                let path = base.as_ref().map(|p| {
                    p.with_file_name(format!(
                        "{}-{n}.png",
                        p.file_stem()
                            .map(|s| s.to_string_lossy())
                            .unwrap_or_default()
                    ))
                });
                ids.push(format!("{n}: \"{}\"", ws.add(img, path)));
            }
            ws.set_current(&id);
            Ok(vec![text(&format!(
                "Split \"{id}\" into grayscale images {}. Edit them, then combine_channels to rebuild.",
                ids.join(", ")
            ))])
        }
        "undo" | "redo" => {
            let mut steps = opt_int(a, "steps", 1, i64::MAX)?.unwrap_or(1).min(100);
            let (id, mut d) = ws.doc(doc_id)?;
            // AS-115: back to before a step named as the History names it;
            // the editor counts, so "take the warmth back" never undoes
            // the wrong step.
            if name == "undo"
                && let Some(to) = a.get("to").and_then(Value::as_str)
            {
                let history = d.history();
                let want = to.trim().to_lowercase();
                let Some(at) = history
                    .iter()
                    .rposition(|s| s.to_lowercase().contains(&want))
                else {
                    return Err(format!(
                        "no step called \"{to}\" in the History of \"{id}\"; its steps, oldest first: {}",
                        if history.is_empty() {
                            "none".to_string()
                        } else {
                            history.join("; ")
                        }
                    ));
                };
                steps = (history.len() - at) as i64;
            }
            let mut done = Vec::new();
            for _ in 0..steps {
                match if name == "undo" { d.undo() } else { d.redo() } {
                    Some(l) => done.push(l),
                    None => break,
                }
            }
            if done.is_empty() {
                return Err(format!("nothing to {name}"));
            }
            Ok(vec![text(&format!(
                "{} on \"{id}\": {}",
                if name == "undo" { "Undid" } else { "Redid" },
                done.join("; ")
            ))])
        }
        "save_image" => {
            let (id, mut d) = ws.doc(doc_id)?;
            let path = match a.get("path").and_then(Value::as_str) {
                #[cfg(not(target_arch = "wasm32"))]
                Some(p) => {
                    let near = d
                        .path()
                        .and_then(|f| f.parent().map(std::path::Path::to_path_buf));
                    written_path(p, near.as_deref(), "path")?
                }
                #[cfg(target_arch = "wasm32")]
                Some(p) => PathBuf::from(p),
                None => d.path().ok_or("give a path to save to")?,
            };
            let layered = formats::is_layered_path(&path);
            let format = Format::from_path(&path);
            if format.is_none() && !layered {
                return Err(format!(
                    "unknown file type; use .ora (keeps layers), {}",
                    saved_extensions()
                ));
            }
            if path.exists()
                && d.path().as_deref() != Some(path.as_path())
                && !a.get("overwrite").and_then(Value::as_bool).unwrap_or(false)
            {
                return Err(format!(
                    "{} exists; pass overwrite: true to replace it",
                    path.display()
                ));
            }
            let stack = d.stack();
            let quality = opt_int(a, "quality", 1, 100)?.map(|q| q as u8);
            let long_side = opt_int(a, "long_side", 1, i64::MAX)?.unwrap_or(0) as usize;
            let strip = a
                .get("strip_metadata")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(v) = a.get("strip_location")
                && !v.is_boolean()
                && !v.is_null()
            {
                return Err(format!("strip_location: true or false, not {v}"));
            }
            let sharpen = match a.get("sharpen").and_then(Value::as_str) {
                None | Some("none") => 0u8,
                Some("low") => 1,
                Some("standard") => 2,
                Some("high") => 3,
                Some(other) => {
                    return Err(format!(
                        "sharpen: `{other}` is not one of none, low, standard, high"
                    ));
                }
            };
            let mark = match a.get("watermark") {
                None | Some(Value::Null) => None,
                Some(w) => Some(parse_watermark(w)?),
            };
            let fit = match a.get("fit_for") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let name = v.as_str().unwrap_or("");
                    let i = FIT_FOR.iter().position(|n| *n == name).ok_or_else(|| {
                        format!("fit_for: `{v}` is not one of {}", FIT_FOR.join(", "))
                    })?;
                    if long_side > 0 {
                        return Err("fit_for gives the copy's size; leave long_side out".into());
                    }
                    if format.is_none() {
                        return Err("fit_for: only on a copy for sharing (.png, .jpg, .webp, ...); an .ora file keeps the layers as they are".into());
                    }
                    let (_, w, h, _) = crate::ui::crop::FITS[i];
                    Some((name, (w, h)))
                }
            };
            let max_kb = opt_int(a, "max_kb", 5, 50_000)?;
            if max_kb.is_some() && long_side > 0 {
                return Err("max_kb sets the size itself; leave long_side out".into());
            }
            let exported = format.is_some()
                && (quality.is_some()
                    || max_kb.is_some()
                    || a.get("strip_location").and_then(Value::as_bool) == Some(true)
                    || long_side > 0
                    || strip
                    || sharpen > 0
                    || mark.is_some()
                    || fit.is_some());
            if mark.is_some() && format.is_none() {
                return Err("watermark: only on a copy for sharing (.png, .jpg, .webp, ...); an .ora file keeps the layers as they are".into());
            }
            // What a size limit (max_kb) made of the copy, to say it.
            let mut size_said = String::new();
            let mut eff_long = long_side;
            match format {
                Some(f) if exported => {
                    let e = formats::Export {
                        format: f,
                        quality: quality.unwrap_or(90),
                        long_side,
                        strip_metadata: strip,
                        strip_location: a
                            .get("strip_location")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        mark: false,
                        frame_ms: 0,
                        sharpen,
                    };
                    // #615: the best quality (then size) that makes a file of at
                    // most `max_kb`, after the target's cut when there is one.
                    let bytes = if let Some(kb) = max_kb {
                        let base = match fit {
                            Some((_, size)) => formats::fit_stack(&stack, Some(size), false, None),
                            None => stack.clone(),
                        };
                        let e = formats::fit_export(&base, &e, kb as usize * 1000)
                            .ok_or(format!("max_kb: no picture of at most {kb} KB can be made"))?;
                        // A target's size is exact: a file that only fits when
                        // the picture is made smaller is refused, saying so.
                        if fit.is_some() && e.long_side != 0 {
                            return Err(format!(
                                "max_kb: {kb} KB is too little for the target's exact size even at the lowest quality; ask for more KB, or leave fit_for out to let the picture shrink"
                            ));
                        }
                        eff_long = e.long_side;
                        let out = formats::export_marked(&base, &e, mark.as_ref(), None);
                        if let Ok(b) = &out {
                            size_said = format!(
                                " (limit {kb} KB: {} KB written{})",
                                b.len().div_ceil(1000),
                                if matches!(f, Format::Jpeg | Format::WebP | Format::Avif) {
                                    format!(", quality {}", e.quality)
                                } else {
                                    String::new()
                                }
                            );
                        }
                        out
                    } else {
                        formats::export_marked(&stack, &e, mark.as_ref(), fit.map(|(_, s)| s))
                    }
                    .map_err(|e| format!("cannot save: {e}"))?;
                    std::fs::write(&path, bytes).map_err(|e| format!("cannot save: {e}"))?;
                }
                // An .ora file keeps the details too, unless asked not to.
                None if strip => {
                    let mut bare = stack.clone();
                    bare.metadata = Default::default();
                    formats::save_layers(&path, &bare, format)
                        .map_err(|e| format!("cannot save: {e}"))?
                }
                _ => formats::save_layers(&path, &stack, format)
                    .map_err(|e| format!("cannot save: {e}"))?,
            }
            let mut note = if !layered && stack.layers.len() > 1 {
                " (the visible result, flattened; save as .ora to keep the layers)".to_string()
            } else {
                String::new()
            };
            // F-13: the photo's details are kept in JPEG, PNG, WebP, AVIF and
            // OpenRaster; a save to anything else says they are not.
            if !stack.metadata.is_empty()
                && !strip
                && let Some(f) = format.filter(|f| !formats::metadata::keeps(*f))
            {
                note.push_str(&format!(" NOTE: {}", formats::metadata::dropped_note(f)));
            }
            // F-8: an export is a copy; the picture stays as it was, still
            // unsaved if it was, and not tied to the copy's file.
            if exported {
                // F-9, F-12: only JPEG and WebP have a quality; say so
                // rather than let a caller think a PNG got smaller by it.
                let unused = match (quality, format) {
                    (Some(_), Some(f))
                        if !matches!(f, Format::Jpeg | Format::WebP | Format::Avif) =>
                    {
                        format!(
                            " NOTE: quality applies to JPEG, WebP and AVIF only; this {} file is saved without loss at full size for its pixels (use .jpg or .webp for a smaller file, or long_side to scale down).",
                            f.description()
                        )
                    }
                    _ => String::new(),
                };
                // UX-149: a copy scaled down says so.
                let (ow, oh) = match fit {
                    Some((_, size)) => size,
                    None => formats::export_size(stack.w, stack.h, eff_long),
                };
                let scaled = if let Some((name, _)) = fit {
                    format!(" at {ow} × {oh} px, cropped to fit for {name}")
                } else if (ow, oh) != (stack.w, stack.h) {
                    format!(
                        " at {ow} × {oh} px, scaled down from {} × {}",
                        stack.w, stack.h
                    )
                } else {
                    String::new()
                };
                return Ok(vec![text(&format!(
                    "Exported a copy of \"{id}\" to {}{scaled}{size_said}{note}. The picture itself is unchanged and not saved by this.{unused}",
                    path.display()
                ))]);
            }
            d.saved_as(path.clone());
            Ok(vec![text(&format!(
                "Saved \"{id}\" to {}{note}.",
                path.display()
            ))])
        }
        // An operation's name as a tool (models do this): apply it.
        _ if catalog::find(name).is_some() || catalog::resolve(name, &Map::new()).is_ok() => {
            let mut args = Map::new();
            args.insert("operation".into(), json!(name));
            if let Some(i) = a.get("image") {
                args.insert("image".into(), i.clone());
            }
            let mut params = a.clone();
            params.remove("image");
            // AS-50: models send apply's shape to the operation's own tool:
            // {operation: "light", parameters: {...}}; unwrap it.
            if params.get("operation").and_then(Value::as_str) == Some(name) {
                params.remove("operation");
            }
            if let Some(Value::Object(inner)) = params.remove("parameters") {
                params.extend(inner);
            }
            args.insert("parameters".into(), Value::Object(params));
            tool(ws, "apply", &args)
        }
        _ => Err(unknown_tool(name)),
    }
}

/// AS-54: an unknown look lists the real ones, and says which are the old
/// photo ones for "vintage" and "retro".
fn no_such_look(n: &str) -> String {
    let names: Vec<&str> = crate::engine::looks::LOOKS.iter().map(|l| l.name).collect();
    let l = n.to_lowercase();
    let hint = if ["vintage", "retro", "old"].iter().any(|w| l.contains(w)) {
        " For an old-photo style use faded_film or sepia."
    } else {
        ""
    };
    format!(
        "no look called `{n}`. The looks are: {}.{hint} (looks {{action: list}} describes them.)",
        names.join(", ")
    )
}

/// AS-51: where a text starts, in words, so a model that meant "at the
/// bottom" sees it was put at the top.
fn where_text(x: i32, y: i32, (w, h): (usize, usize)) -> String {
    fn third(v: i32, n: usize, names: [&'static str; 3]) -> &'static str {
        names[((v.max(0) as usize * 3) / n.max(1)).min(2)]
    }
    if x >= w as i32 || y >= h as i32 {
        return format!(
            "The text starts at x={x}, y={y}, OUTSIDE the {w} x {h} picture: it cannot be seen. Move it inside (x below {w}, y below {h})."
        );
    }
    format!(
        "The text starts at x={x}, y={y} of {w} x {h}: {} {}.",
        third(y, h, ["top", "middle", "bottom"]),
        third(x, w, ["left", "center", "right"])
    )
}

/// The `steps` of a macro tool call: each {tool, arguments}.
fn steps_of(
    a: &serde_json::Map<String, Value>,
    what: &str,
) -> Result<Vec<crate::engine::macros::Step>, String> {
    let steps: Vec<_> = a
        .get("steps")
        .and_then(Value::as_array)
        .ok_or(format!("{what}: give `steps`, each {{tool, arguments}}"))?
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let t = s["tool"]
                .as_str()
                .ok_or(format!("{what}: each step needs `tool`"))?;
            // AS-78: a step's arguments as a call's.
            let given = s["arguments"].as_object().cloned().unwrap_or_default();
            let args = check_args(t, &given)
                .map_err(|e| format!("{what}: step {}: {}", i + 1, e.text))?
                .unwrap_or(given);
            Ok(crate::engine::macros::Step::tool(t, Value::Object(args)))
        })
        .collect::<Result<_, String>>()?;
    if steps.is_empty() {
        return Err(format!("{what}: needs at least one step"));
    }
    Ok(steps)
}

/// AS-40: an unknown tool says which exist, so a model that made one up
/// (set_adjustment: it is an action of `layer`) can pick a real one.
/// UX-202: plays `m`'s steps in order on the image `doc_id` (the
/// current one when None), as the tools they are; what each did, or which
/// failed and why.
pub fn play_macro(
    ws: &mut dyn Workspace,
    doc_id: Option<&str>,
    m: &crate::engine::macros::Macro,
) -> Result<Vec<String>, String> {
    use crate::engine::macros::{self, Step};
    use std::cell::Cell;
    thread_local! {
        static DEPTH: Cell<usize> = const { Cell::new(0) };
    }
    // UX-261: a macro that plays itself is not played at all, and macros
    // playing macros stop at a depth limit.
    if let Some(path) = macros::loop_in(m, &macros::all()) {
        return Err(format!("macro {}: {}", m.name, macros::loop_message(&path)));
    }
    if DEPTH.get() >= macros::MAX_DEPTH {
        return Err(format!(
            "macro {}: macros play other macros at most {} deep, so it stopped there",
            m.name,
            macros::MAX_DEPTH
        ));
    }
    struct Deeper;
    impl Drop for Deeper {
        fn drop(&mut self) {
            DEPTH.set(DEPTH.get() - 1);
        }
    }
    DEPTH.set(DEPTH.get() + 1);
    let _deeper = Deeper;
    let mut said = Vec::new();
    for (k, step) in m.steps.iter().enumerate() {
        let Step::Tool { tool: t, arguments } = step else {
            return Err(format!(
                "macro {}: step {} ({}) is one of the classic commands, which plays in the app (Edit › Macros); {} step{} ran",
                m.name,
                k + 1,
                step.describe(),
                k,
                if k == 1 { "" } else { "s" }
            ));
        };
        let args = arguments.as_object().cloned().unwrap_or_default();
        // AS-78: a step kept before the check is checked as it plays.
        let mut args = check_args(t, &args)
            .map_err(|e| {
                format!(
                    "macro {}: step {} ({}): {}",
                    m.name,
                    k + 1,
                    step.describe(),
                    e.text
                )
            })?
            .unwrap_or(args);
        if let Some(id) = doc_id {
            args.entry("image").or_insert(json!(id));
        }
        tool(ws, t, &args).map_err(|e| {
            format!(
                "macro {}: step {} ({}) failed: {e}",
                m.name,
                k + 1,
                step.describe()
            )
        })?;
        said.push(step.describe());
    }
    Ok(said)
}

/// UX-178: `stack` with the macro `m` played on it, away from any window.
pub fn macro_on(
    stack: crate::engine::layers::Stack,
    m: &crate::engine::macros::Macro,
) -> Result<crate::engine::layers::Stack, String> {
    let mut ws = Session::default();
    let id = ws.add_layers(stack, None);
    play_macro(&mut ws, Some(&id), m)?;
    Ok(ws.doc(Some(&id))?.1.stack())
}

pub fn unknown_tool(name: &str) -> String {
    let names: Vec<String> = tools()
        .iter()
        .filter_map(|t| t["name"].as_str().map(String::from))
        .collect();
    format!(
        "unknown tool {name:?}. The tools are: {}. (An operation's name, like \"light\", also works as a tool; adjustment layers are actions of `layer`.)",
        names.join(", ")
    )
}

/// AS-30: the area a picture model sees: the selection's bounds plus half
/// their size on every side, within the image.
pub fn generate_area(b: Rect, w: usize, h: usize) -> Rect {
    let (gx, gy) = ((b.w / 2).max(16), (b.h / 2).max(16));
    let x0 = b.x.saturating_sub(gx);
    let y0 = b.y.saturating_sub(gy);
    let x1 = (b.x + b.w + gx).min(w);
    let y1 = (b.y + b.h + gy).min(h);
    Rect {
        x: x0,
        y: y0,
        w: (x1 - x0).max(1),
        h: (y1 - y0).max(1),
    }
}

/// AS-10: the ruler's spacing for an image `long` pixels across: the
/// smallest round spacing that gives at most 12 lines.
pub fn ruler_step(long: usize) -> usize {
    [50, 100, 200, 500, 1000, 2000, 5000, 10000]
        .into_iter()
        .find(|s| long / s <= 12)
        .unwrap_or(10000)
}

/// Draws the ruler on a preview `t` of a region starting at `origin` in
/// the image, `scale` image pixels per preview pixel: a line at every
/// multiple of `step`, labeled with the image coordinate.
fn draw_ruler(t: &mut Image, scale: f64, origin: (usize, usize), step: usize) {
    const LINE: [u8; 3] = [255, 220, 0];
    let (w, h) = (t.w, t.h);
    let blend = |t: &mut Image, x: usize, y: usize| {
        if x < w && y < h {
            let p = t.get(x, y);
            t.set(
                x,
                y,
                std::array::from_fn(|c| ((p[c] as u32 + 2 * LINE[c] as u32) / 3) as u8),
            );
        }
    };
    let font = crate::text::font_for("");
    let px = (w.min(h) as f32 / 40.0).clamp(9.0, 16.0);
    let label = |t: &mut Image, s: &str, x: usize, y: usize| {
        let Some(m) = crate::text::render_text_mask(s, &font, px) else {
            return;
        };
        // A dark box, then the text.
        for yy in 0..m.h + 2 {
            for xx in 0..m.w + 2 {
                if x + xx < w && y + yy < h {
                    t.set(x + xx, y + yy, [0, 0, 0]);
                }
            }
        }
        for yy in 0..m.h {
            for xx in 0..m.w {
                let v = m.data[yy * m.w + xx] as u32;
                if v > 0 && x + xx + 1 < w && y + yy + 1 < h {
                    let p = t.get(x + xx + 1, y + yy + 1);
                    t.set(
                        x + xx + 1,
                        y + yy + 1,
                        std::array::from_fn(|c| {
                            ((LINE[c] as u32 * v + p[c] as u32 * (255 - v)) / 255) as u8
                        }),
                    );
                }
            }
        }
    };
    let first = |o: usize| o.div_ceil(step) * step;
    let mut gx = first(origin.0);
    while ((gx - origin.0) as f64 / scale) < w as f64 {
        let x = ((gx - origin.0) as f64 / scale).round() as usize;
        for y in 0..h {
            blend(t, x, y);
        }
        label(t, &gx.to_string(), x + 2, 1);
        gx += step;
    }
    let mut gy = first(origin.1);
    while ((gy - origin.1) as f64 / scale) < h as f64 {
        let y = ((gy - origin.1) as f64 / scale).round() as usize;
        for x in 0..w {
            blend(t, x, y);
        }
        label(t, &gy.to_string(), 1, y + 2);
        gy += step;
    }
    // Each cell's name at its center (A1 is the top left of the image).
    let (x_end, y_end) = (
        origin.0 + (w as f64 * scale) as usize,
        origin.1 + (h as f64 * scale) as usize,
    );
    let (mut col, mut row) = (origin.0 / step, origin.1 / step);
    while row * step < y_end {
        while col * step < x_end {
            let (cx, cy) = (col * step + step / 2, row * step + step / 2);
            if cx >= origin.0 && cy >= origin.1 {
                let x = ((cx - origin.0) as f64 / scale).round() as usize;
                let y = ((cy - origin.1) as f64 / scale).round() as usize;
                label(
                    t,
                    &cell_name(col, row),
                    x.saturating_sub(8),
                    y.saturating_sub(6),
                );
            }
            col += 1;
        }
        col = origin.0 / step;
        row += 1;
    }
}

/// A cell's name: column letters (A, B, …, Z, AA, …) and a row number from 1.
pub fn cell_name(col: usize, row: usize) -> String {
    let mut c = col;
    let mut letters = String::new();
    loop {
        letters.insert(0, (b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    format!("{letters}{}", row + 1)
}

/// The cell a name means: (column, row), 0-based.
pub fn parse_cell(name: &str) -> Option<(usize, usize)> {
    let s = name.trim().to_ascii_uppercase();
    let letters: String = s.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let digits: String = s.chars().skip(letters.len()).collect();
    if letters.is_empty() || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let col = letters.bytes().try_fold(0usize, |acc, b| {
        acc.checked_mul(26)?.checked_add((b - b'A') as usize + 1)
    })? - 1;
    let row: usize = digits.parse().ok()?;
    (row >= 1).then(|| (col, row - 1))
}

/// AS-11: the box the named cells cover, grown by a quarter cell on every
/// side, within the image.
pub fn cells_box(names: &[String], step: usize, w: usize, h: usize) -> Result<Rect, String> {
    let mut cells = Vec::new();
    // The last cell the ruler names (AS-10).
    let last = cell_name((w - 1) / step, (h - 1) / step);
    for n in names {
        let c = parse_cell(n).ok_or(format!("cells: `{n}` is not a cell name like F2"))?;
        if c.0 > (w - 1) / step || c.1 > (h - 1) / step {
            return Err(format!(
                "cells: `{n}` is outside the picture; its cells run from A1 to {last}"
            ));
        }
        cells.push(c);
    }
    if cells.is_empty() {
        return Err("cells: name at least one cell, like [\"F2\"]".into());
    }
    let (c0, c1) = (
        cells.iter().map(|c| c.0).min().unwrap(),
        cells.iter().map(|c| c.0).max().unwrap(),
    );
    let (r0, r1) = (
        cells.iter().map(|c| c.1).min().unwrap(),
        cells.iter().map(|c| c.1).max().unwrap(),
    );
    let g = step / 4;
    let x0 = (c0 * step).saturating_sub(g).min(w - 1);
    let y0 = (r0 * step).saturating_sub(g).min(h - 1);
    let x1 = ((c1 + 1) * step + g).min(w);
    let y1 = ((r1 + 1) * step + g).min(h);
    Ok(Rect {
        x: x0,
        y: y0,
        w: (x1 - x0).max(1),
        h: (y1 - y0).max(1),
    })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn text(s: &str) -> Value {
    json!({"type": "text", "text": s})
}

/// The parts `select`'s person_part shape takes.
const PERSON_PARTS: [&str; 7] = [
    "person",
    "hair",
    "skin",
    "face_skin",
    "body_skin",
    "clothes",
    "accessories",
];

/// AS-113: `select` arguments whose shape is a person's part ("clothes"),
/// or person_part written out with its part and feather ("person_part,
/// part: hair, feather: 4"), as person_part with that part; and the note
/// that says so. None when the shape is anything else.
fn part_as_shape(a: &Map<String, Value>) -> Option<(Map<String, Value>, String)> {
    let shape = a.get("shape")?.as_str()?;
    let words: Vec<(String, Option<String>)> = shape
        .split(',')
        .map(|w| match w.split_once(':') {
            Some((k, v)) => (k.trim().to_lowercase(), Some(v.trim().to_lowercase())),
            None => (w.trim().to_lowercase(), None),
        })
        .collect();
    let part = words.iter().find_map(|(k, v)| match (k.as_str(), v) {
        ("part", Some(p)) => Some(p.clone()),
        (p, None) if PERSON_PARTS.contains(&p) => Some(p.to_string()),
        _ => None,
    })?;
    if !PERSON_PARTS.contains(&part.as_str())
        || words
            .iter()
            .any(|(k, v)| v.is_none() && k != "person_part" && *k != part)
    {
        return None;
    }
    let mut fixed = a.clone();
    fixed.insert("shape".into(), json!("person_part"));
    fixed.insert("part".into(), json!(part));
    let feather = words.iter().find_map(|(k, v)| {
        (k == "feather")
            .then(|| v.as_ref()?.parse::<u64>().ok())
            .flatten()
    });
    if let Some(f) = feather
        && !a.contains_key("feather")
    {
        fixed.insert("feather".into(), json!(f));
    }
    let more = feather.map_or(String::new(), |f| format!(", feather {f}"));
    Some((
        fixed,
        format!(" (Read shape \"{shape}\" as person_part, part {part}{more}.)"),
    ))
}

/// The file types a flat picture is saved as, for a refusal: each type's
/// first extension once, as ".png, .webp or .jpg".
fn saved_extensions() -> String {
    let mut exts: Vec<String> = Vec::new();
    for f in Format::ALL {
        let ext = format!(".{}", f.extensions()[0]);
        if !exts.contains(&ext) {
            exts.push(ext);
        }
    }
    let last = exts.pop().unwrap_or_default();
    format!("{} or {last}", exts.join(", "))
}

/// #672: a file or folder a tool writes is named by a full path. A relative
/// one would land in the app's working folder, which the person never sees,
/// so it is refused, and the refusal names the full path to use instead:
/// the name in `near` (the open picture's folder), else in the home folder's
/// Pictures, else in the home folder. A leading `~/` is the home folder.
#[cfg(not(target_arch = "wasm32"))]
fn written_path(p: &str, near: Option<&std::path::Path>, what: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    if let (Some(rest), Some(h)) = (p.strip_prefix("~/"), home.as_ref()) {
        return Ok(h.join(rest));
    }
    let path = PathBuf::from(p);
    if path.is_absolute() {
        return Ok(path);
    }
    let base = near.map(std::path::Path::to_path_buf).or_else(|| {
        home.map(|h| {
            let pictures = h.join("Pictures");
            if pictures.is_dir() { pictures } else { h }
        })
    });
    Err(match base {
        Some(b) => format!(
            "{what} `{p}` is not a full path, so it would land in the app's working folder; give the full path, for example `{}`",
            b.join(p.trim_start_matches("./")).display()
        ),
        None => format!("{what} `{p}` is not a full path; give the full path"),
    })
}

/// The folder of the current picture's file, if it has one.
#[cfg(not(target_arch = "wasm32"))]
fn current_folder(ws: &dyn Workspace) -> Option<PathBuf> {
    let id = ws.current()?;
    ws.list()
        .into_iter()
        .find(|d| d.id == id)?
        .path?
        .parent()
        .map(std::path::Path::to_path_buf)
}

fn str_arg<'a>(a: &'a Map<String, Value>, k: &str) -> Result<&'a str, String> {
    a.get(k)
        .and_then(Value::as_str)
        .ok_or(format!("missing `{k}`"))
}

fn int_arg(a: &Map<String, Value>, k: &str) -> Result<i64, String> {
    a.get(k)
        .and_then(|v| {
            v.as_i64().or_else(|| {
                v.as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f.round() as i64)
            })
        })
        .ok_or(format!("missing or non-numeric `{k}`"))
}

fn color_arg(a: &Map<String, Value>, k: &str) -> Result<Option<crate::core::Rgb>, String> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => catalog::parse_color(s)
            .map(Some)
            .ok_or(format!("{k}: expected #rrggbb")),
        Some(_) => Err(format!("{k}: expected #rrggbb")),
    }
}

/// `x`, `y`, `width`, `height` when all are present.
/// A whole-number argument, or None when it is not given; anything else,
/// or one outside `lo..=hi`, is refused in words (AS-98).
fn opt_int(a: &Map<String, Value>, k: &str, lo: i64, hi: i64) -> Result<Option<i64>, String> {
    let Some(v) = a.get(k) else { return Ok(None) };
    let n = v
        .as_i64()
        .or_else(|| {
            v.as_f64()
                .filter(|f| f.is_finite() && f.fract() == 0.0 && f.abs() < 9e15)
                .map(|f| f as i64)
        })
        .filter(|n| (lo..=hi).contains(n))
        .ok_or(if hi == i64::MAX {
            format!("`{k}` must be a whole number, at least {lo}, not {v}")
        } else {
            format!("`{k}` must be a whole number from {lo} to {hi}, not {v}")
        })?;
    Ok(Some(n))
}

/// The longest layer name an agent may give.
const MAX_NAME: usize = 255;

/// How far `move` and `transform` may move a layer, in pixels.
const FAR_MOVE: f64 = 1_000_000.0;

/// A number argument: `or` when it is not given; a value that is not a
/// finite number, or is outside `lo..=hi`, is refused in words.
fn num_arg(a: &Map<String, Value>, k: &str, or: f64, lo: f64, hi: f64) -> Result<f64, String> {
    let Some(v) = a.get(k) else { return Ok(or) };
    let n = v
        .as_f64()
        .filter(|f| f.is_finite())
        .ok_or(format!("`{k}` must be a number, not {v}"))?;
    if !(lo..=hi).contains(&n) {
        return Err(format!("`{k}` must be from {lo} to {hi}, not {v}"));
    }
    Ok(n)
}

/// `select`'s rectangle: x, y (any whole numbers; a size alone is at the
/// corner), width and height (at least 1).
fn shape_rect(a: &Map<String, Value>) -> Result<(i64, i64, i64, i64), String> {
    let (x, y, w, h) = if !["x", "y", "width", "height"]
        .iter()
        .any(|k| a.contains_key(*k))
    {
        // AS-41: or a `box`.
        let r = boxed(a)?.ok_or("give x, y, width and height")?;
        let n = |v: usize| i64::try_from(v).unwrap_or(i64::MAX);
        (n(r.x), n(r.y), n(r.w), n(r.h))
    } else {
        let sized = a.contains_key("width") && a.contains_key("height");
        let at = |k: &str| {
            if a.contains_key(k) || !sized {
                int_arg(a, k)
            } else {
                Ok(0)
            }
        };
        // Everything that is missing, said at once: the built-in model
        // adds one named value to each retry and drops the others.
        let got = [at("x"), at("y"), int_arg(a, "width"), int_arg(a, "height")];
        let missing: Vec<&str> = ["x", "y", "width", "height"]
            .into_iter()
            .zip(&got)
            .filter(|(_, g)| g.is_err())
            .map(|(k, _)| k)
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "a rectangle needs width and height (x and y default to 0): give all you mean in one call; missing {}",
                missing.join(" and ")
            ));
        }
        let [x, y, w, h] = got.map(|g| g.unwrap_or(0));
        (x, y, w, h)
    };
    const FAR: i64 = 1 << 30;
    if w < 1 || h < 1 {
        return Err("width and height must be at least 1".into());
    }
    if x.abs() > FAR || y.abs() > FAR {
        return Err("x and y must be within a billion pixels".into());
    }
    // A size past the picture is cut to it anyway.
    Ok((x, y, w.min(FAR), h.min(FAR)))
}

/// A picture's size within what the editor makes: at most 30000 pixels a
/// side and `MAX_PIXELS` in all.
fn size_within_limits(w: i64, h: i64) -> Result<(), String> {
    let fits = (1..=30000).contains(&w)
        && (1..=30000).contains(&h)
        && crate::core::checked_area(w as usize, h as usize).is_some();
    if fits {
        Ok(())
    } else {
        Err(format!(
            "{w} x {h} is too large: at most 30000 pixels a side and {} megapixels",
            crate::core::MAX_PIXELS / 1_000_000
        ))
    }
}

fn rect_arg(a: &Map<String, Value>) -> Result<Option<Rect>, String> {
    if !["x", "y", "width", "height"]
        .iter()
        .any(|k| a.contains_key(*k))
    {
        return boxed(a);
    }
    // A size without a position means the corner (models send the whole
    // picture's width and height this way); a position alone is incomplete.
    let corner = |k: &str| {
        if a.contains_key(k) || !(a.contains_key("width") && a.contains_key("height")) {
            int_arg(a, k)
        } else {
            Ok(0)
        }
    };
    let (x, y, w, h) = (
        corner("x")?,
        corner("y")?,
        int_arg(a, "width")?,
        int_arg(a, "height")?,
    );
    if x < 0 || y < 0 || w <= 0 || h <= 0 {
        return Err("x and y must be >= 0, width and height > 0".into());
    }
    Ok(Some(Rect {
        x: x as usize,
        y: y as usize,
        w: w as usize,
        h: h as usize,
    }))
}

/// AS-41: models give a rectangle as `box: [x, y, width, height]` (the way
/// `select object` takes it) wherever x, y, width and height are expected;
/// that is accepted too.
fn boxed(a: &Map<String, Value>) -> Result<Option<Rect>, String> {
    let Some(b) = a.get("box") else {
        return Ok(None);
    };
    let v: Vec<f64> = b
        .as_array()
        .map(|v| v.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    if v.len() != 4 || b.as_array().is_some_and(|x| x.len() != 4) {
        return Err("box: expected [x, y, width, height]".into());
    }
    if v[0] < 0.0 || v[1] < 0.0 || v[2] < 1.0 || v[3] < 1.0 {
        return Err("x and y must be >= 0, width and height > 0".into());
    }
    Ok(Some(Rect {
        x: v[0] as usize,
        y: v[1] as usize,
        w: v[2] as usize,
        h: v[3] as usize,
    }))
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// AS-107: every tool's definition, as `tools/list` gives it.
pub fn tool_list() -> Vec<Value> {
    tools()
}

fn tools() -> Vec<Value> {
    let mut all = all_tools();
    if cfg!(target_arch = "wasm32") {
        for_the_web(&mut all);
    }
    // AS-108: a tool takes the arguments it lists and no others.
    for t in &mut all {
        if let Some(schema) = t["inputSchema"].as_object_mut() {
            schema.entry("additionalProperties").or_insert(json!(false));
        }
    }
    all
}

/// UX-188: the browser has no on-device models, so `select` does
/// not offer subject or object there.
/// Tools that run a model on this computer (OM-2), left out in the browser.
const DESKTOP_TOOLS: [&str; 3] = ["find", "describe", "read_text"];

fn for_the_web(tools: &mut Vec<Value>) {
    tools.retain(|t| !DESKTOP_TOOLS.iter().any(|n| t["name"] == *n));
    for t in tools.iter_mut().filter(|t| t["name"] == "select") {
        if let Some(e) = t["inputSchema"]["properties"]["shape"]["enum"].as_array_mut() {
            e.retain(|s| {
                !["subject", "object", "words", "person_part", "text", "faces"]
                    .contains(&s.as_str().unwrap_or(""))
            });
        }
        if let Some(d) = t["description"].as_str() {
            t["description"] = Value::from(format!(
                "{d} (In the browser subject, object and words are not available: they need the desktop app.)"
            ));
        }
    }
}

/// A thing found: its name and its box [x, y, width, height].
#[cfg(not(target_arch = "wasm32"))]
fn found_line(f: &crate::ai::florence::Found) -> String {
    let [x0, y0, x1, y1] = f.rect.map(|v| v.round() as i64);
    format!("{} [{x0}, {y0}, {}, {}]", f.label, x1 - x0, y1 - y0)
}

fn all_tools() -> Vec<Value> {
    let image = json!({"type": "string", "description": "Image id from open_image/new_image; defaults to the last opened image"});
    let rect_props = |extra: Value| {
        let mut p = json!({
            "image": image,
            "x": {"type": "integer", "description": "Left, pixels"},
            "y": {"type": "integer", "description": "Top, pixels"},
            "width": {"type": "integer"},
            "height": {"type": "integer"},
        });
        if let (Some(p), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        p
    };
    let op_names: Vec<&str> = catalog::all().map(|o| o.name).collect();
    let mut all = vec![
        json!({"name": "list_operations", "description": "All image operations with their parameters, ranges and defaults.",
               "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "open_image", "description": "Opens an image file (PNG, JPEG, TIFF, BMP, GIF, TGA, PCX, and more) or draws an SVG drawing or a PDF page as a picture. Returns its id.",
               "inputSchema": {"type": "object", "properties": {"path": {"type": "string", "description": "Absolute path"},
                   "page": {"type": "integer", "minimum": 1, "description": "PDF: which page to draw (default 1; each page is its own image)"},
                   "long_side": {"type": "integer", "minimum": 16, "maximum": 20000, "description": "SVG or PDF: the picture's longer side in pixels (SVG default 2000; PDF 150 dpi, at most 4000)"}}, "required": ["path"]}}),
        json!({"name": "passport_photo", "description": "Makes a passport or ID photo of the picture as a new image: finds the largest face, levels the eyes, sizes and places the head for the standard, makes the exact pixel size, and puts the person on a white background. The head size is estimated (check it against the country's rules). Then save_image it with max_kb for a size limit. Desktop only (it runs models on this computer).",
               "inputSchema": {"type": "object", "properties": {
                   "image": image,
                   "standard": {"type": "string", "enum": ["passport_2x2", "passport_35x45", "passport_50x70", "passport_33x48"], "description": "passport_2x2: 600 x 600 (US passport and visa); passport_35x45: 600 x 771 (EU, UK and many others; the default); passport_50x70: 600 x 840 (Canada, Brazil); passport_33x48: 390 x 567 (China)"},
                   "white_background": {"type": "boolean", "description": "Put the person on white (default true)"}}}}),
        json!({"name": "marketplace_check", "description": "Measures the picture against an online store's main-image rules (Amazon main image: pure white background, at least 1000 px, product filling 85 percent; eBay, Etsy and Shopify: smallest size) and says what passes and fails. With fix: true it also makes a new image: the product trimmed, scaled to fill the frame and centered on pure white, in a square. The rules are each store's published guidance and change; it never promises acceptance.",
               "inputSchema": {"type": "object", "properties": {
                   "image": image,
                   "store": {"type": "string", "enum": ["amazon", "ebay", "etsy", "shopify"], "description": "Which store's rules (default amazon)"},
                   "fix": {"type": "boolean", "description": "Also make the fixed copy as a new image"}}}}),
        json!({"name": "save_pdf", "description": "Saves open images as one PDF file, a page for each in the order given (default: every open image in the order of list_images), each page the picture at `dpi` dots per inch. For scans, receipts and documents. Desktop only.",
               "inputSchema": {"type": "object", "required": ["path"], "properties": {
                   "path": {"type": "string", "description": "The full path of the .pdf file to write"},
                   "images": {"type": "array", "items": {"type": "string"}, "description": "Ids of the images, in page order"},
                   "dpi": {"type": "integer", "minimum": 36, "maximum": 1200, "description": "Dots per inch of the pages (default 200)"},
                   "quality": {"type": "integer", "minimum": 1, "maximum": 100, "description": "JPEG quality of the pages (default 85)"},
                   "overwrite": {"type": "boolean"}}}}),
        json!({"name": "new_image", "description": "Creates a blank image.",
               "inputSchema": {"type": "object", "properties": {
                   "width": {"type": "integer"}, "height": {"type": "integer"},
                   "color": {"type": "string", "description": "#rrggbb, default white"}}, "required": ["width", "height"]}}),
        json!({"name": "list_images", "description": "Open images and which one is current.",
               "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "close_image", "description": "Closes an image without saving.",
               "inputSchema": {"type": "object", "properties": {"image": image}}}),
        json!({"name": "image_info", "description": "Size, selection, history and tonal statistics (mean color, luminance percentiles, clipping) of the image and of the selection.",
               "inputSchema": {"type": "object", "properties": {"image": image}}}),
        json!({"name": "view_image", "description": "Returns a preview of the image (or of a region of it) to look at. The selection is shown by dimming what is outside it.",
               "inputSchema": {"type": "object", "properties": rect_props(json!({
                   "max_size": {"type": "integer", "description": "Longest side of the preview, 64..2048, default 1024"},
                   "show_selection": {"type": "boolean", "description": "Dim outside the selection, default true"},
                   "ruler": {"type": "boolean", "description": "Draw a coordinate ruler (lines labeled with image pixel coordinates), to point at things; the preview is then 1:1 up to 2048 pixels unless max_size says otherwise; default false"}}))}}),
        json!({"name": "generate_material", "description": "For a picture model of your own: the area around the selection (a PNG, at most 1024 pixels across) and the selection as a black-and-white mask (white = generate here), with the rectangle they cover. Edit the area with the model, then put the result back with generate_place. Needs a selection.",
               "inputSchema": {"type": "object", "properties": {"image": image,
                   "prompt": {"type": "string", "description": "What to generate (echoed back)"},
                   "whole": {"type": "boolean", "description": "Send the whole picture as the area, not only around the selection (to continue the picture into a new border); default false"}}}}),
        json!({"name": "generate_place", "description": "Puts a generated picture back as a new pixel layer above the active one, masked by the selection, so nothing outside the selection changes (one history step). Give the rectangle generate_material returned; the picture is scaled to it.",
               "inputSchema": {"type": "object", "properties": rect_props(json!({
                   "png": {"type": "string", "description": "The picture, base64 (PNG, JPEG or WebP)"},
                   "prompt": {"type": "string", "description": "What was generated; names the layer"},
                   "match_grain": {"type": "boolean", "description": "For an area longer than about 1400 pixels (the model saw it scaled down): add the fine texture of the photo around the selection, so the result is not softer. Default false."}})),
                   "required": ["png", "x", "y", "width", "height"]}}),
        json!({"name": "find", "description": "Finds what a few words name in the picture, by an on-device model, without selecting it: each thing found with its box [x, y, width, height] in pixels. Words of place (left, right, top, bottom, middle, largest, smallest) pick one of several. Use select with shape words to select it.",
               "inputSchema": {"type": "object", "properties": {"image": image, "words": {"type": "string", "description": "What to find, like \"person\", \"the red car\", \"window\""}}, "required": ["words"]}}),
        json!({"name": "read_text", "description": "Reads the text in the picture with an on-device model: each line with its box [x, y, width, height] in pixels, in reading order (lines it cannot read are left out; handwriting and decorative lettering are often missed). Use select with shape text to select the text, and remove_text to take it out.",
               "inputSchema": {"type": "object", "properties": {"image": image}}}),
        json!({"name": "describe", "description": "Describes the picture in words, by an on-device model: `detail` brief (a sentence, default), detailed, or paragraph; with `objects` true, also lists the things in it with their boxes.",
               "inputSchema": {"type": "object", "properties": {"image": image,
                   "detail": {"type": "string", "enum": ["brief", "detailed", "paragraph"]},
                   "objects": {"type": "boolean"}}}}),
        json!({"name": "pick_color", "description": "The color of one pixel.",
               "inputSchema": {"type": "object", "properties": {"image": image, "x": {"type": "integer"}, "y": {"type": "integer"}}, "required": ["x", "y"]}}),
        json!({"name": "select", "description": "Selects an area; later operations apply only inside it. Shapes: all; none; invert; rectangle or ellipse (x, y, width, height, or `box` [x, y, width, height]); polygon (points); color (like a magic wand: similar colors around x, y); subject (a photo's main subject, by an on-device model; `fine_edges: true` uses the larger matting model for soft, natural edges around hair and fur, a download of about 1 GB and slower); sky (the open sky that reaches the top of the picture, found by its smooth blue or bright look; an error if there is none; branches and skylines are left out); object (a thing, by an on-device model: give the ruler cells it covers, `cells` like [\"F2\", \"F3\"] from view_image with ruler true, or `box` [x, y, width, height] around it, or `points` on it, with `exclude` points on what to leave out); words (what a few `words` name, by on-device models: \"the sky\", \"the person on the left\" (left, right, top, bottom, middle, largest, smallest pick one of several), \"all the windows\"); person_part (a `part` of every person, by an on-device model: person, hair, skin, face_skin, body_skin, clothes, accessories); text (every line of text in the picture, by an on-device model); faces (the face of every person, by an on-device model: for covering them with the redact operation); refine (the selection's edges follow the picture: hair, fur, leaves); save (keep the selection under `name`, until the picture is closed) and load (bring one back, with mode and feather); linear_gradient (the area a graduated filter covers, soft: `angle` degrees, 0 selects the top and fades downward, 90 the left; `position` 0..100, where the middle of the fall-off lies, default 50; `feather_percent` 0..100, the width of the fall-off, default 50) and radial_gradient (an oval that fades out: `center_x`, `center_y` 0..100 percent, default 50; `oval_width`, `oval_height` percent of the picture, default 60; `angle`; `feather_percent`, how far in from the edge the fade starts, default 50; `invert` to select outside), both for use with a following adjustment or add_mask; color_range (Photoshop's Color Range: every pixel by how close it is to `color` #rrggbb, or to the color at x, y, with `fuzziness` 1..255, default 40, as a soft selection; not contiguous); expand, contract, smooth, border (Photoshop's Select › Modify on the current selection, by `amount` pixels, default 4: grow, shrink, round the jaggies, or a band along the edge). mode: replace (default), add, subtract, intersect; feather: soft edge in pixels. The result says how much of the picture is selected; a found object or subject also shows itself as a picture, so you can check it.",
               "inputSchema": {"type": "object", "properties": rect_props(json!({
                   "box": {"type": "array", "items": {"type": "number"}, "description": "object: [x, y, width, height] around the object"},
                   "cells": {"type": "array", "items": {"type": "string"}, "description": "object: the ruler cells the object covers, like [\"F2\", \"F3\"]"},
                   "shape": {"type": "string", "enum": ["all", "none", "invert", "rectangle", "ellipse", "polygon", "color", "color_range", "linear_gradient", "radial_gradient", "subject", "sky", "object", "words", "person_part", "text", "faces", "refine", "save", "load", "expand", "contract", "smooth", "border"]},
                   "fine_edges": {"type": "boolean", "description": "subject: soft, fine edges around hair and fur (a larger model, about 1 GB, slower)"},
                   "part": {"type": "string", "enum": ["person", "hair", "skin", "face_skin", "body_skin", "clothes", "accessories"], "description": "person_part: which part of every person (default person)"},
                   "words": {"type": "string", "description": "words: what to select, in a few words (\"the sky\", \"the person on the left\", \"all the windows\")"},
                   "name": {"type": "string", "description": "The saved selection's name, for save and load"},
                   "color": {"type": "string", "description": "#rrggbb, for color_range (else the color at x, y)"},
                   "fuzziness": {"type": "integer", "minimum": 1, "maximum": 255, "description": "How far a color may be from `color` and still count, for color_range (default 40)"},
                   "position": {"type": "number", "minimum": 0, "maximum": 100, "description": "linear_gradient: where the middle of the fall-off lies along its direction, % (default 50)"},
                   "angle": {"type": "number", "minimum": -360, "maximum": 360, "description": "linear_gradient: degrees, 0 selects the top and fades downward; radial_gradient: turns the oval"},
                   "feather_percent": {"type": "number", "minimum": 0, "maximum": 100, "description": "linear_gradient: the width of the fall-off, %; radial_gradient: how far in from the edge the fade starts, % (default 50)"},
                   "center_x": {"type": "number", "minimum": 0, "maximum": 100, "description": "radial_gradient: the oval's center, % of the width (default 50)"},
                   "center_y": {"type": "number", "minimum": 0, "maximum": 100, "description": "radial_gradient: the oval's center, % of the height (default 50)"},
                   "oval_width": {"type": "number", "minimum": 1, "maximum": 200, "description": "radial_gradient: the oval's width, % of the picture's (default 60)"},
                   "oval_height": {"type": "number", "minimum": 1, "maximum": 200, "description": "radial_gradient: the oval's height, % of the picture's (default 60)"},
                   "invert": {"type": "boolean", "description": "radial_gradient: select outside the oval"},
                   "amount": {"type": "integer", "minimum": 1, "maximum": 100, "description": "Pixels, for expand, contract, smooth and border (default 4)"},
                   "radius": {"type": "integer", "description": "Refine: how far from the edge to look, px (default 8)"},
                   "exclude": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "description": "Object shape: points that are not part of it"},
                   "mode": {"type": "string", "enum": ["replace", "add", "subtract", "intersect"], "description": "How to combine with the current selection, default replace"},
                   "feather": {"type": "integer", "minimum": 0, "maximum": 500, "description": "Soft edge width in pixels, default 0"},
                   "points": {"type": "array", "items": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2}},
                   "tolerance": {"type": "integer", "description": "Color shape: 1..255, default 32"},
                   "contiguous": {"type": "boolean", "description": "Color shape: only the connected area, default true"}})),
                   "required": ["shape"]}}),
        json!({"name": "apply", "description": "Applies an image operation to the selection (or whole image). Call list_operations for the parameters of each.",
               "inputSchema": {"type": "object", "properties": {
                   "image": image,
                   "operation": {"type": "string", "enum": op_names},
                   "parameters": {"type": "object", "description": "Operation parameters; omitted ones take their defaults"},
                   "blend": {"type": "string", "description": "How the result goes onto the picture, as the Operation panel's Blend: a blend mode's name (default Normal)"},
                   "opacity": {"type": "integer", "minimum": 0, "maximum": 100, "description": "The result's opacity over the picture, % (default 100)"},
                   "target": {"type": "string", "enum": ["whole", "selection"], "description": "whole: the whole picture (a selection left from before is cleared first); selection (default): inside the selection, if there is one"}},
                   "required": ["operation"]}}),
        json!({"name": "split_channels", "description": "Splits the image into three new grayscale images, one per channel (rgb, hsv or cmy). Apply operations to them and rebuild with apply combine_channels.",
               "inputSchema": {"type": "object", "properties": {"image": image, "model": {"type": "string", "enum": ["rgb", "hsv", "cmy"]}}}}),
        json!({"name": "layers", "description": "Lists the image's layers, bottom first: index, name, kind (pixels or adjustment:<operation>), visibility, opacity, blend mode, mask, and which is active. apply and the painting tools work on the active layer; view_image, pick_color and save_image see the visible result.",
               "inputSchema": {"type": "object", "properties": {"image": image}}}),
        json!({"name": "looks", "description": "One-click looks (styles made of several adjustments). list: the built-in looks and the user's own; apply (`name`, optional `strength` 0..100): adds the look as adjustment layers above the active layer, so it can be changed or removed later (to bake a built-in look into the pixels instead, apply the operation look); save (`name`): saves the image's visible adjustment layers as a look of the user's own; delete (`name`): deletes one of the user's looks.",
               "inputSchema": {"type": "object", "properties": {
                   "image": image,
                   "action": {"type": "string", "enum": ["list", "apply", "save", "delete"]},
                   "name": {"type": "string", "description": "The look (apply, save, delete)"},
                   "strength": {"type": "integer", "minimum": 0, "maximum": 100, "description": "apply, built-in looks: how strongly, %"}},
                   "required": ["action"]}}),
        json!({"name": "layer", "description": "Changes the layers (as in Photoshop). add_lightroom_file (`path` to a Lightroom preset, .xmp: Light, Clarity, Vibrance, Vignette and Grain layers from its 2012-process settings; the rest is named as not applied); add_levels_file (`path` to a Photoshop levels preset, .alv: one levels layer per set that changes something, for the master, red, green and blue sets); add_curves_file (`path` to a Photoshop curves preset, .acv: one non-destructive curves layer per curve that changes something, for the composite, red, green and blue). new: an empty transparent layer above the active one; duplicate; delete (never the only layer); move_up/move_down; merge_down (into the layer below); flatten (one layer); select (make layer `index` active); show/hide `index`; rename (`name`); set_opacity (0..100); set_blend (`blend`: Normal, Darken, Multiply, Color burn, Lighten, Screen, Color dodge, Add, Overlay, Soft light, Hard light, Linear light, Difference, Exclusion, Subtract, Hue, Saturation, Color, Luminosity); add_adjustment (`operation` and `parameters`: a non-destructive layer that applies any pixel operation to everything below and can be changed later: an adjustment like curves or vibrance, or a live filter like gaussian blur or oil paint); set_adjustment (new `parameters` for the active adjustment layer); add_mask (from the selection; reveals all without one), delete_mask, invert_mask; refine_mask (the mask's edges follow the picture, for hair and fur; `radius` px, default 8) and harden_mask (the mask's soft edges become harder, for glass, jewelry and hard edges): both only inside the selection when there is one, so select the edge to work on first; match_below (the active layer takes on the color and brightness of the layers below, around it, like Photoshop's Harmonize; `strength` 0..100, default 80); add_text (a text layer that stays editable: `text` (lines separated by \\n), `font` (a font name; default sans), `size` in pixels, `color` #rrggbb, `x`, `y` (top-left of the text, pixels), `align` left/center/right); set_text (change the active text layer: give only what changes); move (the active layer by `dx`, `dy` pixels; text stays editable); transform (the active layer scaled by `scale`, or `scale_x` and `scale_y`, turned by `degrees` counter-clockwise and moved by `dx`, `dy`, about its content's center, resampled once; with a selection on a pixel layer only the selected pixels, leaving a hole, and the selection follows them; text stays editable under a move or a proportional scale and becomes pixels under a turn or a free scale; refused by the position lock, and by the pixels lock unless it only moves); lock/unlock (`lock`: alpha keeps edits to the opaque pixels, pixels refuses edits of the pixels, position refuses moving, all refuses every change but name, visibility and order; alpha and pixels on pixel layers only). clip (Create clipping mask: the active layer shows only where the layer below it, its base, does, in the base's opacity and blend mode; a layer made inside a group joins it) and release_clip; group (the active layer, or group, into a new group: Pass Through, open, active; a layer made while an open group is active goes into it; moving a layer next to an open group enters it), ungroup (the group's layers stay, a level up), delete on a group (with its contents; `contents: false`: the group only), fold (`index`: a group shown open or closed), set_depth (`bits` 8, 16 or 32: Image › Mode, the bits per channel of every pixel layer; a 16-bit layer keeps its precision through operations and is saved as 16-bit PNG or TIFF; 32 holds floating-point light, brighter than white where it is (HDR), kept by OpenRaster; layers lists `bits` for pixel layers), convert_to_srgb (a picture kept in its own wide color space, as a phone's Display P3 photo is (`layers` gives its `profile`), converted to sRGB: every pixel layer, the profile dropped). Layers are listed bottom first with `depth` (how many groups they are inside) and kind `group` for groups. Layer styles, as in Photoshop, follow the layer's shape and stay editable: add_style (`style`: drop_shadow, outer_glow, color_overlay, gradient_overlay, inner_shadow, inner_glow, bevel_emboss or stroke; a layer has one of each, not adjustment layers), set_style (`style`, `settings` to change, `enabled`), remove_style, clear_styles; `layers` lists each layer's styles with their settings. Merge down and flatten draw them into the pixels. These are history steps, except select/show/hide/lock/unlock/fold.",
               "inputSchema": {"type": "object", "properties": {
                   "image": image,
                   "action": {"type": "string", "enum": ["new", "duplicate", "delete", "move_up", "move_down", "merge_down", "flatten", "select", "show", "hide", "rename", "set_opacity", "set_blend", "add_adjustment", "set_adjustment", "add_mask", "delete_mask", "invert_mask", "refine_mask", "harden_mask", "match_below", "add_text", "set_text", "move", "transform", "lock", "unlock", "clip", "release_clip", "group", "ungroup", "fold", "set_depth", "convert_to_srgb", "add_curves_file", "add_levels_file", "add_lightroom_file", "add_style", "set_style", "remove_style", "clear_styles"]},
                   "style": {"type": "string", "description": "add_style, set_style, remove_style: drop_shadow, outer_glow, color_overlay, gradient_overlay, inner_shadow, inner_glow, bevel_emboss or stroke"},
                   "settings": {"type": "object", "description": "set_style: the settings to change (color #rrggbb, blend, opacity %, angle, distance, spread, size px, ...); layers lists them"},
                   "enabled": {"type": "boolean", "description": "set_style: show or hide the style, keeping its settings"},
                   "lock": {"type": "string", "enum": ["alpha", "pixels", "position", "all"], "description": "lock, unlock: which of the active layer's locks (default all)"},
                   "contents": {"type": "boolean", "description": "delete on a group: false keeps its layers (default true)"},
                   "index": {"type": "integer", "minimum": 0, "description": "Layer position from the bottom (select, show, hide)"},
                   "bits": {"type": "integer", "enum": [8, 16, 32], "description": "set_depth: bits per color channel (32: floating-point light)"},
                   "name": {"type": "string"},
                   "path": {"type": "string", "description": "add_curves_file, add_levels_file or add_lightroom_file: a Photoshop curves preset (.acv), levels preset (.alv) or Lightroom preset (.xmp)"},
                   "opacity": {"type": "integer", "minimum": 0, "maximum": 100},
                   "blend": {"type": "string"},
                   "operation": {"type": "string", "description": "add_adjustment: an operation from list_operations"},
                   "parameters": {"type": "object"},
                   "strength": {"type": "integer", "minimum": 0, "maximum": 100},
                   "radius": {"type": "integer", "minimum": 1, "maximum": 64},
                   "text": {"type": "string", "description": "add_text, set_text: the words; \\n starts a new line"},
                   "font": {"type": "string"},
                   "size": {"type": "number", "description": "Text size, pixels"},
                   "color": {"type": "string", "description": "#rrggbb"},
                   "x": {"type": "number"},
                   "y": {"type": "number"},
                   "align": {"type": "string", "enum": ["left", "center", "right"]},
                   "outline": {"type": "integer", "minimum": 0, "maximum": 30, "description": "add_text, set_text: an outline around the letters, percent of the size (0: none; 8 is a meme's)"},
                   "outline_color": {"type": "string", "description": "add_text, set_text: the outline's #rrggbb"},
                   "shadow": {"type": "integer", "minimum": 0, "maximum": 100, "description": "add_text, set_text: a soft black shadow, percent (0: none)"},
                   "plate": {"type": "integer", "minimum": 0, "maximum": 100, "description": "add_text, set_text: a rounded plate behind the text, percent opaque (0: none; a label or badge)"},
                   "plate_color": {"type": "string", "description": "add_text, set_text: the plate's #rrggbb"},
                   "dx": {"type": "number", "description": "move, transform: pixels right (negative: left)"},
                   "dy": {"type": "number", "description": "move, transform: pixels down (negative: up)"},
                   "scale": {"type": "number", "description": "transform: both axes (1 keeps the size)"},
                   "scale_x": {"type": "number", "description": "transform: the horizontal scale (over `scale`)"},
                   "scale_y": {"type": "number", "description": "transform: the vertical scale (over `scale`)"},
                   "degrees": {"type": "number", "description": "transform: the turn, counter-clockwise"}},
                 "required": ["action"]}}),
        json!({"name": "show_panel", "description": "In the Pixtorium app: brings a panel to the front for the user (operation, gallery, layers, history). With `operation` (and optional `parameters`), opens that operation in the Operation panel with a live preview for the user to fine-tune and apply, instead of applying it yourself. With `tool`, selects a tool for the user (rectangle, ellipse, polygon, lasso, magic wand, text, brush, eyedropper, crop).",
               "inputSchema": {"type": "object", "properties": {
                   "panel": {"type": "string", "enum": ["operation", "gallery", "layers", "history"]},
                   "tool": {"type": "string"},
                   "operation": {"type": "string"},
                   "parameters": {"type": "object"}}}}),
        json!({"name": "help", "description": "How to use Pixtorium: where a command or an effect is (its menu path as the menus show it), its keyboard shortcut, what it does and what its settings do, looked up in the app itself, in the person's language. Answer such questions from what this gives back, never from memory, then offer to do it or to open its panel.",
               "inputSchema": {"type": "object", "properties": {
                   "question": {"type": "string", "description": "What to look up: the name of the thing, in a few words (crop, undo, layers, curves, red eye), in any language; English finds it in every language"},
                   "lang": {"type": "string", "enum": ["en", "es", "ru", "fr", "de", "it", "ar", "zh-Hans", "ja"], "description": "The language to answer in (the person's); the interface's when left out"},
                   "request": {"type": "string", "description": "The person's own words, looked up too (the editor's assistant fills this in)"}},
                   "required": ["question"]}}),
        json!({"name": "lesson", "description": "Lessons: the person wants to learn to fix a photo. list them; start one (opens a practice picture with that problem and says what to teach); check the person's result (whether the problem is fixed, and the measure).",
               "inputSchema": {"type": "object", "properties": {
                   "action": {"type": "string", "enum": ["list", "start", "check"]},
                   "lesson": {"type": "string", "description": "start, check: the lesson (its id or title)"},
                   "image": {"type": "string", "description": "check: the image (the current one by default)"}},
                   "required": ["action"]}}),
        json!({"name": "macro", "description": "Recorded macros (Edit › Macros in the app): list them with their steps; play one on the image (its steps run in order, as the tools they are; a step that is a classic command plays only in the app); batch: for a whole folder of pictures: write a converted copy of each picture in the folder `from` to the folder `to` (desktop; `format` such as jpg or png, `quality`, `long_side`, `max_kb`, `sharpen`, `strip_metadata`, `subfolders`, `suffix`), after playing a saved macro (`name`), an `operation` (with `parameters`) or several `steps` on each; with none of these, the pictures are only converted; nothing is overwritten and the originals stay; save one from `steps` (each {tool, arguments}, as you would call the tools: for example after doing something the person wants to repeat on other pictures); delete one.",
               "inputSchema": {"type": "object", "properties": {
                   "image": image,
                   "action": {"type": "string", "enum": ["list", "play", "batch", "save", "delete"]},
                   "from": {"type": "string", "description": "batch: the folder of pictures"},
                   "to": {"type": "string", "description": "batch: the full path of the folder the results go to"},
                   "format": {"type": "string", "description": "batch: jpg (the default), png, webp, tif or bmp"},
                   "quality": {"type": "integer", "description": "batch: JPEG or WebP quality, 1 to 100"},
                   "long_side": {"type": "integer", "description": "batch: the longest side in pixels (0 keeps the size; never enlarged)"},
                   "max_kb": {"type": "integer", "description": "batch: each file at most this many KB (the quality, then the size, is lowered to fit)"},
                   "sharpen": {"type": "string", "enum": ["none", "low", "standard", "high"], "description": "batch: output sharpening"},
                   "strip_metadata": {"type": "boolean", "description": "batch: leave the photos' details (camera, copyright, location) out"},
                   "strip_location": {"type": "boolean", "description": "batch: keep the details but leave out where each photo was taken (GPS)"},
                   "subfolders": {"type": "boolean", "description": "batch: also the pictures in the folders below `from`; the copies keep that layout"},
                   "suffix": {"type": "string", "description": "batch: added to each file name, for example -web"},
                   "fit_for": {"type": "string", "enum": ["portrait_post", "square_post", "story", "thumbnail", "link_preview", "pin", "product_photo", "passport_2x2", "passport_35x45", "passport_50x70", "passport_33x48"], "description": "batch: crop every copy to a target and scale it to exactly that size, as save_image's fit_for (product_photo 2000 x 2000, passport_2x2 600 x 600, passport_35x45 600 x 771, story 1080 x 1920, ...); not with long_side"},
                   "white_background": {"type": "boolean", "description": "batch: fill transparent areas with white, whatever the format (for example after a cutout, for a store or passport photo)"},
                   "match_to": {"type": "string", "description": "batch: a picture (a file path) whose color and brightness every copy takes on, so a whole shoot comes out consistent"},
                   "match_strength": {"type": "integer", "minimum": 0, "maximum": 100, "description": "batch, with match_to: how far, percent (default 80)"},
                   "keep_whole": {"type": "boolean", "description": "batch, with fit_for: keep the whole picture instead of cropping it: a cutout is trimmed to the product, scaled to fit the target less the margin, and centered (for store photos)"},
                   "margin_percent": {"type": "integer", "minimum": 0, "maximum": 40, "description": "batch, with keep_whole: room left on each side, percent of the target (default 10)"},
                   "name": {"type": "string", "description": "A saved macro's name (play, batch, delete) or the name to keep (save)"},
                   "operation": {"type": "string", "description": "batch: one operation to apply to every picture, for example black_and_white or unsharp_mask (see list_operations), with its `parameters`"},
                   "parameters": {"type": "object", "description": "batch: the operation's parameters"},
                   "steps": {"type": "array", "items": {"type": "object"}, "description": "save: [{tool, arguments}, ...]; batch: several things to do to every picture, the same steps (not kept)"}},
                   "required": ["action"]}}),
        json!({"name": "undo", "description": "Undoes the last step(s), including selection changes; `to` undoes back to before the newest step of that name, so the editor counts the steps.",
               "inputSchema": {"type": "object", "properties": {"image": image, "steps": {"type": "integer", "minimum": 1},
                   "to": {"type": "string", "description": "A step's name as the History lists it (\"White balance\"): undo it and every step after it"}}}}),
        json!({"name": "redo", "description": "Redoes undone step(s).",
               "inputSchema": {"type": "object", "properties": {"image": image, "steps": {"type": "integer", "minimum": 1}}}}),
        json!({"name": "save_image", "description": "Saves the image; the format follows the extension: .ora (OpenRaster) keeps the layers; .png, .webp, .avif, .jpg, .tif, .exr, .bmp, .gif, .tga, .pcx save the visible result (PNG, WebP, AVIF, TIFF and EXR keep transparency; AVIF of a 32-bit picture holds its light as a gain map; EXR keeps the light above white of a 32-bit picture). quality and long_side export a copy for the web or email. Won't replace another existing file unless overwrite is true.",
               "inputSchema": {"type": "object", "properties": {"image": image, "path": {"type": "string", "description": "The full path to save to (default: the picture's own file)"}, "overwrite": {"type": "boolean"},
                   "quality": {"type": "integer", "minimum": 1, "maximum": 100, "description": "JPEG quality (export)"},
                   "long_side": {"type": "integer", "minimum": 1, "description": "Scale down so the longest side is at most this (export)"},
                   "sharpen": {"type": "string", "enum": ["none", "low", "standard", "high"], "description": "Output sharpening after the scaling, for a copy to share (export; default none)"},
                   "fit_for": {"type": "string", "enum": ["portrait_post", "square_post", "story", "thumbnail", "link_preview", "pin", "product_photo", "passport_2x2", "passport_35x45", "passport_50x70", "passport_33x48"], "description": "Crop the copy to a target and scale it to exactly that size, as the Crop tool's Fit for does: portrait_post 1080 x 1350 (Instagram, Facebook), square_post 1080 x 1080, story 1080 x 1920 (Stories, Reels, Shorts, TikTok), thumbnail 1280 x 720 (YouTube), link_preview 1200 x 630 (Facebook, X, LinkedIn), pin 1000 x 1500 (Pinterest), product_photo 2000 x 2000 (stores, marketplaces), passport_2x2 600 x 600 (US passport and visa photos), passport_35x45 600 x 771 (European and UK passport and ID photos), passport_50x70 600 x 840 (Canadian and Brazilian passport photos), passport_33x48 390 x 567 (Chinese passport and visa photos). The biggest centered part with those proportions is kept; the picture itself is not changed. Not with long_side, not for .ora"},
                   "watermark": {"type": "object", "description": "Put a text watermark on the copy (export), after the scaling and sharpening; the picture itself is not changed", "properties": {
                       "text": {"type": "string", "description": "The words, for example \"© Anna Lee\""},
                       "corner": {"type": "string", "enum": ["bottom-right", "bottom-left", "top-right", "top-left", "center"], "description": "Where (default bottom-right)"},
                       "size_percent": {"type": "integer", "minimum": 1, "maximum": 40, "description": "Letter height, percent of the shorter side (default 4)"},
                       "opacity": {"type": "integer", "minimum": 1, "maximum": 100, "description": "Percent (default 70)"},
                       "dark": {"type": "boolean", "description": "Dark letters for a light picture (default white)"}}, "required": ["text"]},
                   "max_kb": {"type": "integer", "minimum": 5, "maximum": 50000, "description": "Make the copy at most this many KB: the highest quality that fits, and the picture scaled down only if the lowest quality is still too big (export; not with long_side; for forms and portals that ask for a size)"},
                   "strip_metadata": {"type": "boolean", "description": "Leave the photo's details (camera, copyright, location) out of the file; by default JPEG, PNG, WebP, AVIF and .ora keep them"},
                   "strip_location": {"type": "boolean", "description": "Keep the photo's details (camera, copyright) but leave out where it was taken (GPS); no effect with strip_metadata"}}}}),
    ];
    let folder = convert_folder_tool(&all);
    all.push(folder);
    all
}

/// AS-122: `convert_folder`, made from `macro`'s folder arguments (one
/// source for both): the folders needed, `fit_for` called `preset`, the
/// saved macro's `name` called `macro`.
fn convert_folder_tool(all: &[Value]) -> Value {
    let macro_def = all.iter().find(|t| t["name"] == "macro").expect("macro");
    let mut props = Map::new();
    for (k, p) in macro_def["inputSchema"]["properties"]
        .as_object()
        .expect("macro's arguments")
    {
        let (key, kept) = match k.as_str() {
            "fit_for" => ("preset", true),
            "name" => ("macro", true),
            "image" | "action" | "to" | "from" => (k.as_str(), k != "image" && k != "action"),
            "format" | "quality" | "long_side" | "max_kb" | "sharpen" | "strip_metadata"
            | "strip_location" | "subfolders" | "suffix" | "white_background" | "match_to"
            | "match_strength" | "keep_whole" | "margin_percent" | "operation" | "parameters"
            | "steps" => (k.as_str(), true),
            _ => (k.as_str(), false),
        };
        if !kept {
            continue;
        }
        let mut p = p.clone();
        if let Some(d) = p["description"].as_str() {
            // "batch: the folder of pictures" -> "the folder of pictures".
            let d = d
                .strip_prefix("batch: ")
                .or_else(|| d.strip_prefix("batch, "))
                .unwrap_or(d);
            let d = match k.as_str() {
                "name" => "A saved macro to do to each picture (see macro list)".to_string(),
                "fit_for" => d.replace("fit_for", "preset"),
                _ => d.to_string(),
            };
            p["description"] = json!(d);
        }
        props.insert(key.to_string(), p);
    }
    json!({"name": "convert_folder",
           "description": "Converts every picture in a folder: writes a converted copy of each picture in the folder `from` to the folder `to` (desktop; both are needed; nothing is overwritten and the originals stay). `format` such as jpg or png, `quality`, `long_side` (a size in pixels), `max_kb`, `sharpen`, `strip_metadata`, `subfolders`, `suffix`; or `preset` (a target: a post, a story, a store photo, a passport photo; it gives the copies' size, so not with `long_side`; with `keep_whole` and `white_background` for store photos); and optionally something to do to each picture first: a saved `macro`, an `operation` (with `parameters`) or several `steps`. The reply says what the copies were made as.",
           "inputSchema": {"type": "object", "properties": props, "required": ["from", "to"]}})
}

/// AC-11: the `watermark` of `save_image`.
/// AC-12: the targets `save_image` can fit a copy to, in the order of the
/// Crop tool's "Fit for" choice (`ui::crop::FITS`).
const FIT_FOR: [&str; 11] = [
    "portrait_post",
    "square_post",
    "story",
    "thumbnail",
    "link_preview",
    "pin",
    "product_photo",
    "passport_2x2",
    "passport_35x45",
    "passport_50x70",
    "passport_33x48",
];

fn parse_watermark(w: &Value) -> Result<crate::watermark::Watermark, String> {
    let o = w
        .as_object()
        .ok_or("watermark: give an object with `text`")?;
    for k in o.keys() {
        if !matches!(
            k.as_str(),
            "text" | "corner" | "size_percent" | "opacity" | "dark"
        ) {
            return Err(format!(
                "watermark: `{k}` is not one of text, corner, size_percent, opacity, dark"
            ));
        }
    }
    let text = o
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or("watermark: `text` is required and must not be empty")?;
    let mut wm = crate::watermark::Watermark {
        text: text.to_string(),
        ..Default::default()
    };
    if let Some(c) = o.get("corner") {
        let k = c.as_str().unwrap_or_default();
        wm.corner = crate::watermark::Corner::from_key(k).ok_or_else(|| {
            format!("watermark: corner `{k}` is not one of bottom-right, bottom-left, top-right, top-left, center")
        })?;
    }
    let int = |k: &str, lo: i64, hi: i64| -> Result<Option<u8>, String> {
        match o.get(k) {
            None => Ok(None),
            Some(v) => match v.as_i64() {
                Some(n) if (lo..=hi).contains(&n) => Ok(Some(n as u8)),
                _ => Err(format!(
                    "watermark: {k} must be a whole number from {lo} to {hi}"
                )),
            },
        }
    };
    if let Some(n) = int("size_percent", 1, 40)? {
        wm.size = n;
    }
    if let Some(n) = int("opacity", 1, 100)? {
        wm.opacity = n;
    }
    if let Some(d) = o.get("dark") {
        wm.dark = d.as_bool().ok_or("watermark: dark must be true or false")?;
    }
    Ok(wm)
}

/// The style names an agent can use, for messages.
fn style_names() -> String {
    crate::engine::styles::StyleKind::ALL
        .iter()
        .map(|k| k.name())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new image too large is refused with the size asked for, never cut
    /// down to fit.
    #[test]
    fn new_image_refuses_the_size_asked_for() {
        let mut s = Server::new();
        let call = |s: &mut Server, w: i64, h: i64| {
            let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "new_image", "arguments": {"width": w, "height": h}}}).to_string();
            s.handle_line(&line).unwrap()
        };
        let r = call(&mut s, 50000, 10);
        assert!(
            r.contains("50000 x 10 is too large") && r.contains("\"isError\":true"),
            "{r}"
        );
        let r = call(&mut s, 100000, 100000);
        assert!(r.contains("100000 x 100000 is too large"), "{r}");
        let r = call(&mut s, 40, 30);
        assert!(r.contains("40 x 30 pixels"), "{r}");
    }

    /// A line that is not UTF-8 gets a parse error and the server keeps
    /// serving the lines after it.
    #[test]
    fn a_line_that_is_not_utf8_is_answered_and_serving_goes_on() {
        let mut input: Vec<u8> = Vec::new();
        input.extend_from_slice(
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":{\"x\":\"\xff\"}}\n",
        );
        input.extend_from_slice(b"\xc3\n");
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\r\n");
        let mut out = Vec::new();
        Server::new().serve(&input[..], &mut out).unwrap();
        let replies: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 3, "{replies:?}");
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[1]["error"]["code"], -32700);
        assert_eq!(replies[2]["id"], 2);
        assert!(replies[2]["result"].is_object());
    }

    /// UX-188: in the browser `select` offers no subject or object.
    #[test]
    fn the_web_select_offers_no_model_shapes() {
        let mut all = all_tools();
        for_the_web(&mut all);
        let select = all.iter().find(|t| t["name"] == "select").unwrap();
        let shapes = select["inputSchema"]["properties"]["shape"]["enum"]
            .as_array()
            .unwrap();
        assert!(
            !shapes
                .iter()
                .any(|s| s == "subject" || s == "object" || s == "words" || s == "text")
        );
        assert!(shapes.iter().any(|s| s == "sky"));
        // OM-2: finding and describing need the desktop app too.
        assert!(
            !all.iter().any(|t| t["name"] == "find"
                || t["name"] == "describe"
                || t["name"] == "read_text")
        );
        let desktop = all_tools();
        assert!(desktop.iter().any(|t| t["name"] == "find"));
        assert!(desktop.iter().any(|t| t["name"] == "read_text"));
        assert!(
            select["description"]
                .as_str()
                .unwrap()
                .contains("need the desktop app")
        );
    }

    fn call(s: &mut Server, id: u32, method: &str, params: Value) -> Value {
        let line =
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        serde_json::from_str(&s.handle_line(&line).expect("reply")).unwrap()
    }

    fn tool(s: &mut Server, name: &str, args: Value) -> Value {
        call(s, 9, "tools/call", json!({"name": name, "arguments": args}))["result"].clone()
    }

    fn said(r: &Value) -> String {
        r["content"][0]["text"].as_str().unwrap_or("").to_string()
    }

    /// L-114: `layer set_depth` makes every pixel layer 16-bit or 8-bit;
    /// `layers` and `image_info` say which; a 16-bit layer keeps its bits
    /// through an operation and is saved as a 16-bit PNG.
    /// F-4: `layers` names a wide-gamut picture's profile, and
    /// `convert_to_srgb` converts it, once.
    #[test]
    fn a_wide_gamut_picture_is_named_and_converted() {
        let mut s = Server::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p3.heic");
        std::fs::write(&path, include_bytes!("../tests/data/blocks-p3.heic")).unwrap();
        let r = tool(&mut s, "open_image", json!({"path": path}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let list: Value = serde_json::from_str(&said(&tool(&mut s, "layers", json!({})))).unwrap();
        assert!(list["profile"].is_string(), "{list}");
        let r = tool(&mut s, "layer", json!({"action": "convert_to_srgb"}));
        assert!(said(&r).contains("sRGB now"), "{}", said(&r));
        let list: Value = serde_json::from_str(&said(&tool(&mut s, "layers", json!({})))).unwrap();
        assert!(list.get("profile").is_none(), "{list}");
        let r = tool(&mut s, "layer", json!({"action": "convert_to_srgb"}));
        assert!(said(&r).contains("sRGB already"), "{}", said(&r));
    }

    /// L-121: `set_depth` 32 makes the layers hold light; Exposure then
    /// goes beyond white and `layers` and `image_info` say 32.
    #[test]
    fn set_depth_32_holds_light() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 16, "height": 8, "color": "#c0c0c0"}),
        );
        let r = tool(&mut s, "layer", json!({"action": "set_depth", "bits": 32}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert_eq!(info["bits_per_channel"], json!(32), "{info}");
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": 3.0}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let list: Value = serde_json::from_str(&said(&tool(&mut s, "layers", json!({})))).unwrap();
        assert_eq!(list["layers_bottom_first"][0]["bits"], json!(32), "{list}");
    }

    /// F-25: a 32-bit picture saved as .exr keeps its light above white, and
    /// opening the file gives it back as light.
    #[test]
    fn exr_keeps_the_light_through_save_and_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("light.exr");
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 16, "height": 8, "color": "#c0c0c0"}),
        );
        tool(&mut s, "layer", json!({"action": "set_depth", "bits": 32}));
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": 3.0}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "save_image", json!({"path": path}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]), "an EXR file");
        let mut t = Server::new();
        let r = tool(&mut t, "open_image", json!({"path": path}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut t, "image_info", json!({})))).unwrap();
        assert_eq!(info["bits_per_channel"], json!(32), "{info}");
        // 0xc0 is 0.527 as light; three stops make it 4.2.
        let (stack, _) = crate::formats::open_layers_noted(&bytes, None).unwrap();
        let l = stack.layers[0].light().expect("light");
        let v = l.px[0][0].to_f32();
        assert!((v - 4.2).abs() < 0.05, "{v}");
    }

    /// F-26: a 32-bit picture saved as .avif is an AVIF with a gain map that
    /// opens with its light above white; a plain picture is an ordinary AVIF.
    #[test]
    fn avif_keeps_the_light_as_a_gain_map() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 64, "height": 32, "color": "#c0c0c0"}),
        );
        let plain = dir.path().join("plain.avif");
        let r = tool(&mut s, "save_image", json!({"path": plain, "quality": 70}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let bytes = std::fs::read(&plain).unwrap();
        let (stack, _) = crate::formats::open_layers_noted(&bytes, None).unwrap();
        assert!(!stack.has_light(), "an ordinary AVIF");
        tool(&mut s, "layer", json!({"action": "set_depth", "bits": 32}));
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": 2.0}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let hdr = dir.path().join("hdr.avif");
        let r = tool(&mut s, "save_image", json!({"path": hdr}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let bytes = std::fs::read(&hdr).unwrap();
        let (stack, notes) = crate::formats::open_layers_noted(&bytes, None).unwrap();
        assert!(stack.has_light(), "{notes:?}");
        // 0xc0 is 0.527 as light; two stops make it 2.1.
        let v = stack.layers[0].light().unwrap().px[0][0].to_f32();
        assert!((v - 2.1).abs() < 0.4, "{v}");
    }

    /// F-28: a 16-bit picture saved as .avif is a 10-bit AVIF.
    #[test]
    fn a_16_bit_picture_is_saved_as_a_10_bit_avif() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep.avif");
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 48, "height": 32, "color": "#c08040"}),
        );
        tool(&mut s, "layer", json!({"action": "set_depth", "bits": 16}));
        let r = tool(&mut s, "save_image", json!({"path": path}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(crate::formats::deep_color(&bytes, None), Some(10));
        let (stack, _) = crate::formats::open_layers_noted(&bytes, None).unwrap();
        assert!(stack.is_deep(), "opens as 16 bits");
    }

    #[test]
    fn set_depth_makes_layers_16_bit_and_they_are_saved_so() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 4}));
        let bits = |s: &mut Server| -> (u64, Vec<Option<u64>>) {
            let info: Value =
                serde_json::from_str(&said(&tool(s, "image_info", json!({})))).unwrap();
            let list: Value = serde_json::from_str(&said(&tool(s, "layers", json!({})))).unwrap();
            (
                info["bits_per_channel"].as_u64().unwrap(),
                list["layers_bottom_first"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| l["bits"].as_u64())
                    .collect(),
            )
        };
        assert_eq!(bits(&mut s), (8, vec![Some(8)]));
        let r = tool(&mut s, "layer", json!({"action": "set_depth", "bits": 12}));
        assert!(said(&r).contains("8, 16 or 32"), "{}", said(&r));
        let r = tool(&mut s, "layer", json!({"action": "set_depth"}));
        assert!(said(&r).contains("8, 16 or 32"), "{}", said(&r));
        let r = tool(&mut s, "layer", json!({"action": "set_depth", "bits": 16}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert_eq!(bits(&mut s), (16, vec![Some(16)]));
        // A tone operation on it, then a 16-bit PNG.
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "gamma", "parameters": {"gamma": 2.0}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert_eq!(bits(&mut s).0, 16);
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("deep.png");
        let r = tool(&mut s, "save_image", json!({"path": png}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert_eq!(
            crate::formats::deep_color(&std::fs::read(&png).unwrap(), None),
            Some(16)
        );
        let jpg = dir.path().join("flat.jpg");
        tool(&mut s, "save_image", json!({"path": jpg}));
        assert_eq!(
            crate::formats::deep_color(&std::fs::read(&jpg).unwrap(), None),
            None
        );
        // Back to 8: a step, and the layer lists 8.
        tool(&mut s, "layer", json!({"action": "set_depth", "bits": 8}));
        assert_eq!(bits(&mut s), (8, vec![Some(8)]));
        let r = tool(&mut s, "layer", json!({"action": "set_depth", "bits": 8}));
        assert!(said(&r).to_lowercase().contains("nothing"), "{}", said(&r));
    }

    /// UX-135: `select sky` takes the open sky and says so when there is none.
    fn image_size(s: &mut Server) -> (u64, u64) {
        let info: Value = serde_json::from_str(&said(&tool(s, "image_info", json!({})))).unwrap();
        (
            info["width"].as_u64().unwrap(),
            info["height"].as_u64().unwrap(),
        )
    }

    #[test]
    fn select_sky_takes_the_sky_and_says_when_there_is_none() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 96, "height": 64}));
        tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#3a6fe0"}}),
        );
        let green = tool(
            &mut s,
            "select",
            json!({"shape": "polygon", "points": [[0, 40], [95, 40], [95, 63], [0, 63]]}),
        );
        assert_ne!(green["isError"], json!(true), "{}", said(&green));
        tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#285a28"}}),
        );
        tool(&mut s, "select", json!({"shape": "none"}));
        let r = tool(&mut s, "select", json!({"shape": "sky"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("x=0 y=0 96x40"), "{}", said(&r));
        let info = tool(&mut s, "image_info", json!({}));
        assert!(said(&info).contains("Select sky"), "{}", said(&info));
        // All green: no sky, and the message says what to do instead.
        tool(&mut s, "select", json!({"shape": "all"}));
        tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#285a28"}}),
        );
        tool(&mut s, "select", json!({"shape": "none"}));
        let r = tool(&mut s, "select", json!({"shape": "sky"}));
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).starts_with("No open sky found"), "{}", said(&r));
    }

    /// Coverage: the layer actions, a polygon selection and saving (flat,
    /// with a quality, layered) each do what they say, and bad input is an
    /// #616: a cutout (select the subject, mask from the selection) is a
    /// macro that a batch plays on every picture of a folder, and each copy
    /// keeps its file name. Skipped when the subject model is not downloaded.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_batch_cuts_out_the_subject_of_every_picture() {
        if !crate::ai::ready(&crate::ai::SUBJECT) {
            assert!(std::env::var_os("PIXTORIUM_REQUIRE_MODELS").is_none());
            eprintln!("skipped: the subject model is not downloaded");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        // A red ball on a green lawn, twice, under SKU-like names.
        let mut ball = Image::new(320, 240, [0, 0, 0]);
        for y in 0..240 {
            for x in 0..320 {
                let t = ((x * 7 + y * 13) % 17) as u8;
                let (dx, dy) = (x as f32 - 160.0, y as f32 - 120.0);
                let c = if dx * dx + dy * dy < 3600.0 {
                    [(200.0 - dy) as u8, 30, 30]
                } else {
                    [40 + t, 120 + 2 * t, 40 + t]
                };
                ball.set(x, y, c);
            }
        }
        for n in ["SKU-1001.png", "SKU-1002.png"] {
            crate::formats::save(&src.join(n), &ball, None).unwrap();
        }
        let mut s = Server::new();
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "save", "name": "Cut out", "steps": [
                {"tool": "select", "arguments": {"shape": "subject", "mode": "replace"}},
                {"tool": "layer", "arguments": {"action": "add_mask"}}
            ]}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "name": "Cut out", "from": src.to_str().unwrap(),
                   "to": dst.to_str().unwrap(), "format": "png"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        for n in ["SKU-1001.png", "SKU-1002.png"] {
            let bytes = std::fs::read(dst.join(n)).expect("the copy keeps the name");
            let (out, alpha) = crate::formats::load_bytes_rgba(&bytes, None).unwrap();
            assert_eq!((out.w, out.h), (320, 240));
            let alpha = alpha.expect("the lawn is transparent");
            assert!(alpha.data[120 * 320 + 160] > 200, "the ball stays");
            assert!(alpha.data[4 * 320 + 4] < 60, "the lawn is gone");
        }
    }

    /// error that says what to give.
    /// an agent keeps a macro, lists it and plays it (with the
    /// Blend), and is told what went wrong with a bad one.
    #[test]
    fn macros_are_kept_and_played() {
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 20, "height": 10}));
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "save", "name": "Poster", "steps": [
                {"tool": "select", "arguments": {"shape": "all"}},
                {"tool": "apply", "arguments": {"operation": "invert", "blend": "Normal", "opacity": 50}}
            ]}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            dir.path().join("macros.json").is_file(),
            "kept beside the settings"
        );
        let list = said(&tool(&mut s, "macro", json!({"action": "list"})));
        assert!(list.contains("Poster") && list.contains("invert"), "{list}");
        let before = said(&tool(&mut s, "pick_color", json!({"x": 1, "y": 1})));
        let r = tool(&mut s, "macro", json!({"action": "play", "name": "poster"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("Played macro"), "{}", said(&r));
        // Inverted at 50 %: a mid grey from white.
        let after = said(&tool(&mut s, "pick_color", json!({"x": 1, "y": 1})));
        assert_ne!(before, after);
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "play", "name": "nothing"}),
        );
        assert!(said(&r).contains("no macro"), "{}", said(&r));
        crate::engine::macros::keep(crate::engine::macros::Macro {
            name: "Old".into(),
            steps: vec![crate::engine::macros::Step::Classic {
                command: "Mosaic".into(),
                params: json!({}),
                blend: "Normal".into(),
                opacity: 100,
            }],
        })
        .unwrap();
        let r = tool(&mut s, "macro", json!({"action": "play", "name": "Old"}));
        assert!(said(&r).contains("plays in the app"), "{}", said(&r));
        // UX-178: a batch plays the macro on every picture in a folder and
        // writes the results to another; a file the macro cannot do is
        // named, with why.
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        for n in ["a.png", "b.png"] {
            crate::formats::save(&src.join(n), &Image::new(8, 6, [255, 255, 255]), None).unwrap();
        }
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "name": "Poster", "from": src, "to": dst, "format": "png"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).starts_with("Converted 2 pictures"), "{}", said(&r));
        let out = crate::formats::load(&dst.join("b.png")).unwrap();
        let px = out.get(3, 3);
        assert!((100..160).contains(&px[0]), "inverted at 50 %: {px:?}");
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "name": "Old", "from": src, "to": dst}),
        );
        assert!(
            said(&r).contains("a.png: macro Old: step 1"),
            "{}",
            said(&r)
        );
    }

    /// #617: `select {shape: faces}` covers the faces of a portrait (and
    /// nothing of a landscape: no faces is an error), and Redact then leaves
    /// nothing of them. Skipped when the face finder is not downloaded.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn faces_are_selected_and_redacted() {
        if !crate::ai::ready(&crate::ai::FACES) {
            assert!(std::env::var_os("PIXTORIUM_REQUIRE_MODELS").is_none());
            eprintln!("skipped: the face finder is not downloaded");
            return;
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/samples");
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        let r = tool(
            &mut s,
            "open_image",
            json!({"path": root.join("portrait_1.jpg")}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let before = crate::formats::load(&root.join("portrait_1.jpg")).unwrap();
        let r = tool(&mut s, "select", json!({"shape": "faces"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "redact", "parameters": {"style": "block"}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let out = dir.path().join("redacted.png");
        let r = tool(&mut s, "save_image", json!({"path": &out}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let after = crate::formats::load(&out).unwrap();
        let black = after.px.iter().filter(|p| **p == [0, 0, 0]).count();
        let changed = after
            .px
            .iter()
            .zip(&before.px)
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            black > before.px.len() / 40,
            "a face is covered: {black} px"
        );
        assert!(changed < before.px.len() / 2, "only the face: {changed} px");
        let r = tool(&mut s, "new_image", json!({"width": 300, "height": 200}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "select", json!({"shape": "faces"}));
        assert_eq!(
            r["isError"],
            json!(true),
            "no face in a blank page: {}",
            said(&r)
        );
        assert!(said(&r).contains("No faces found"), "{}", said(&r));
    }

    /// #530: `select {shape: subject, fine_edges: true}` takes the matting
    /// model; without it downloaded the answer says what is missing, with it
    /// the selection is made. (Skipped on the answer when the model is here.)
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn agents_can_ask_for_fine_edges() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 64}));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "subject", "fine_edges": true}),
        );
        if crate::ai::ready(&crate::ai::MATTING) {
            assert_ne!(r["isError"], json!(true), "{}", said(&r));
        } else {
            assert_eq!(r["isError"], json!(true));
            assert!(said(&r).contains("BiRefNet (matting)"), "{}", said(&r));
        }
        let listed = format!("{:?}", tools());
        assert!(listed.contains("fine_edges"));
    }

    /// #636: save_image with strip_location keeps the camera and copyright
    /// and leaves the place out of the file.
    #[test]
    fn save_image_can_leave_the_location_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        let src = dir.path().join("p.jpg");
        let mut stack = crate::engine::layers::Stack::new(Image::new(30, 20, [80, 90, 100]));
        stack.metadata = crate::formats::metadata::Metadata {
            exif: Some(crate::formats::metadata::tests_exif_with_gps()),
            xmp: None,
        };
        std::fs::write(
            &src,
            crate::formats::export(&stack, &crate::formats::Export::PRESETS[0].1).unwrap(),
        )
        .unwrap();
        tool(&mut s, "open_image", json!({"path": &src}));
        let out = dir.path().join("o.jpg");
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &out, "strip_location": true}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let m = crate::formats::metadata::read(&std::fs::read(&out).unwrap());
        assert!(m.exif.is_some() && !crate::formats::metadata::has_location(&m));
        let kept = dir.path().join("k.jpg");
        tool(&mut s, "save_image", json!({"path": &kept, "quality": 90}));
        let m = crate::formats::metadata::read(&std::fs::read(&kept).unwrap());
        assert!(crate::formats::metadata::has_location(&m));
    }

    /// #672: a file or folder a tool writes is named by a full path; a
    /// relative one is refused (it would land in the app's working folder)
    /// and the refusal names the full path beside the open picture; `~/` is
    /// the home folder.
    #[test]
    fn a_relative_path_to_write_is_refused_with_the_full_path_to_use() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("beach.png");
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 20, "height": 10}));
        let r = tool(&mut s, "save_image", json!({"path": &photo}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        tool(&mut s, "open_image", json!({"path": &photo}));
        for (name, args) in [
            ("save_image", json!({"path": "beach-warm.jpg"})),
            ("save_pdf", json!({"path": "beach.pdf"})),
        ] {
            let r = tool(&mut s, name, args);
            assert_eq!(r["isError"], json!(true), "{name}: {}", said(&r));
            let t = said(&r);
            assert!(t.contains("not a full path"), "{name}: {t}");
            let suggested = dir.path().join(if name == "save_pdf" {
                "beach.pdf"
            } else {
                "beach-warm.jpg"
            });
            assert!(t.contains(&suggested.display().to_string()), "{name}: {t}");
            assert!(
                !std::path::Path::new("beach-warm.jpg").exists()
                    && !std::path::Path::new("beach.pdf").exists()
            );
        }
        let src = dir.path().join("in");
        std::fs::create_dir_all(&src).unwrap();
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": &src, "to": "out"}),
        );
        let t = said(&r);
        assert_eq!(r["isError"], json!(true), "{t}");
        assert!(
            t.contains(&dir.path().join("out").display().to_string()),
            "{t}"
        );
        // A full path, or one from the home folder, is written as given.
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": dir.path().join("beach-2.jpg")}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(dir.path().join("beach-2.jpg").exists());
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if let Some(h) = home {
            assert_eq!(
                super::written_path("~/x.png", None, "path"),
                Ok(h.join("x.png"))
            );
        }
    }

    /// #644: save_pdf makes a PDF with a page for each image given (or open),
    /// refuses a wrong extension and an unknown id.
    #[test]
    fn save_pdf_writes_a_page_for_each_image() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 60, "height": 40}));
        tool(&mut s, "new_image", json!({"width": 30, "height": 50}));
        let out = dir.path().join("scan.pdf");
        let r = tool(&mut s, "save_pdf", json!({"path": &out, "dpi": 100}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let bytes = std::fs::read(&out).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(String::from_utf8_lossy(&bytes).contains("/Count 2"));
        for args in [
            json!({"path": dir.path().join("a.txt")}),
            json!({"path": dir.path().join("b.pdf"), "images": ["nope"]}),
            json!({"path": &out}),
        ] {
            let r = tool(&mut s, "save_pdf", args);
            assert_eq!(r["isError"], json!(true), "{}", said(&r));
        }
    }

    /// #651: open_image draws an SVG and a PDF page at the size and page
    /// asked, and the plain open does it at the default size.
    #[test]
    fn open_image_draws_svg_and_pdf_pages() {
        let dir = tempfile::tempdir().unwrap();
        let svg = dir.path().join("d.svg");
        std::fs::write(&svg, br##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40"><rect width="40" height="40" fill="#00ff00"/></svg>"##).unwrap();
        let pdf = dir.path().join("p.pdf");
        let pages = [
            Image::new(300, 200, [200, 30, 30]),
            Image::new(150, 300, [30, 30, 200]),
        ];
        std::fs::write(&pdf, crate::formats::pdf::write(&pages, 150.0, 90).unwrap()).unwrap();
        let mut s = Server::new();
        let r = tool(&mut s, "open_image", json!({"path": &svg}));
        assert!(said(&r).contains("2000 x 1000"), "{}", said(&r));
        let r = tool(
            &mut s,
            "open_image",
            json!({"path": &svg, "long_side": 160}),
        );
        assert!(said(&r).contains("160 x 80"), "{}", said(&r));
        let r = tool(
            &mut s,
            "open_image",
            json!({"path": &pdf, "page": 2, "long_side": 300}),
        );
        assert!(said(&r).contains("150 x 300"), "{}", said(&r));
        let r = tool(&mut s, "open_image", json!({"path": &pdf}));
        assert!(said(&r).contains("300 x 200"), "{}", said(&r));
        let r = tool(&mut s, "open_image", json!({"path": &pdf, "page": 9}));
        assert_eq!(r["isError"], json!(true));
    }

    /// #654: arguments that mean nothing are refused in words: a page of a
    /// picture that has none, a list of no images, a flag that is not a flag.
    #[test]
    fn meaningless_arguments_are_said_not_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let svg = dir.path().join("d.svg");
        std::fs::write(
            &svg,
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"##,
        )
        .unwrap();
        let mut s = Server::new();
        let r = tool(&mut s, "open_image", json!({"path": &svg, "page": 2}));
        assert_eq!(r["isError"], json!(true));
        assert!(said(&r).contains("only a PDF has pages"), "{}", said(&r));
        tool(&mut s, "new_image", json!({"width": 20, "height": 20}));
        let r = tool(
            &mut s,
            "save_pdf",
            json!({"path": dir.path().join("a.pdf"), "images": []}),
        );
        assert!(said(&r).contains("the list is empty"), "{}", said(&r));
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": dir.path().join("a.jpg"), "strip_location": "yes"}),
        );
        assert_eq!(r["isError"], json!(true));
        assert!(said(&r).contains("strip_location"), "{}", said(&r));
    }

    /// #631: marketplace_check says what passes and fails, refuses an unknown
    /// store, and with fix makes a new image of the right size.
    #[test]
    fn marketplace_check_measures_and_fixes() {
        let mut s = Server::new();
        let mut img = Image::new(600, 400, [250, 250, 250]);
        for y in 100..250 {
            for x in 200..350 {
                img.set(x, y, [200, 30, 30]);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("p.png");
        crate::formats::save(&src, &img, None).unwrap();
        tool(&mut s, "open_image", json!({"path": &src}));
        let r = tool(&mut s, "marketplace_check", json!({}));
        let first = said(&r);
        assert!(first.contains("fails: White background"), "{first}");
        let r = tool(
            &mut s,
            "marketplace_check",
            json!({"store": "ebay", "fix": true}),
        );
        let said2 = said(&r);
        assert!(
            said2.contains("pass: Size") && said2.contains("Created"),
            "{said2}"
        );
        let r = tool(&mut s, "marketplace_check", json!({"store": "nowhere"}));
        assert_eq!(r["isError"], json!(true));
        // A flag that is not a boolean is refused, not read as false.
        let r = tool(&mut s, "marketplace_check", json!({"fix": "true"}));
        assert_eq!(r["isError"], json!(true));
        assert!(
            said(&r).contains("`fix` must be true or false"),
            "{}",
            said(&r)
        );
    }

    /// #615: save_image with max_kb writes the best copy that fits the size
    /// (with a target's cut too), refuses long_side with it, and says when
    /// nothing so small can be made.
    #[test]
    fn a_copy_can_be_asked_to_fit_a_size() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        let mut img = Image::new(400, 300, [0; 3]);
        for y in 0..300 {
            for x in 0..400 {
                let v = ((x * 7 + y * 13) % 251) as u8;
                img.set(x, y, [v, 255 - v, ((x * y) % 256) as u8]);
            }
        }
        let src = dir.path().join("src.png");
        crate::formats::save(&src, &img, None).unwrap();
        tool(&mut s, "open_image", json!({"path": &src}));
        let out = dir.path().join("small.jpg");
        let r = tool(&mut s, "save_image", json!({"path": &out, "max_kb": 20}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        // #654: the answer says what the limit made.
        assert!(
            said(&r).contains("limit 20 KB") && said(&r).contains("KB written, quality"),
            "{}",
            said(&r)
        );
        let n = std::fs::metadata(&out).unwrap().len();
        assert!(n <= 20_000 && n > 2_000, "{n} bytes");
        // With a target: exactly its size, and still within the limit.
        let sq = dir.path().join("sq.jpg");
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &sq, "max_kb": 150, "fit_for": "passport_2x2"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let got = crate::formats::load(&sq).unwrap();
        assert_eq!((got.w, got.h), (600, 600));
        assert!(std::fs::metadata(&sq).unwrap().len() <= 150_000);
        for args in [
            json!({"path": dir.path().join("a.jpg"), "max_kb": 20, "long_side": 100}),
            json!({"path": dir.path().join("b.jpg"), "max_kb": 2}),
            json!({"path": dir.path().join("c.jpg"), "max_kb": 5, "fit_for": "passport_2x2"}),
        ] {
            let r = tool(&mut s, "save_image", args);
            assert_eq!(r["isError"], json!(true), "{}", said(&r));
        }
    }

    /// #614: the passport_photo tool makes a new image of the standard's size
    /// from the largest face; a bad standard is refused in words, and with the
    /// face finder missing it says what is missing. (Skipped when the models
    /// are here but the sample is not.)
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn passport_photo_is_a_tool() {
        let mut s = Server::new();
        let r = tool(&mut s, "passport_photo", json!({"standard": "a4"}));
        assert_eq!(r["isError"], json!(true));
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/samples");
        tool(
            &mut s,
            "open_image",
            json!({"path": root.join("portrait_2.jpg")}),
        );
        let ready = crate::ai::ready(&crate::ai::FACES) && crate::ai::ready(&crate::ai::SUBJECT);
        let r = tool(
            &mut s,
            "passport_photo",
            json!({"standard": "passport_35x45"}),
        );
        if ready {
            assert_ne!(r["isError"], json!(true), "{}", said(&r));
            let list = said(&tool(&mut s, "list_images", json!({})));
            assert!(list.contains("771"), "{list}");
        } else {
            assert_eq!(r["isError"], json!(true));
            assert!(
                said(&r).contains("Face finder") || said(&r).contains("BiRefNet"),
                "{}",
                said(&r)
            );
        }
    }

    /// #619: a folder is converted without any macro, or edited by steps
    /// given in the call, and the reply says what was written; nothing written
    /// is an error. (The assistant asked for "every picture as a small JPEG"
    /// was refused for want of a macro name, and claimed success when the
    /// folder was empty.)
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_folder_is_converted_with_or_without_a_macro() {
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(src.join("more")).unwrap();
        for n in ["a.png", "more/b.png"] {
            crate::formats::save(&src.join(n), &Image::new(400, 200, [200, 40, 40]), None).unwrap();
        }
        let mut s = Server::new();
        // Only converted: no name, no steps.
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": dst, "format": "jpg", "long_side": 100,
                   "suffix": "-small", "subfolders": true}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).starts_with("Converted 2 pictures"), "{}", said(&r));
        assert!(said(&r).contains("a-small.jpg"), "{}", said(&r));
        let out = crate::formats::load(&dst.join("more").join("b-small.jpg")).unwrap();
        assert_eq!((out.w, out.h), (100, 50));
        // Steps in the call, nothing kept.
        let again = dir.path().join("gray");
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": again, "format": "png",
                   "operation": "black_and_white"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let px = crate::formats::load(&again.join("a.png"))
            .unwrap()
            .get(5, 5);
        assert!(px[0] == px[1] && px[1] == px[2], "gray: {px:?}");
        let r = tool(&mut s, "macro", json!({"action": "list"}));
        assert!(
            !said(&r).contains("\"name\":\"steps\""),
            "nothing was kept: {}",
            said(&r)
        );
        // A name and steps together, an empty folder and a bad suffix are errors.
        for (why, args) in [
            (
                "both",
                json!({"action": "batch", "name": "x", "steps": [{"tool": "undo"}], "from": src, "to": dst}),
            ),
            (
                "operation and steps",
                json!({"action": "batch", "operation": "invert", "steps": [{"tool": "undo"}], "from": src, "to": dst}),
            ),
            (
                "empty",
                json!({"action": "batch", "from": dir.path().join("none"), "to": dst}),
            ),
            (
                "suffix",
                json!({"action": "batch", "from": src, "to": dst, "suffix": "../x"}),
            ),
        ] {
            let r = tool(&mut s, "macro", args);
            assert_eq!(r["isError"], json!(true), "{why}: {}", said(&r));
        }
        // A target: every copy exactly its size.
        let fitted = dir.path().join("fitted");
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": fitted, "format": "jpg",
                   "fit_for": "passport_2x2", "white_background": true}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let out = crate::formats::load(&fitted.join("a.jpg")).unwrap();
        assert_eq!((out.w, out.h), (600, 600));
        // The whole picture kept, with room around it, on white.
        let whole = dir.path().join("whole");
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": whole, "format": "png",
                   "fit_for": "product_photo", "keep_whole": true, "margin_percent": 10,
                   "white_background": true}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let out = crate::formats::load(&whole.join("a.png")).unwrap();
        assert_eq!((out.w, out.h), (2000, 2000));
        assert_eq!(out.get(1000, 1000), [200, 40, 40], "the picture, whole");
        assert_eq!(out.get(1000, 50), [255, 255, 255], "room above it");
        assert_eq!(out.get(50, 1000), [255, 255, 255], "and at the sides");
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": whole, "keep_whole": true}),
        );
        assert_eq!(r["isError"], json!(true), "keep_whole needs a target");
        for args in [
            json!({"action": "batch", "from": src, "to": fitted, "fit_for": "poster"}),
            json!({"action": "batch", "from": src, "to": fitted, "fit_for": "pin", "long_side": 100}),
        ] {
            assert_eq!(tool(&mut s, "macro", args)["isError"], json!(true));
        }
        std::fs::create_dir_all(dir.path().join("empty")).unwrap();
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": dir.path().join("empty"), "to": dst}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("no pictures"), "{}", said(&r));
    }

    /// UX-261: a macro that plays itself, directly or through others, is
    /// refused when kept and not played when one is already kept; a long
    /// chain of macros playing macros stops at the depth limit.
    #[test]
    fn a_macro_that_plays_itself_is_refused() {
        use crate::engine::macros::{self, Macro, Step};
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 8, "height": 6}));
        let plays = |n: &str| json!({"tool": "macro", "arguments": {"action": "play", "name": n}});
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "save", "name": "selfplay", "steps": [plays("selfplay")]}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("can't play itself"), "{}", said(&r));
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "save", "name": "A", "steps": [plays("B")]}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "save", "name": "B", "steps": [
                {"tool": "macro", "arguments": {"action": "batch", "name": "a", "from": "x", "to": "y"}}
            ]}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("B \u{2192} A \u{2192} B"), "{}", said(&r));
        // One kept before the check (an older file) is not played.
        let step = |n: &str| Step::tool("macro", json!({"action": "play", "name": n}));
        macros::save(&[
            Macro {
                name: "A".into(),
                steps: vec![step("B")],
            },
            Macro {
                name: "B".into(),
                steps: vec![step("A")],
            },
        ])
        .unwrap();
        for action in ["play", "batch"] {
            let r = tool(
                &mut s,
                "macro",
                json!({"action": action, "name": "A", "from": dir.path(), "to": dir.path().join("out")}),
            );
            assert!(
                said(&r).contains("can't play itself"),
                "{action}: {}",
                said(&r)
            );
        }
        // A chain deeper than the limit, with no loop, stops in words.
        let chain: Vec<Macro> = (0..12)
            .map(|k| Macro {
                name: format!("C{k}"),
                steps: vec![if k < 11 {
                    step(&format!("C{}", k + 1))
                } else {
                    Step::tool("select", json!({"shape": "none"}))
                }],
            })
            .collect();
        macros::save(&chain).unwrap();
        let r = tool(&mut s, "macro", json!({"action": "play", "name": "C0"}));
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("at most 8 deep"), "{}", said(&r));
        let r = tool(&mut s, "macro", json!({"action": "play", "name": "C5"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
    }

    /// AS-87: the assistant lists the lessons, starts one (a new
    /// picture with the problem, and what to teach), and checks the
    /// person's result: not fixed at the start, fixed once brightened.
    #[test]
    fn a_lesson_starts_and_checks_the_result() {
        let mut s = Server::new();
        let list = said(&tool(&mut s, "lesson", json!({"action": "list"})));
        assert!(list.contains("Fix a dark photo"), "{list}");
        let r = tool(
            &mut s,
            "lesson",
            json!({"action": "start", "lesson": "dark"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("underexposed") && said(&r).contains("show_panel"),
            "{}",
            said(&r)
        );
        let r = said(&tool(
            &mut s,
            "lesson",
            json!({"action": "check", "lesson": "dark"}),
        ));
        assert!(r.starts_with("Not fixed yet"), "{r}");
        tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": 2.5}}),
        );
        let r = said(&tool(
            &mut s,
            "lesson",
            json!({"action": "check", "lesson": "dark"}),
        ));
        assert!(r.starts_with("Fixed"), "{r}");
        let r = tool(
            &mut s,
            "lesson",
            json!({"action": "start", "lesson": "juggling"}),
        );
        assert!(
            said(&r).contains("the lessons are dark (Fix a dark photo)"),
            "{}",
            said(&r)
        );
        // AS-87: by title too; no call is written out for the model to copy.
        let r = said(&tool(
            &mut s,
            "lesson",
            json!({"action": "start", "lesson": "Straighten a crooked horizon"}),
        ));
        assert!(r.contains("Opened the lesson picture"), "{r}");
        assert!(!r.contains("lesson {"), "{r}");
    }

    /// UX-206: the ready-made "Heavy black dust" macro is listed
    /// and plays: a dark speck on a scan is gone; it cannot be deleted.
    #[test]
    fn the_ready_made_dust_macro_cleans_a_speck() {
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 64, "height": 48, "color": "#b4b4b4"}),
        );
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "box": [20, 20, 3, 3]}),
        );
        tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#141414"}}),
        );
        let list = said(&tool(&mut s, "macro", json!({"action": "list"})));
        assert!(
            list.contains("Heavy black dust") && list.contains("dust cleaner"),
            "{list}"
        );
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "play", "name": "heavy black dust"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let c = said(&tool(&mut s, "pick_color", json!({"x": 21, "y": 21})));
        assert!(c.contains("#b4b4b4"), "{c}");
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "delete", "name": "Heavy black dust"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
    }

    /// UX-205: Cutout with a transparent interior clears the hole
    /// on a layer above the bottom one, all but the shadow; on the bottom
    /// layer it is refused, with what to do instead.
    #[test]
    fn cutout_makes_a_transparent_hole_on_a_layer() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 60, "height": 60}));
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "box": [15, 15, 30, 30]}),
        );
        let args = json!({"operation": "cutout", "parameters": {"interior": "transparent", "shift": 6, "opacity": 100}});
        let r = tool(&mut s, "apply", args.clone());
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("bottom layer"), "{}", said(&r));
        tool(&mut s, "layer", json!({"action": "new"}));
        tool(&mut s, "select", json!({"shape": "all"}));
        tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#c03020"}}),
        );
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "box": [15, 15, 30, 30]}),
        );
        let r = tool(&mut s, "apply", args);
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        // The hole shows the white layer below, the shadow (from the upper
        // left) darkens its upper left edge, and outside it stays red.
        let mut px = |x: i64, y: i64| said(&tool(&mut s, "pick_color", json!({"x": x, "y": y})));
        let c = px(38, 38);
        assert!(c.contains("#ffffff"), "{c}");
        let c = px(16, 16);
        assert!(!c.contains("#ffffff"), "{c}");
        let c = px(5, 5);
        assert!(c.contains("#c03020"), "{c}");
    }

    /// UX-207: a light line on a scanned negative is removed; on an
    /// area too small, it says how large it must be.
    #[test]
    fn scratch_removal_fills_a_light_line() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 64, "height": 48, "color": "#606060"}),
        );
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "box": [30, 0, 1, 48]}),
        );
        tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#e6e6e6"}}),
        );
        tool(&mut s, "select", json!({"shape": "none"}));
        let r = tool(&mut s, "apply", json!({"operation": "scratch_removal"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let c = said(&tool(&mut s, "pick_color", json!({"x": 30, "y": 24})));
        assert!(c.contains("#606060"), "{c}");
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "box": [0, 0, 20, 20]}),
        );
        let r = tool(&mut s, "apply", json!({"operation": "scratch_removal"}));
        assert!(said(&r).contains("30 pixels"), "{}", said(&r));
    }

    /// UX-208: Frames grows the canvas by the frame and the mat on
    /// every side and adds a layer "Frame" with a hole over the picture.
    #[test]
    fn frames_grow_the_canvas_and_add_a_layer() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 200, "height": 100, "color": "#3366cc"}),
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "frame", "parameters": {"frame": "pine", "frame_size": "large", "mat_size": "small", "mat_color": "#e8e0d0"}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        // 200 / 8 = 25 frame, 200 / 32 = 6 mat.
        let info = said(&tool(&mut s, "image_info", json!({})));
        assert!(info.contains("262") && info.contains("162"), "{info}");
        let layers = said(&tool(&mut s, "layers", json!({})));
        assert!(layers.contains("\"Frame\""), "{layers}");
        let c = said(&tool(&mut s, "pick_color", json!({"x": 131, "y": 81})));
        assert!(c.contains("#3366cc"), "the picture shows: {c}");
        let c = said(&tool(&mut s, "pick_color", json!({"x": 2, "y": 81})));
        assert!(
            !c.contains("#3366cc") && !c.contains("#ffffff"),
            "the frame: {c}"
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "frame", "parameters": {"frame": "none"}}),
        );
        assert!(said(&r).contains("choose a frame or a mat"), "{}", said(&r));
    }

    /// UX-209: an agent draws a Picture hose stroke: stamps land
    /// where it starts and along it, nothing far from it; on a new
    /// transparent layer the stamps are what it covers.
    #[test]
    fn the_picture_hose_lays_stamps_along_a_stroke() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 400, "height": 300}));
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "picture_hose", "parameters": {"set": "fruits", "strokes": [[60, 150, 1], [340, 150, 1]], "spacing": 90, "size": 50}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let c = said(&tool(&mut s, "pick_color", json!({"x": 60, "y": 150})));
        assert!(!c.contains("#ffffff"), "a stamp at the start: {c}");
        let c = said(&tool(&mut s, "pick_color", json!({"x": 200, "y": 20})));
        assert!(c.contains("#ffffff"), "nothing far off: {c}");
        tool(&mut s, "layer", json!({"action": "new"}));
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "picture_hose", "parameters": {"set": "leaves1", "strokes": [[200, 250, 1]], "size": 40}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let c = said(&tool(&mut s, "pick_color", json!({"x": 200, "y": 250})));
        assert!(!c.contains("#ffffff"), "a leaf on the layer: {c}");
        let c = said(&tool(&mut s, "pick_color", json!({"x": 60, "y": 150})));
        assert!(!c.contains("#ffffff"), "the fruit still shows through: {c}");
    }

    /// UX-212: Mosaic tiles lay the picture in tiles of its own colors in
    /// light grout; Texture's Mosaic does too.
    #[test]
    fn mosaic_tiles_lay_the_picture_in_tiles() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 120, "height": 90, "color": "#2050c0"}),
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "mosaic_tiles", "parameters": {"tile_size": 16}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let picks: Vec<String> = (0..120)
            .step_by(3)
            .map(|x| said(&tool(&mut s, "pick_color", json!({"x": x, "y": 45}))))
            .collect();
        assert!(
            picks
                .iter()
                .any(|c| c.contains("#2050c0") || c.contains("#2")),
            "tiles: {picks:?}"
        );
        assert!(
            picks.iter().any(|c| !c.contains("#2050c0")),
            "grout: {picks:?}"
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "texture", "parameters": {"kind": "mosaic"}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
    }

    /// UX-210: Craquelure cracks a flat picture: dark hairlines around
    /// islands of the paint's own color; Texture's Cracks does too.
    #[test]
    fn craquelure_cracks_the_paint() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 120, "height": 90, "color": "#c8b996"}),
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "craquelure", "parameters": {"crack_spacing": 20}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let cracked = (0..120)
            .step_by(2)
            .filter(|&x| {
                !said(&tool(&mut s, "pick_color", json!({"x": x, "y": 45}))).contains("#c8b996")
            })
            .count();
        assert!(cracked > 3, "cracks across the middle row: {cracked}");
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "texture", "parameters": {"kind": "cracks"}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let h = said(&tool(&mut s, "image_info", json!({})));
        assert!(h.contains("Craquelure") && h.contains("Texture"), "{h}");
    }

    /// L-18: an agent locks the active layer's pixels; an operation is
    /// refused with words about the lock, the layers list shows it, and
    /// unlocking lets it run.
    #[test]
    fn an_agent_locks_and_unlocks_a_layer() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 20, "height": 10}));
        let r = tool(&mut s, "layer", json!({"action": "lock", "lock": "pixels"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "apply", json!({"operation": "invert"}));
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("pixels are locked"), "{}", said(&r));
        let list: Value = serde_json::from_str(&said(&tool(&mut s, "layers", json!({})))).unwrap();
        assert_eq!(
            list["layers_bottom_first"][0]["locks"],
            json!(["pixels"]),
            "{list}"
        );
        let r = tool(&mut s, "layer", json!({"action": "lock", "lock": "pixels"}));
        assert!(said(&r).contains("already on"), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "lock", "lock": "everything"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        tool(
            &mut s,
            "layer",
            json!({"action": "unlock", "lock": "pixels"}),
        );
        let r = tool(&mut s, "apply", json!({"operation": "invert"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
    }

    /// AS-134: an operation's reply says what the editor finds in the
    /// result: a darkening that makes the picture too dark names it with
    /// the call that fixes it, and the brightening after says it is fixed.
    #[test]
    fn the_reply_says_what_the_operation_fixed_or_made() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": -3.0}}),
        );
        let said_dark = said(&r);
        assert!(
            said_dark.contains("new: too dark (underexposed): light {\"exposure\":1.5}"),
            "{said_dark}"
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": 3.0}}),
        );
        assert!(
            said(&r).contains("no longer found: too dark (underexposed)"),
            "{}",
            said(&r)
        );
    }

    /// AS-134: following the editor's own call for a dark picture with
    /// nothing bright in it ends the problem in at most two steps (its
    /// amount was the 0.3 floor and did not, over and over).
    #[test]
    fn the_brighten_the_editor_names_finishes_the_job() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        let mut r = said(&tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": -3.3}}),
        ));
        let mut steps = 0;
        while let Some(at) = r.find("too dark (underexposed): light ") {
            let rest = &r[at + "too dark (underexposed): light ".len()..];
            let params: Value = serde_json::from_str(&rest[..=rest.find('}').unwrap()]).unwrap();
            r = said(&tool(
                &mut s,
                "apply",
                json!({"operation": "light", "parameters": params}),
            ));
            steps += 1;
            assert!(steps <= 2, "still too dark after {steps} steps: {r}");
        }
        assert!(
            steps >= 1,
            "the darkened picture was not found too dark: {r}"
        );
    }

    /// A big picture's reply waits for two looks at it, not much longer.
    #[test]
    #[ignore = "timing: cargo test --release -- --ignored looking_at_a_big_result"]
    fn looking_at_a_big_result_is_quick() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 6000, "height": 4000}));
        let t = std::time::Instant::now();
        tool(&mut s, "apply", json!({"operation": "invert"}));
        eprintln!("apply with the looks: {:?}", t.elapsed());
    }

    /// L-131 to L-134: an agent adds, changes, switches off, removes and
    /// clears layer styles; the layers list shows them; mistakes are
    /// refused in words.
    #[test]
    fn an_agent_works_with_layer_styles() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 20, "height": 10}));
        let styles = |s: &mut Server| -> Value {
            let list: Value = serde_json::from_str(&said(&tool(s, "layers", json!({})))).unwrap();
            list["layers_bottom_first"][0]["styles"].clone()
        };
        assert!(styles(&mut s).is_null(), "none listed at first");
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_style", "style": "stroke"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_style", "style": "stroke"}),
        );
        assert_eq!(r["isError"], json!(true), "twice: {}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_style", "style": "sparkles"}),
        );
        assert!(
            said(&r).contains("drop_shadow"),
            "names the choices: {}",
            said(&r)
        );
        let r = tool(&mut s, "layer", json!({"action": "add_style"}));
        assert_eq!(r["isError"], json!(true));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "set_style", "style": "stroke", "settings": {"size": 9, "color": "#00ff00"}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let st = styles(&mut s);
        assert_eq!(st[0]["kind"], "stroke");
        assert_eq!(st[0]["settings"]["size"], 9);
        assert_eq!(st[0]["settings"]["color"], "#00ff00");
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "set_style", "style": "stroke", "settings": {"sparkle": 1}}),
        );
        assert!(said(&r).contains("no setting"), "{}", said(&r));
        tool(
            &mut s,
            "layer",
            json!({"action": "set_style", "style": "stroke", "enabled": false}),
        );
        assert_eq!(styles(&mut s)[0]["enabled"], false);
        assert_eq!(styles(&mut s)[0]["settings"]["size"], 9, "settings kept");
        // The picture shows an enabled stroke and not a disabled one.
        tool(
            &mut s,
            "layer",
            json!({"action": "remove_style", "style": "stroke"}),
        );
        assert!(styles(&mut s).is_null());
        tool(
            &mut s,
            "layer",
            json!({"action": "add_style", "style": "drop_shadow"}),
        );
        tool(&mut s, "layer", json!({"action": "clear_styles"}));
        assert!(styles(&mut s).is_null());
        // An adjustment layer takes none.
        tool(
            &mut s,
            "layer",
            json!({"action": "add_adjustment", "operation": "invert"}),
        );
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_style", "style": "stroke"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
    }

    #[test]
    fn layers_polygon_and_saving_work_through_the_tools() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        for action in ["new", "duplicate", "move_up", "move_down"] {
            let r = tool(&mut s, "layer", json!({"action": action}));
            assert_ne!(r["isError"], json!(true), "{action}: {}", said(&r));
        }
        let r = tool(&mut s, "layer", json!({"action": "hide", "index": 1}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "layer", json!({"action": "hide", "index": 1}));
        assert!(said(&r).contains("already hidden"), "{}", said(&r));
        let r = tool(&mut s, "layer", json!({"action": "show", "index": 1}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "layer", json!({"action": "show", "index": 9}));
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("no layer 9"), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "rename", "index": 1, "name": "Sky"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "set_opacity", "index": 1, "opacity": 50}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));

        let r = tool(
            &mut s,
            "select",
            json!({"shape": "polygon", "points": [[2, 2], [30, 4], [15, 25]]}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "polygon", "points": [[2, 2], [30, 4]]}),
        );
        assert!(said(&r).contains("at least 3 points"), "{}", said(&r));
        let r = tool(&mut s, "select", json!({"shape": "polygon"}));
        assert!(said(&r).contains("points"), "{}", said(&r));

        // Flat, with a quality, and layered.
        let jpg = dir.path().join("a.jpg");
        let r = tool(&mut s, "save_image", json!({"path": jpg, "quality": 70}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("flattened"), "{}", said(&r));
        assert!(jpg.is_file());
        let ora = dir.path().join("a.ora");
        let r = tool(&mut s, "save_image", json!({"path": ora}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(ora.is_file());
        // An existing other file needs overwrite; an unknown type is refused.
        let png = dir.path().join("b.png");
        std::fs::write(&png, b"x").unwrap();
        let r = tool(&mut s, "save_image", json!({"path": png}));
        assert!(said(&r).contains("overwrite: true"), "{}", said(&r));
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": png, "overwrite": true}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": dir.path().join("c.xyz")}),
        );
        assert!(said(&r).contains("unknown file type"), "{}", said(&r));
        // Every type that is written is named, each once.
        for f in Format::ALL {
            let ext = format!(".{}", f.extensions()[0]);
            assert_eq!(said(&r).matches(&ext).count(), 1, "{ext}: {}", said(&r));
        }

        let r = tool(&mut s, "layer", json!({"action": "merge_down"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "layer", json!({"action": "flatten"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
    }

    /// Coverage and robustness: a fixed-seed run of random tool calls with
    /// random (often wrong) arguments never panics, and every reply is a
    /// JSON-RPC result or error. (Tools that write files or need a model are
    /// left out.)
    #[test]
    fn random_tool_calls_never_panic() {
        // (PIXTORIUM_FUZZ_SEED: another run, to look for what seed 7 misses.)
        let seed = std::env::var("PIXTORIUM_FUZZ_SEED")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(7);
        let mut rng = crate::core::LcgRand::new(seed);
        let mut pick = |n: usize| rng.rand() as usize % n;
        let ops: Vec<&str> = catalog::all().map(|o| o.name).collect();
        let tools = [
            "new_image",
            "list_images",
            "image_info",
            "view_image",
            "pick_color",
            "select",
            "apply",
            "layers",
            "layer",
            "undo",
            "redo",
            "split_channels",
            "list_operations",
            "close_image",
            "marketplace_check",
        ];
        let shapes = ["rectangle", "ellipse", "polygon", "all", "none", "invert"];
        let actions = [
            "new",
            "duplicate",
            "delete",
            "move_up",
            "move_down",
            "merge_down",
            "flatten",
            "select",
            "show",
            "hide",
            "rename",
            "set_opacity",
            "set_blend",
            "add_mask",
            "delete_mask",
            "invert_mask",
            "add_adjustment",
            "move",
            "add_text",
            "bogus",
        ];
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 48, "height": 32}));
        for i in 0..400 {
            let mut args = serde_json::Map::new();
            let mut put = |k: &str, v: Value| {
                args.insert(k.to_string(), v);
            };
            let num = |n: usize| -> Value {
                match n % 6 {
                    0 => json!(0),
                    1 => json!(-5),
                    2 => json!(7),
                    3 => json!(31),
                    4 => json!(5000),
                    _ => json!(2.5),
                }
            };
            for key in [
                "x", "y", "width", "height", "index", "steps", "radius", "feather", "opacity",
                "size",
            ] {
                if pick(5) == 0 {
                    put(key, num(pick(6)));
                }
            }
            let tool_name = tools[pick(tools.len())];
            match tool_name {
                "select" => {
                    put("shape", json!(shapes[pick(shapes.len())]));
                    if pick(2) == 0 {
                        put("points", json!([[1, 1], [20, 3], [pick(40), pick(30)]]));
                    }
                }
                "apply" => {
                    put("operation", json!(ops[pick(ops.len())]));
                    if pick(2) == 0 {
                        put(
                            "parameters",
                            json!({"amount": num(pick(6)), "size": num(pick(6))}),
                        );
                    }
                }
                "layer" => put("action", json!(actions[pick(actions.len())])),
                "new_image" => {
                    // Keep the picture small: only sizes that are cheap.
                    put("width", json!(8 + pick(40)));
                    put("height", json!(8 + pick(40)));
                }
                "view_image" => put("max_size", json!(64)),
                "marketplace_check" => {
                    let stores = ["amazon", "ebay", "etsy", "shopify", "bogus"];
                    put("store", json!(stores[pick(stores.len())]));
                    // (A fix makes a 2000-pixel picture: only now and then.)
                    if pick(12) == 0 {
                        put("fix", json!(true));
                    }
                }
                _ => {}
            }
            if matches!(tool_name, "close_image") && pick(3) != 0 {
                continue;
            }
            let line = json!({"jsonrpc": "2.0", "id": i, "method": "tools/call",
                "params": {"name": tool_name, "arguments": Value::Object(args)}})
            .to_string();
            let reply = s.handle_line(&line).expect("a reply");
            let v: Value = serde_json::from_str(&reply).expect("JSON");
            assert!(
                v.get("result").is_some() || v.get("error").is_some(),
                "call {i} {tool_name}: {reply}"
            );
        }
    }

    /// Coverage: selecting by color and refining an edge, adjustment layers
    /// added and changed (and refused for an unknown operation), layer masks
    /// refined, layers moved and matched, text layers set.
    #[test]
    fn selections_adjustments_masks_and_text_work_through_the_tools() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        // The new picture is one flat color: a click selects all of it.
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "color", "x": 5, "y": 5, "tolerance": 20, "contiguous": false}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "color", "x": 500, "y": 5}),
        );
        assert!(said(&r).contains("outside the image"), "{}", said(&r));
        let r = tool(&mut s, "select", json!({"shape": "refine", "radius": 4}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        tool(&mut s, "select", json!({"shape": "none"}));
        let r = tool(&mut s, "select", json!({"shape": "refine"}));
        assert!(said(&r).contains("make a selection first"), "{}", said(&r));

        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_adjustment", "operation": "light", "parameters": {"exposure": 0.5}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "set_adjustment", "parameters": {"exposure": -0.5}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "layer", json!({"action": "add_adjustment"}));
        assert!(said(&r).contains("give an operation"), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_adjustment", "operation": "no_such_op"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        // AE-11: a model's work is a step, never an adjustment layer.
        for op in crate::engine::catalog::NOT_ADJUSTMENTS {
            let r = tool(
                &mut s,
                "layer",
                json!({"action": "add_adjustment", "operation": op}),
            );
            assert_eq!(r["isError"], json!(true), "{op}: {}", said(&r));
            assert!(said(&r).contains("Use apply"), "{op}: {}", said(&r));
        }

        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 2, "y": 2, "width": 20, "height": 20}),
        );
        for call in [
            json!({"action": "select", "index": 0}),
            json!({"action": "duplicate"}),
            json!({"action": "add_mask"}),
            json!({"action": "refine_mask", "radius": 3}),
            json!({"action": "harden_mask"}),
            json!({"action": "invert_mask"}),
            json!({"action": "move", "dx": 3, "dy": -2}),
            json!({"action": "transform", "scale": 1.5, "degrees": 10, "dx": 2}),
            json!({"action": "match_below", "strength": 50}),
            json!({"action": "delete_mask"}),
        ] {
            let r = tool(&mut s, "layer", call.clone());
            assert_ne!(r["isError"], json!(true), "{call}: {}", said(&r));
        }
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_text", "text": "Hi", "x": 3, "y": 3}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "set_text", "text": "Hello"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "layer", json!({"action": "bogus"}));
        assert!(
            said(&r).contains("`action` is one of its") && said(&r).contains("not `bogus`"),
            "{}",
            said(&r)
        );
    }

    /// AS-40: the unknown-tool error lists the real tools.
    #[test]
    fn an_unknown_tool_lists_the_real_ones() {
        let e = unknown_tool("set_adjustment");
        assert!(e.contains("\"set_adjustment\""), "{e}");
        for tool in ["select", "apply", "layer", "view_image", "undo"] {
            assert!(e.contains(tool), "{e} lacks {tool}");
        }
    }

    #[test]
    fn handshake_and_tool_list() {
        let mut s = Server::new();
        let r = call(
            &mut s,
            1,
            "initialize",
            json!({"protocolVersion": "2025-03-26"}),
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert!(
            s.handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .is_none()
        );
        let r = call(&mut s, 2, "tools/list", json!({}));
        assert!(r["result"]["tools"].as_array().unwrap().len() >= 10);
        // AS-37: agents get the workflow in the server's instructions.
        for word in [
            "ruler: true",
            "cells",
            "remove_object",
            "generate_material",
            "structuredContent",
            "feather about 2%",
        ] {
            assert!(INSTRUCTIONS.contains(word), "instructions lack {word}");
        }
    }

    /// AS-6: every call says which History steps it made; AS-20: and
    /// where the selection was.
    #[test]
    fn calls_report_their_steps_and_region() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 10, "y": 8, "width": 20, "height": 10}),
        );
        assert_eq!(r["structuredContent"]["steps"], json!(["Select rectangle"]));
        assert_eq!(r["structuredContent"]["selected"], json!(6.5));
        let r = tool(&mut s, "apply", json!({"operation": "invert"}));
        assert_eq!(r["structuredContent"]["steps"], json!(["Invert"]));
        assert_eq!(
            r["structuredContent"]["region"],
            json!({"x": 10, "y": 8, "width": 20, "height": 10})
        );
        let r = tool(&mut s, "view_image", json!({"max_size": 64}));
        assert_eq!(r["structuredContent"]["steps"], json!([]));
        let r = tool(&mut s, "undo", json!({}));
        assert_eq!(r["structuredContent"]["steps"], json!(["Undo: Invert"]));
        assert_eq!(
            steps_made(
                &["A".into(), "B".into()],
                &["A".into(), "C".into(), "D".into()]
            ),
            ["Undo: B", "C", "D"]
        );
    }

    /// AS-41: a rectangle given as `box` selects like x, y, width, height.
    #[test]
    fn a_box_selects_a_rectangle_too() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "box": [10, 8, 20, 10]}),
        );
        assert_eq!(r["structuredContent"]["selected"], json!(6.5), "{r}");
        let bad = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "box": [1, 2]}),
        );
        assert!(
            bad.to_string().contains("expected [x, y, width, height]"),
            "{bad}"
        );
        let none = tool(&mut s, "select", json!({"shape": "rectangle"}));
        assert!(
            none.to_string().contains("give x, y, width and height"),
            "{none}"
        );
    }

    /// AS-54: an unknown look lists the real ones.
    #[test]
    fn an_unknown_look_lists_the_real_ones() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 8, "height": 8}));
        let r = tool(
            &mut s,
            "looks",
            json!({"action": "apply", "name": "Vintage"}),
        );
        let t = r.to_string();
        assert!(
            t.contains("faded_film") && t.contains("sepia") && t.contains("vivid"),
            "{t}"
        );
        assert!(t.contains("For an old-photo style"), "{t}");
        let r = tool(&mut s, "looks", json!({"action": "apply", "name": "Sepia"}));
        assert_eq!(r["isError"], false, "{r}");
    }

    /// AS-60: with layers, apply says which layer it changed.
    #[test]
    fn apply_says_which_layer_it_changed() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 8, "height": 8}));
        let r = tool(&mut s, "apply", json!({"operation": "invert"}));
        assert!(!r.to_string().contains("active layer"), "{r}");
        tool(&mut s, "layer", json!({"action": "add_text", "text": "Hi"}));
        let r = tool(&mut s, "apply", json!({"operation": "invert"}));
        assert!(
            r.to_string()
                .contains("on the active layer \\\"Hi\\\" only"),
            "{r}"
        );

        let r = tool(&mut s, "apply", json!({"operation": "border"}));
        assert!(
            !r.to_string().contains("active layer"),
            "geometry is every layer: {r}"
        );
    }

    /// UX-123: a circle around something is select + stroke, also on a
    /// transparent layer, and the line reaches outside the selection.
    #[test]
    fn a_circle_is_a_selection_and_a_stroke() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 80, "height": 60, "color": "#003366"}),
        );
        tool(&mut s, "layer", json!({"action": "new"}));
        tool(
            &mut s,
            "select",
            json!({"shape": "ellipse", "x": 20, "y": 10, "width": 40, "height": 40}),
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "stroke", "parameters": {"width": 4, "color": "#ff0000", "position": "outside"}}),
        );
        assert_eq!(r["isError"], false, "{r}");
        // Left of the ellipse's edge (x = 20, y = 30) is outside the selection.
        let c = tool(&mut s, "pick_color", json!({"x": 18, "y": 30}));
        assert!(
            c["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("#ff0000"),
            "{c}"
        );
        let inside = tool(&mut s, "pick_color", json!({"x": 40, "y": 30}));
        assert!(
            inside["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("#003366"),
            "{inside}"
        );
    }

    /// UX-149: an export scaled down by long_side says the copy's
    /// size and the picture's; one at the picture's size says nothing.
    #[test]
    fn an_export_that_scales_down_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 3000, "height": 2000}));
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": dir.path().join("small.jpg"), "long_side": 1000}),
        );
        assert!(
            said(&r).contains("at 1000 × 667 px, scaled down from 3000 × 2000"),
            "{}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": dir.path().join("same.jpg"), "quality": 70}),
        );
        assert!(!said(&r).contains("scaled down"), "{}", said(&r));
        assert_eq!(formats::export_size(3000, 2000, 1000), (1000, 667));
        assert_eq!(formats::export_size(300, 200, 1000), (300, 200));
        assert_eq!(formats::export_size(300, 200, 0), (300, 200));
    }

    /// UX-150: color_range selects by closeness to a color, by hex
    /// or sampled at a point, as a soft selection over the whole picture.
    #[test]
    fn select_color_range_shape() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 20}));
        // White, with the right half inverted to black.
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 20, "y": 0, "width": 20, "height": 20}),
        );
        tool(&mut s, "apply", json!({"operation": "invert"}));
        tool(&mut s, "select", json!({"shape": "none"}));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "color_range", "color": "#ffffff"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        let sel = &info["selection"];
        assert_eq!(
            (sel["x"].as_u64(), sel["width"].as_u64()),
            (Some(0), Some(20)),
            "{info}"
        );
        // Sampled at a point on the inverted half, with a tight fuzziness.
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "color_range", "x": 30, "y": 10, "fuzziness": 2}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert_eq!(info["selection"]["x"].as_u64(), Some(20), "{info}");
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "color_range", "color": "blue"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
    }

    /// UX-306: a graduated filter's area, then an adjustment through it.
    #[test]
    fn gradient_selections_drive_a_graduated_adjustment() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 40}));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "linear_gradient", "position": 50, "feather_percent": 0}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            !said(&r).contains("ignored"),
            "its settings are known: {}",
            said(&r)
        );
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert_eq!(info["selection"]["height"].as_u64(), Some(20), "{info}");
        // Darken through it: the top changes, the bottom stays white.
        tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": -2.0}}),
        );
        let top = tool(&mut s, "pick_color", json!({"x": 20, "y": 2}));
        let bottom = tool(&mut s, "pick_color", json!({"x": 20, "y": 37}));
        assert_ne!(
            said(&top),
            said(&bottom),
            "{} / {}",
            said(&top),
            said(&bottom)
        );
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "radial_gradient", "oval_width": 50, "oval_height": 50, "feather_percent": 0}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "radial_gradient", "angle": "x"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
    }

    /// UX-151: save keeps the selection under a name without a
    /// history step, load brings it back, errors name what is kept, and
    /// image_info lists the names.
    #[test]
    fn select_save_and_load() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 20}));
        let r = tool(&mut s, "select", json!({"shape": "save", "name": "a"}));
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("make a selection first"), "{}", said(&r));
        let r = tool(&mut s, "select", json!({"shape": "load", "name": "a"}));
        assert!(said(&r).contains("no saved selections"), "{}", said(&r));
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 5, "y": 5, "width": 10, "height": 10}),
        );
        let r = tool(&mut s, "select", json!({"shape": "save", "name": "box"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("Kept: box"), "{}", said(&r));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert_eq!(info["saved_selections"], json!(["box"]), "{info}");
        assert_eq!(
            info["history"].as_array().unwrap().last().unwrap(),
            "Select rectangle",
            "saving is not a step"
        );
        tool(&mut s, "select", json!({"shape": "none"}));
        let r = tool(&mut s, "select", json!({"shape": "load", "name": "nope"}));
        assert!(said(&r).contains("kept: box"), "{}", said(&r));
        let r = tool(&mut s, "select", json!({"shape": "load", "name": "box"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert_eq!(
            (
                info["selection"]["x"].as_u64(),
                info["selection"]["width"].as_u64()
            ),
            (Some(5), Some(10)),
            "{info}"
        );
        assert_eq!(
            info["history"].as_array().unwrap().last().unwrap(),
            "Load selection box"
        );
    }

    /// UX-152: dodge_burn is an operation agents can call, with a
    /// range, and it changes the picture only in the direction asked.
    #[test]
    fn dodge_burn_through_apply() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 8, "height": 8}));
        tool(&mut s, "apply", json!({"operation": "invert"})); // black
        tool(
            &mut s,
            "apply",
            json!({"operation": "light", "parameters": {"exposure": 0.5}}),
        );
        let mean = |s: &mut Server| {
            let info: Value =
                serde_json::from_str(&said(&tool(s, "image_info", json!({})))).unwrap();
            info["whole_image"]["mean_rgb"][0].as_i64().unwrap()
        };
        let before = mean(&mut s);
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "dodge_burn", "parameters": {"amount": 60, "range": "shadows"}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(mean(&mut s) >= before, "dodge never darkens");
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "dodge_burn", "parameters": {"range": "bogus"}}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
    }

    /// UX-153: add_curves_file reads a Photoshop .acv and adds a
    /// curves layer per curve that changes something, named after the file.
    #[test]
    fn add_curves_file_adds_layers() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = 1u16.to_be_bytes().to_vec();
        b.extend(4u16.to_be_bytes());
        let curves: [&[(u16, u16)]; 4] = [
            &[(0, 0), (60, 90), (255, 255)],
            &[(0, 0), (255, 255)],
            &[(0, 0), (255, 255)],
            &[(0, 0), (255, 200)],
        ];
        for c in curves {
            b.extend((c.len() as u16).to_be_bytes());
            for (o, i) in c {
                b.extend(o.to_be_bytes());
                b.extend(i.to_be_bytes());
            }
        }
        let f = dir.path().join("Warm.acv");
        std::fs::write(&f, &b).unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 16, "height": 16}));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_curves_file", "path": f}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("Added 2 curves adjustment layers from Warm: all, blue"),
            "{}",
            said(&r)
        );
        let layers = tool(&mut s, "layers", json!({}));
        let list = said(&layers);
        assert!(
            list.contains("Warm (all)") && list.contains("Warm (blue)"),
            "{list}"
        );
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_curves_file", "path": dir.path().join("nope.acv")}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        let bad = dir.path().join("bad.acv");
        std::fs::write(&bad, b"nonsense").unwrap();
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_curves_file", "path": bad}),
        );
        assert!(said(&r).contains("isn't a Curves file"), "{}", said(&r));
    }

    /// UX-156: add_levels_file reads a Photoshop .alv and adds a levels
    /// layer per set that changes something, named after the file.
    #[test]
    fn add_levels_file_adds_layers() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = 2u16.to_be_bytes().to_vec();
        for k in 0..29 {
            let rec: [u16; 5] = match k {
                0 => [10, 240, 0, 255, 120],
                3 => [0, 255, 0, 200, 100],
                _ => [0, 255, 0, 255, 100],
            };
            for v in rec {
                b.extend(v.to_be_bytes());
            }
        }
        let f = dir.path().join("Matte.alv");
        std::fs::write(&f, &b).unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 16, "height": 16}));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_levels_file", "path": f}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("Added 2 levels adjustment layers from Matte: rgb, blue"),
            "{}",
            said(&r)
        );
        let list = said(&tool(&mut s, "layers", json!({})));
        assert!(
            list.contains("Matte (rgb)") && list.contains("Matte (blue)"),
            "{list}"
        );
        let bad = dir.path().join("bad.alv");
        std::fs::write(&bad, b"nonsense").unwrap();
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_levels_file", "path": bad}),
        );
        assert!(said(&r).contains("isn't a Levels file"), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_levels_file", "path": dir.path().join("nope.alv")}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
    }

    /// UX-157: add_lightroom_file turns a Lightroom preset into
    /// adjustment layers named after the preset and says what it left out.
    #[test]
    fn add_lightroom_file_adds_layers() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("matte.xmp");
        std::fs::write(
            &f,
            r#"<x:xmpmeta><rdf:Description crs:Name="Matte film" crs:Exposure2012="+0.3" crs:Contrast2012="-10" crs:Vibrance="+12" crs:Sharpness="30"/></x:xmpmeta>"#,
        )
        .unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 16, "height": 16}));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_lightroom_file", "path": f}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let t = said(&r);
        assert!(
            t.contains(
                "Added 2 adjustment layers from the Lightroom preset Matte film: light, vibrance"
            ),
            "{t}"
        );
        assert!(t.contains("Not applied: the sharpening"), "{t}");
        let list = said(&tool(&mut s, "layers", json!({})));
        assert!(
            list.contains("Matte film (light)") && list.contains("Matte film (vibrance)"),
            "{list}"
        );
        let old = dir.path().join("old.xmp");
        std::fs::write(&old, r#"<d crs:Exposure="+0.5"/>"#).unwrap();
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_lightroom_file", "path": old}),
        );
        assert!(said(&r).contains("older (2010) process"), "{}", said(&r));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_lightroom_file", "path": dir.path().join("nope.xmp")}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
    }

    /// UX-148: expand, contract, smooth and border need a selection,
    /// take an amount, and say what is selected afterward.
    #[test]
    fn select_modify_shapes() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 60, "height": 40}));
        let r = tool(&mut s, "select", json!({"shape": "expand", "amount": 3}));
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).contains("make a selection first"), "{}", said(&r));
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 20, "y": 10, "width": 10, "height": 10}),
        );
        let r = tool(&mut s, "select", json!({"shape": "contract", "amount": 2}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        let sel = &info["selection"];
        assert_eq!(
            (
                sel["x"].as_u64(),
                sel["y"].as_u64(),
                sel["width"].as_u64(),
                sel["height"].as_u64()
            ),
            (Some(22), Some(12), Some(6), Some(6)),
            "{info}"
        );
        assert!(
            info["history"].as_array().is_some_and(|h| h
                .iter()
                .any(|e| e.as_str() == Some("Contract selection by 2 px"))),
            "{info}"
        );
        let r = tool(&mut s, "select", json!({"shape": "expand", "amount": 2}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "select", json!({"shape": "border", "amount": 2}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "select", json!({"shape": "smooth", "amount": 50}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        // Smoothing a thin band away deselects, like an empty result anywhere.
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert!(info["selection"].is_null(), "{info}");
    }

    /// F-13: a JPEG's details are kept by save_image, left out with
    /// strip_metadata, and a TIFF save says they are not kept.
    #[test]
    fn save_image_keeps_the_photo_details() {
        use formats::metadata::{self, Metadata};
        let dir = tempfile::tempdir().unwrap();
        let mut exif = b"II*\0\x08\0\0\0\x01\0".to_vec();
        exif.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        let m = Metadata {
            exif: Some(exif.clone()),
            xmp: Some(b"<x:xmpmeta/>".to_vec()),
        };
        let jpeg = metadata::write(
            formats::encode(&Image::new(30, 20, [10, 200, 30]), Format::Jpeg).unwrap(),
            Format::Jpeg,
            &m,
        );
        let src = dir.path().join("camera.jpg");
        std::fs::write(&src, &jpeg).unwrap();
        let mut s = Server::new();
        tool(&mut s, "open_image", json!({"path": src}));
        tool(&mut s, "apply", json!({"operation": "invert"}));
        let out = dir.path().join("kept.png");
        let r = tool(&mut s, "save_image", json!({"path": &out}));
        assert!(!said(&r).contains("NOTE"), "{}", said(&r));
        assert_eq!(metadata::read(&std::fs::read(&out).unwrap()), m);
        let out = dir.path().join("bare.jpg");
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &out, "strip_metadata": true}),
        );
        assert!(said(&r).starts_with("Exported a copy"), "{}", said(&r));
        assert!(metadata::read(&std::fs::read(&out).unwrap()).is_empty());
        let out = dir.path().join("flat.tif");
        let r = tool(&mut s, "save_image", json!({"path": &out}));
        assert!(
            said(&r).contains("Photo details (camera, copyright) are not kept in a TIFF file"),
            "{}",
            said(&r)
        );
        // A project file keeps them, and they come back when it opens; with
        // strip_metadata it keeps none.
        let out = dir.path().join("project.ora");
        let r = tool(&mut s, "save_image", json!({"path": &out}));
        assert!(!said(&r).contains("NOTE"), "{}", said(&r));
        let back = formats::ora::decode(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(back.metadata, m);
        let out = dir.path().join("bare.ora");
        tool(
            &mut s,
            "save_image",
            json!({"path": &out, "strip_metadata": true}),
        );
        let back = formats::ora::decode(&std::fs::read(&out).unwrap()).unwrap();
        assert!(back.metadata.is_empty());
    }

    /// F-8: exporting a copy (quality or long_side) leaves the picture
    /// unsaved and not tied to the copy; a plain save still ties it.
    #[test]
    fn an_exported_copy_is_not_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        tool(&mut s, "apply", json!({"operation": "invert"}));
        let copy = dir.path().join("small.jpg");
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": copy, "quality": 50, "long_side": 20}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).starts_with("Exported a copy"), "{}", said(&r));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert_eq!(info["unsaved_changes"], json!(true), "{info}");
        assert!(info["path"].is_null(), "{info}");
        // UX-308: output sharpening is an export option, with a clear error.
        let sharp = dir.path().join("sharp.png");
        let plain = dir.path().join("plain.png");
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 0, "y": 0, "width": 20, "height": 30}),
        );
        // A mid-gray beside the black: neither side is at its limit.
        tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#808080"}}),
        );
        tool(&mut s, "select", json!({"shape": "none"}));
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &plain, "long_side": 30}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &sharp, "long_side": 30, "sharpen": "high"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(!said(&r).contains("ignored"), "{}", said(&r));
        assert_ne!(
            std::fs::read(&plain).unwrap(),
            std::fs::read(&sharp).unwrap(),
            "sharpening changed the copy"
        );
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &sharp, "sharpen": "extreme"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        // Quality means something for JPEG and WebP (F-12); the others say so.
        let webp = dir.path().join("q.webp");
        let r = tool(&mut s, "save_image", json!({"path": &webp, "quality": 40}));
        assert!(!said(&r).contains("NOTE"), "{}", said(&r));
        let lossless = dir.path().join("l.webp");
        tool(
            &mut s,
            "save_image",
            json!({"path": &lossless, "quality": 100}),
        );
        let (small, big) = (
            std::fs::metadata(&webp).unwrap().len(),
            std::fs::metadata(&lossless).unwrap().len(),
        );
        // A flat 40x30 picture: the lossy file is still the smaller one.
        assert!(small < big, "lossy {small} vs lossless {big}");
        assert!(formats::load(&webp).is_ok());
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": dir.path().join("q.png"), "quality": 40}),
        );
        assert!(
            said(&r).contains("quality applies to JPEG, WebP and AVIF only"),
            "{}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": dir.path().join("q.jpg"), "quality": 40}),
        );
        assert!(!said(&r).contains("applies to JPEG only"), "{}", said(&r));
        let whole = dir.path().join("whole.png");
        tool(&mut s, "save_image", json!({"path": whole}));
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert_eq!(info["unsaved_changes"], json!(false), "{info}");
    }

    /// AC-11: `save_image` can put a watermark on a copy, and says why when
    /// it cannot.
    #[test]
    fn an_exported_copy_can_carry_a_watermark() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 300, "height": 200}));
        tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#303030"}}),
        );
        let plain = dir.path().join("plain.png");
        let marked = dir.path().join("marked.png");
        tool(&mut s, "save_image", json!({"path": &plain, "quality": 90}));
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &marked, "watermark": {"text": "© Anna Lee", "size_percent": 10, "opacity": 100}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(said(&r).starts_with("Exported a copy"), "{}", said(&r));
        assert!(!said(&r).contains("ignored"), "{}", said(&r));
        let (a, b) = (
            formats::load(&plain).unwrap(),
            formats::load(&marked).unwrap(),
        );
        let differs = |x0: usize, x1: usize, y0: usize, y1: usize| {
            (y0..y1).any(|y| (x0..x1).any(|x| a.px[y * a.w + x] != b.px[y * b.w + x]))
        };
        assert!(differs(150, 300, 100, 200), "letters in the bottom right");
        assert!(
            !differs(0, 150, 0, 100),
            "the rest of the copy is untouched"
        );
        // The corner is a choice.
        let tl = dir.path().join("tl.png");
        tool(
            &mut s,
            "save_image",
            json!({"path": &tl, "watermark": {"text": "Hi", "corner": "top-left", "size_percent": 10, "opacity": 100}}),
        );
        let c = formats::load(&tl).unwrap();
        assert!(
            (0..100).any(|y| (0..150).any(|x| a.px[y * a.w + x] != c.px[y * c.w + x])),
            "letters in the top left"
        );
        // The picture is as it was: no step added by the export.
        let info: Value =
            serde_json::from_str(&said(&tool(&mut s, "image_info", json!({})))).unwrap();
        assert_eq!(info["unsaved_changes"], json!(true), "{info}");
        for (bad, why) in [
            (json!({"text": ""}), "text"),
            (json!({"text": "x", "corner": "left"}), "corner"),
            (json!({"text": "x", "opacity": 0}), "opacity"),
            (json!({"text": "x", "colour": "red"}), "colour"),
            (json!("© me"), "object"),
        ] {
            let r = tool(
                &mut s,
                "save_image",
                json!({"path": dir.path().join("bad.png"), "watermark": bad}),
            );
            assert_eq!(r["isError"], json!(true), "{why}: {}", said(&r));
            assert!(said(&r).contains("watermark"), "{why}: {}", said(&r));
        }
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": dir.path().join("w.ora"), "watermark": {"text": "x"}}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
    }

    /// UX-136: `straighten {auto: true}` finds the tilt from the picture.
    #[test]
    fn straighten_can_find_the_tilt_itself() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 240, "height": 180}));
        // A flat picture has nothing to level by.
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "straighten", "parameters": {"auto": true}}),
        );
        assert_eq!(r["isError"], true, "{r}");
        assert!(
            r.to_string().contains("no horizon or long straight edges"),
            "{r}"
        );
        // A dark building and a horizon, then the whole picture tilted.
        for (x, y, w, h, c) in [(60, 30, 100, 80, "#202020"), (0, 120, 240, 60, "#306030")] {
            tool(
                &mut s,
                "select",
                json!({"shape": "rectangle", "x": x, "y": y, "width": w, "height": h}),
            );
            tool(
                &mut s,
                "apply",
                json!({"operation": "fill", "parameters": {"color": c}}),
            );
        }
        tool(&mut s, "select", json!({"shape": "none"}));
        tool(
            &mut s,
            "apply",
            json!({"operation": "rotate", "parameters": {"degrees": 6}}),
        );
        let before = image_size(&mut s);
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "straighten", "parameters": {"auto": true}}),
        );
        assert_eq!(r["isError"], false, "{r}");
        assert_ne!(
            image_size(&mut s),
            before,
            "the picture was turned and cropped"
        );
    }

    /// A text layer in a font that is not installed says so.
    #[test]
    fn an_unknown_font_is_said() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 100, "height": 60}));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_text", "text": "Hi", "font": "NoSuchFontAnywhere"}),
        );
        assert!(
            said(&r).contains("no font called `NoSuchFontAnywhere`"),
            "{}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_text", "text": "Hi", "font": "monospace"}),
        );
        assert!(!said(&r).contains("no font called"), "{}", said(&r));
    }

    /// L-3, L-81: on a layer with nothing showing, a filter changes only
    /// colors no one sees, so it is no step.
    #[test]
    fn a_filter_on_an_empty_layer_is_no_step() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        tool(&mut s, "layer", json!({"action": "new"}));
        for op in ["vignette", "watercolor", "texture"] {
            let r = tool(&mut s, "apply", json!({"operation": op}));
            assert_eq!(r["structuredContent"]["steps"], json!([]), "{op}: {r}");
        }
    }

    /// L-81: a filter on a layer with transparency does not mix in the
    /// color under the transparent pixels (a white disc cut out on black
    /// blurred with a gray rim), and an identity filter changes nothing.
    #[test]
    fn filters_do_not_leak_the_color_under_transparency() {
        let dir = tempfile::tempdir().unwrap();
        let mut rgba = image::RgbaImage::new(80, 60);
        for (x, y, p) in rgba.enumerate_pixels_mut() {
            let r = ((x as f32 - 40.0).powi(2) + (y as f32 - 30.0).powi(2)).sqrt();
            *p = if r < 20.0 {
                image::Rgba([255, 255, 255, 255])
            } else {
                image::Rgba([0, 0, 0, 0])
            };
        }
        let path = dir.path().join("disc.png");
        rgba.save(&path).unwrap();
        let mut s = Server::new();
        tool(&mut s, "open_image", json!({"path": path}));
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "blur", "parameters": {"radius": 5}}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let out = dir.path().join("out.png");
        tool(&mut s, "save_image", json!({"path": out}));
        let got = image::open(&out).unwrap().to_rgba8();
        // Just inside the disc's edge: still white (it was gray, 131).
        let edge = got.get_pixel(40 + 19, 30);
        assert_eq!(edge[3], 255);
        assert!(edge[0] > 240, "the rim is {edge:?}");
        // An identity filter changes nothing (no history step).
        let before = json!({"operation": "light", "parameters": {}});
        let r = tool(&mut s, "apply", before);
        assert!(
            said(&r).contains("changed nothing") || said(&r).contains("Nothing changed"),
            "{}",
            said(&r)
        );
    }

    /// AS-78: an argument the tool does not take refuses the call before
    /// anything is done, and says the nearest one it has.
    #[test]
    fn an_argument_the_tool_does_not_take_refuses_the_call() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 1, "y": 1, "width": 5, "height": 5, "widht": 9}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("`widht` is not an argument of select, so nothing was done"),
            "{}",
            said(&r)
        );
        assert!(said(&r).contains("Did you mean `width`"), "{}", said(&r));
        let r = tool(&mut s, "image_info", json!({}));
        assert!(
            !said(&r).contains("Select"),
            "no step was made: {}",
            said(&r)
        );
        // A number written as text, yes as text, a value not among the choices.
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": "1", "y": 1, "width": 5, "height": 5}),
        );
        assert!(
            said(&r).contains("`x` must be a whole number, not \"1\": write 1, not \"1\""),
            "{}",
            said(&r)
        );
        // 800.0 counts as a whole number, and `image` is known.
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 1.0, "y": 1, "width": 5, "height": 5, "image": "untitled-1"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        // A step of a macro is checked as a call is.
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "save", "name": "x", "steps": [{"tool": "select", "arguments": {"shape": "all", "fether": 3}}]}),
        );
        assert!(
            said(&r).contains("step 1: select: `fether` is not an argument"),
            "{}",
            said(&r)
        );
    }

    /// AS-108 (1): every tool's contract types every argument and takes no
    /// others.
    #[test]
    fn every_tool_types_every_argument_and_takes_no_others() {
        let mut untyped = Vec::new();
        for t in tools() {
            let schema = &t["inputSchema"];
            assert_eq!(
                schema["additionalProperties"],
                json!(false),
                "{}",
                t["name"]
            );
            for (k, p) in schema["properties"].as_object().unwrap() {
                let typed = p.get("type").is_some()
                    || p.get("enum").is_some()
                    || p.get("anyOf").is_some()
                    || p.get("oneOf").is_some();
                if !typed {
                    untyped.push(format!("{}.{k}", t["name"].as_str().unwrap()));
                }
            }
        }
        assert!(untyped.is_empty(), "untyped arguments: {untyped:?}");
    }

    /// AS-108 (2): a value outside an argument's choices or range refuses
    /// the call of every tool, before anything is done, saying which.
    #[test]
    fn every_tool_refuses_a_value_outside_its_choices_or_range() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        let mut checked = 0;
        for t in tools() {
            let name = t["name"].as_str().unwrap().to_string();
            for (k, p) in t["inputSchema"]["properties"].as_object().unwrap() {
                let bad = if let Some(e) = p["enum"].as_array() {
                    if e.iter().all(Value::is_string) {
                        json!("no_such_choice")
                    } else {
                        json!(-987654)
                    }
                } else if let Some(hi) = p["maximum"].as_f64() {
                    json!(hi + 1.0)
                } else if let Some(lo) = p["minimum"].as_f64() {
                    json!(lo - 1.0)
                } else {
                    continue;
                };
                let r = tool(&mut s, &name, json!({k: bad}));
                assert_eq!(
                    r["isError"],
                    json!(true),
                    "{name}.{k} = {bad}: {}",
                    said(&r)
                );
                assert_eq!(
                    r["structuredContent"]["refused"]["argument"],
                    json!(k),
                    "{name}.{k}: {r}"
                );
                assert!(
                    said(&r).contains("nothing was done"),
                    "{name}.{k}: {}",
                    said(&r)
                );
                checked += 1;
            }
        }
        assert!(checked > 30, "{checked}");
        // Nothing was done: the picture has no steps.
        let r = tool(&mut s, "image_info", json!({}));
        assert!(
            said(&r).contains("\"history\":[]") || !said(&r).contains("Select"),
            "{}",
            said(&r)
        );
    }

    /// AS-108 (3): a refusal says what to do instead, in words and as data.
    #[test]
    fn a_refusal_says_what_to_do_instead() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": "/a", "to": "/b", "fit_for": "aspect_ratio_800"}),
        );
        let instead = r["structuredContent"]["refused"]["instead"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert!(
            instead.contains("use `long_side`") && instead.contains("leave `fit_for` out"),
            "{r}"
        );
        assert!(said(&r).contains(&instead), "{}", said(&r));
        assert_eq!(
            r["structuredContent"]["refused"]["given"],
            json!("aspect_ratio_800")
        );
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": "/a", "to": "/b", "grayscale": true}),
        );
        assert!(
            said(&r).contains("operation: black_and_white"),
            "{}",
            said(&r)
        );
        let r = tool(&mut s, "apply", json!({"operation": "grayscale"}));
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("The closest operations are black_and_white"),
            "{}",
            said(&r)
        );
        let r = tool(&mut s, "apply", json!({"operation": "layer"}));
        assert!(said(&r).contains("retired"), "{}", said(&r));
        // An old name still runs as its successor.
        let r = tool(&mut s, "apply", json!({"operation": "local_decontrast"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
    }

    /// AS-108 (4): the second refusal of one argument says to stop
    /// guessing; a call that goes through starts the count again.
    #[test]
    fn the_second_refusal_of_one_argument_ends_the_guessing() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        let batch =
            |fit: &str| json!({"action": "batch", "from": "/a", "to": "/b", "fit_for": fit});
        let r = tool(&mut s, "macro", batch("resize_to"));
        assert!(!said(&r).contains("refused twice"), "{}", said(&r));
        let r = tool(&mut s, "macro", batch("resize_to"));
        assert!(
            !said(&r).contains("refused twice"),
            "the same value again is not a guess: {}",
            said(&r)
        );
        let r = tool(&mut s, "macro", batch("small"));
        assert!(
            said(&r).contains("`fit_for` was refused twice now: do not try another value"),
            "{}",
            said(&r)
        );
        assert_eq!(r["structuredContent"]["refused"]["again"], json!(true));
        // Another tool's refusals are its own; a call that goes through ends the count.
        let r = tool(&mut s, "macro", json!({"action": "list"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let r = tool(&mut s, "macro", batch("tiny"));
        assert!(!said(&r).contains("refused twice"), "{}", said(&r));
        // A made-up name counts under the argument it most likely meant.
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": "/a", "to": "/b", "max_width": 800}),
        );
        assert!(said(&r).contains("`long_side`"), "{}", said(&r));
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": "/a", "to": "/b", "width": 800}),
        );
        assert!(said(&r).contains("refused twice"), "{}", said(&r));
    }

    /// AS-122: a call without an argument its schema lists as needed is
    /// refused before anything runs, for every tool, saying which.
    #[test]
    fn every_tool_refuses_a_call_without_what_it_needs() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        let mut checked = 0;
        for t in tools() {
            let name = t["name"].as_str().unwrap().to_string();
            let Some(needed) = t["inputSchema"]["required"].as_array() else {
                continue;
            };
            let r = tool(&mut s, &name, json!({}));
            assert_eq!(r["isError"], json!(true), "{name}: {}", said(&r));
            let refused = &r["structuredContent"]["refused"];
            assert_eq!(refused["missing"], json!(true), "{name}: {r}");
            assert!(
                needed.iter().any(|n| *n == refused["argument"]),
                "{name}: {r}"
            );
            assert!(
                said(&r).contains("is needed, so nothing was done"),
                "{name}: {}",
                said(&r)
            );
            checked += 1;
        }
        assert!(checked >= 8, "{checked}");
    }

    /// AS-122: `convert_folder` is the folder tool: both folders needed, a
    /// `preset` for the target, the reply AS-119's, and `macro batch` as before.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn convert_folder_is_the_folder_tool() {
        let all = tools();
        let def = all.iter().find(|t| t["name"] == "convert_folder").unwrap();
        assert_eq!(def["inputSchema"]["required"], json!(["from", "to"]));
        let props = def["inputSchema"]["properties"].as_object().unwrap();
        assert!(props.contains_key("preset") && !props.contains_key("fit_for"));
        assert!(props.contains_key("long_side") && props.contains_key("macro"));
        assert!(!props.contains_key("action") && !props.contains_key("image"));
        assert!(
            props["from"]["description"]
                .as_str()
                .unwrap()
                .starts_with("the folder")
        );
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        crate::formats::save(
            &src.join("a.png"),
            &Image::new(1600, 800, [200, 40, 40]),
            None,
        )
        .unwrap();
        let mut s = Server::new();
        // The folders are needed, and said so.
        let r = tool(
            &mut s,
            "convert_folder",
            json!({"to": dst, "format": "jpg"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("`from` is needed")
                && said(&r).contains("the folder whose pictures are converted"),
            "{}",
            said(&r)
        );
        // A size in the preset is refused with the way out, in its own name.
        let r = tool(
            &mut s,
            "convert_folder",
            json!({"from": src, "to": dst, "preset": "small"}),
        );
        assert!(
            said(&r).contains("use `long_side`") && said(&r).contains("leave `preset` out"),
            "{}",
            said(&r)
        );
        assert!(!dst.exists());
        // Done: a size, a format, and the reply says what the copies are.
        let r = tool(
            &mut s,
            "convert_folder",
            json!({"from": src, "to": dst, "format": "jpg", "long_side": 800, "operation": "black_and_white"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("Made as: JPG, long side 800 px, black and white."),
            "{}",
            said(&r)
        );
        let out = crate::formats::load(&dst.join("a.jpg")).unwrap();
        assert_eq!((out.w, out.h), (800, 400));
        // A target by its preset; the old form still works.
        let r = tool(
            &mut s,
            "convert_folder",
            json!({"from": src, "to": dir.path().join("shop"), "preset": "product_photo", "keep_whole": true, "white_background": true, "format": "jpg"}),
        );
        assert!(said(&r).contains("fitted to product_photo"), "{}", said(&r));
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": dir.path().join("old"), "format": "jpg"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
    }

    /// AS-137: a format in `preset`, and a preset or a tool as the
    /// `operation`, are refused with the right argument, before anything is
    /// written.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_folder_call_with_an_argument_in_the_wrong_place_is_refused_at_once() {
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        for n in ["a.png", "b.png"] {
            crate::formats::save(&src.join(n), &Image::new(64, 32, [200, 40, 40]), None).unwrap();
        }
        let mut s = Server::new();
        let r = tool(
            &mut s,
            "convert_folder",
            json!({"from": src, "to": dst, "operation": "black_and_white", "preset": "png"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("`png` is a file format: give `format: png`"),
            "{}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "convert_folder",
            json!({"from": src, "to": dst, "operation": "product_photo", "format": "jpg"}),
        );
        assert_eq!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains(
                "`product_photo` is a `preset`, not an operation: give `preset: product_photo`"
            ),
            "{}",
            said(&r)
        );
        assert!(
            !said(&r).contains("a.png"),
            "refused once, not per picture: {}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "convert_folder",
            json!({"from": src, "to": dst, "operation": "marketplace_check"}),
        );
        assert!(
            said(&r).contains("is a tool of its own for one open picture"),
            "{}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": dst, "operation": "grayscale_it"}),
        );
        assert!(
            said(&r).contains("`grayscale_it` is not an operation, so nothing was done."),
            "{}",
            said(&r)
        );
        assert!(!dst.exists());
        // A real operation still goes through.
        let r = tool(
            &mut s,
            "convert_folder",
            json!({"from": src, "to": dst, "operation": "black_and_white", "format": "png"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
    }

    /// AS-78, AS-119: a folder asked for "no wider than 800 px" with a size
    /// argument the tool does not have is refused with the one it has, and
    /// a folder converted says what its copies were made as.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_folder_with_a_wrong_argument_writes_nothing_and_a_done_one_says_how() {
        let dir = tempfile::tempdir().unwrap();
        crate::ui::settings::pin_for_test(dir.path().join("pixtorium.ini"));
        let (src, dst) = (dir.path().join("in"), dir.path().join("out"));
        std::fs::create_dir_all(&src).unwrap();
        crate::formats::save(
            &src.join("a.png"),
            &Image::new(1600, 800, [200, 40, 40]),
            None,
        )
        .unwrap();
        let mut s = Server::new();
        for (args, says) in [
            (json!({"max_width": 800}), "Did you mean `long_side`"),
            (json!({"long_side": "800"}), "write 800, not \"800\""),
            (
                json!({"white_background": "yes"}),
                "write true, not \"yes\"",
            ),
            (json!({"fit_for": "small"}), "use `long_side`"),
        ] {
            let mut a = json!({"action": "batch", "from": src, "to": dst, "format": "jpg"});
            for (k, v) in args.as_object().unwrap() {
                a[k] = v.clone();
            }
            let r = tool(&mut s, "macro", a);
            assert_eq!(r["isError"], json!(true), "{}", said(&r));
            assert!(said(&r).contains(says), "{says}: {}", said(&r));
            assert!(!dst.exists(), "nothing written: {}", said(&r));
        }
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": dst, "format": "jpg", "long_side": 800,
                   "operation": "black_and_white"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        assert!(
            said(&r).contains("Made as: JPG, long side 800 px, black and white."),
            "{}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "macro",
            json!({"action": "batch", "from": src, "to": dir.path().join("shop"), "format": "jpg",
                   "fit_for": "product_photo", "keep_whole": true, "white_background": true}),
        );
        assert!(
            said(&r)
                .contains("fitted to product_photo, 2000 x 2000 px, kept whole, white background"),
            "{}",
            said(&r)
        );
    }

    /// A region that reaches past the picture is shown, and reported, as
    /// far as it is inside (the check's grown area once read 1890x946 on a
    /// 1400x933 picture).
    #[test]
    fn a_region_past_the_edges_is_reported_inside_the_picture() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 140, "height": 93}));
        let r = tool(
            &mut s,
            "view_image",
            json!({"x": 40, "y": 10, "width": 189, "height": 94}),
        )
        .to_string();
        assert!(r.contains("(region x=40 y=10 100x83)"), "{r:.300}");
    }

    /// An agent told to change an adjustment layer is pointed at the real
    /// action (the message once named a tool that does not exist).
    #[test]
    fn a_pixel_edit_on_an_adjustment_layer_names_the_right_action() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 20, "height": 20}));
        tool(
            &mut s,
            "layer",
            json!({"action": "add_adjustment", "operation": "invert"}),
        );
        let r = tool(&mut s, "apply", json!({"operation": "blur"}));
        assert_eq!(r["isError"], true, "{r}");
        assert!(
            said(&r).contains("layer {action: set_adjustment"),
            "{}",
            said(&r)
        );
        // AS-94: it names the pixel layer below to select.
        assert!(
            said(&r).contains("layer {action: select, index: 0}"),
            "{}",
            said(&r)
        );
    }

    /// AS-63: an agent's crop larger than the picture is refused with the
    /// size that fits; one inside it works, and so does a straightening one.
    #[test]
    fn a_crop_beyond_the_picture_is_refused() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 40, "height": 30}));
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "crop", "parameters": {"width": 60, "height": 60}}),
        );
        assert_eq!(r["isError"], true, "{r}");
        assert!(
            r.to_string()
                .contains("does not fit inside the 40 x 30 picture"),
            "{r}"
        );
        assert!(r.to_string().contains("biggest square is 30 x 30"), "{r}");
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "crop", "parameters": {"width": 20, "height": 20}}),
        );
        assert_eq!(r["isError"], false, "{r}");
        // "undo everything" with more steps than there are stops at the start.
        let r = tool(&mut s, "undo", json!({"steps": 50}));
        assert_eq!(r["isError"], false, "{r}");
        let info = tool(&mut s, "image_info", json!({}));
        assert!(info.to_string().contains("\\\"width\\\": 40"), "{info}");
    }

    /// AS-53: an apply that changed nothing says so.
    #[test]
    fn an_apply_that_changed_nothing_says_so() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 8, "height": 8, "color": "#808080"}),
        );
        let r = tool(&mut s, "apply", json!({"operation": "brightness_contrast"}));
        assert!(r.to_string().contains("It changed nothing"), "{r}");
        assert_eq!(r["structuredContent"]["steps"], json!([]));
        let r = tool(&mut s, "apply", json!({"operation": "invert"}));
        assert!(!r.to_string().contains("changed nothing"), "{r}");
    }

    /// UX-90, AS-51: text with letters the font lacks says so to an agent.
    #[test]
    fn text_with_missing_letters_says_so() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 300, "height": 200}));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_text", "text": "Hi กขค"}),
        );
        assert!(r.to_string().contains("no letters for กขค"), "{r}");
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_text", "text": "Привет café"}),
        );
        assert!(!r.to_string().contains("no letters"), "{r}");
    }

    /// AS-51: adding text says where it went.
    #[test]
    fn adding_text_says_where_it_went() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 300, "height": 200}));
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_text", "text": "Hi", "x": 10, "y": 20}),
        );
        assert!(
            r.to_string()
                .contains("starts at x=10, y=20 of 300 x 200: top left"),
            "{r}"
        );
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_text", "text": "Hi", "x": 250, "y": 190}),
        );
        assert!(r.to_string().contains("bottom right"), "{r}");
        assert_eq!(
            where_text(-5, 100, (300, 200)),
            "The text starts at x=-5, y=100 of 300 x 200: middle left."
        );
    }

    /// AS-48: subtracting all says how to select all but an area.
    #[test]
    fn subtracting_all_says_to_invert() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 4, "y": 4, "width": 10, "height": 10}),
        );
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "all", "mode": "subtract"}),
        );
        assert!(r.to_string().contains("shape invert"), "{r}");
        let r = tool(&mut s, "select", json!({"shape": "none"}));
        assert!(!r.to_string().contains("shape invert"), "{r}");
    }

    /// MCP: a bare value or a batch is an invalid request, and a new image
    /// needs a size of at least 1 by 1 (negative sizes were quietly made 1).
    #[test]
    fn invalid_requests_and_sizes_are_errors() {
        let mut s = Server::new();
        for bad in ["null", "[]", "5", "\"x\""] {
            let r = s.handle_line(bad).expect("an error reply");
            assert!(r.contains("-32600"), "{bad}: {r}");
        }
        let r = tool(&mut s, "new_image", json!({"width": -5, "height": 3}));
        assert_eq!(r["isError"], true, "{r}");
        assert!(r.to_string().contains("at least 1"), "{r}");
        let r = tool(&mut s, "new_image", json!({"width": 5, "height": 0}));
        assert_eq!(r["isError"], true, "{r}");
        let r = tool(&mut s, "new_image", json!({"width": 5, "height": 3}));
        assert_eq!(r["isError"], false, "{r}");
    }

    /// F-16: open_image refuses a device instead of reading it forever.
    #[cfg(unix)]
    #[test]
    fn open_image_refuses_a_device() {
        let mut s = Server::new();
        let r = tool(&mut s, "open_image", json!({"path": "/dev/zero"}));
        assert_eq!(r["isError"], true, "{r}");
        assert!(said(&r).contains("not an ordinary file"), "{}", said(&r));
        let r = tool(&mut s, "new_image", json!({"width": 4, "height": 4}));
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "add_curves_file", "path": "/dev/urandom"}),
        );
        assert!(said(&r).contains("not an ordinary file"), "{}", said(&r));
    }

    /// Edge cases of the agent API: a twisted perspective, a selection
    /// moved off the picture, a selection that comes to nothing, a
    /// rectangle off the picture, an object box or cell off it, and
    /// Calculate as an adjustment layer.
    #[test]
    fn edge_cases_are_refused_or_said() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        // A bow-tie is not a quadrilateral to straighten.
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "perspective", "parameters": {"corners": [[64, 48], [0, 0], [64, 0], [0, 48]]}}),
        );
        assert_eq!(r["isError"], true, "{r}");
        assert!(said(&r).contains("don't cross"), "{}", said(&r));
        assert_eq!(image_size(&mut s), (64, 48));
        // The selected pixels moved off the picture: said, not silent.
        tool(&mut s, "layer", json!({"action": "duplicate"}));
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 0, "y": 0, "width": 10, "height": 10}),
        );
        let r = tool(&mut s, "layer", json!({"action": "transform", "dx": 100}));
        assert!(said(&r).contains("went off the picture"), "{}", said(&r));
        // A rectangle wholly off the picture is refused, as one partly off
        // on any side is cut to it.
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 10000, "y": 10000, "width": 10, "height": 10}),
        );
        assert_eq!(r["isError"], true, "{r}");
        assert!(said(&r).contains("outside the picture"), "{}", said(&r));
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": -5, "y": -5, "width": 10, "height": 10}),
        );
        assert_ne!(r["isError"], true, "{r}");
        assert!(said(&r).contains("bounds x=0 y=0 5x5"), "{}", said(&r));
        // Subtracting it from itself leaves no pixel: said first.
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 0, "y": 0, "width": 5, "height": 5, "mode": "subtract"}),
        );
        assert!(
            said(&r).starts_with("No pixels are selected"),
            "{}",
            said(&r)
        );
        // A cell or box off the picture is refused (it selected a corner).
        for args in [
            json!({"shape": "object", "cells": ["ZZ99"]}),
            json!({"shape": "object", "box": [5000, 5000, 10, 10]}),
        ] {
            let r = tool(&mut s, "select", args.clone());
            assert_eq!(r["isError"], true, "{args}: {r}");
            assert!(said(&r).contains("outside the picture"), "{}", said(&r));
        }
        // Calculate uses another image once: not an adjustment layer.
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        let ids: Vec<String> = s.session.list().into_iter().map(|(id, _)| id).collect();
        let r = tool(
            &mut s,
            "layer",
            json!({"image": ids[1], "action": "add_adjustment", "operation": "calculate", "parameters": {"other": ids[0]}}),
        );
        assert_eq!(r["isError"], true, "{r}");
        assert!(said(&r).contains("another open image"), "{}", said(&r));
    }

    /// AS-98: arguments out of their range or of the wrong kind are
    /// refused in words, not quietly cut, rounded or ignored.
    #[test]
    fn bad_arguments_are_refused_in_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        tool(&mut s, "layer", json!({"action": "duplicate"}));
        let refused = |s: &mut Server, name: &str, args: Value, words: &str| {
            let r = tool(s, name, args.clone());
            assert_eq!(r["isError"], true, "{name} {args}: {r}");
            assert!(said(&r).contains(words), "{name} {args}: {}", said(&r));
        };
        for bad in [
            json!("NaN"),
            json!("abc"),
            json!(null),
            json!([2]),
            json!(true),
        ] {
            refused(
                &mut s,
                "layer",
                json!({"action": "transform", "degrees": bad}),
                "must be a number",
            );
            refused(
                &mut s,
                "layer",
                json!({"action": "transform", "scale": bad}),
                "must be a number",
            );
        }
        let r = tool(
            &mut s,
            "layer",
            json!({"action": "transform", "scale_x": -1}),
        );
        assert_ne!(r["isError"], true, "a mirror: {r}");
        for (k, v) in [
            ("degrees", 1e300),
            ("scale", 1e308),
            ("scale", 1e-9),
            ("scale_x", 1e6),
        ] {
            refused(
                &mut s,
                "layer",
                json!({"action": "transform", k: v}),
                "must be from",
            );
        }
        for o in [500, -1] {
            refused(
                &mut s,
                "apply",
                json!({"operation": "invert", "opacity": o}),
                "`opacity`",
            );
        }
        refused(
            &mut s,
            "apply",
            json!({"operation": "invert", "parameters": [1]}),
            "`parameters`",
        );
        refused(
            &mut s,
            "apply",
            json!({"operation": "mosaic", "parameters": {"tile": 4.5}}),
            "whole number",
        );
        tool(&mut s, "apply", json!({"operation": "invert"}));
        for n in [0, -1] {
            refused(&mut s, "undo", json!({"steps": n}), "`steps`");
        }
        // As many as there are (it was so before).
        let r = tool(&mut s, "undo", json!({"steps": 1_000_000}));
        assert_ne!(r["isError"], true, "{r}");
        let out = dir.path().join("x.jpg");
        for q in [0, 101] {
            refused(
                &mut s,
                "save_image",
                json!({"path": out, "quality": q}),
                "`quality`",
            );
        }
        refused(&mut s, "image_info", json!({"image": 5}), "`image`");
        refused(
            &mut s,
            "layer",
            json!({"action": "rename", "name": ""}),
            "empty",
        );
        refused(
            &mut s,
            "layer",
            json!({"action": "rename", "name": "x".repeat(100_000)}),
            "at most",
        );
        refused(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 0, "y": 0, "width": 9, "height": 9, "feather": -5}),
            "`feather`",
        );
        for size in [0.0, -5.0, 1e6, 1e9] {
            refused(
                &mut s,
                "layer",
                json!({"action": "add_text", "text": "Hi", "size": size}),
                "4 to 2000",
            );
        }
        tool(&mut s, "layer", json!({"action": "add_text", "text": "Hi"}));
        refused(
            &mut s,
            "layer",
            json!({"action": "set_text", "size": 0}),
            "4 to 2000",
        );
        // Wording.
        let png = dir.path().join("p.png");
        crate::formats::save(&png, &Image::new(4, 4, [1, 2, 3]), None).unwrap();
        refused(
            &mut s,
            "layer",
            json!({"action": "add_levels_file", "path": png}),
            "isn't a Levels file",
        );
        let r = tool(&mut s, "lesson", json!({"action": "check"}));
        assert!(said(&r).contains("say which lesson"), "{}", said(&r));
        let r = tool(&mut s, "apply", json!({"operation": "shape"}));
        assert!(
            said(&r).contains("give 2 points, each [x, y]"),
            "{}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 3, "y": 3, "width": 1, "height": 1}),
        );
        assert!(said(&r).contains("1 pixel, under 0.1%"), "{}", said(&r));
        assert!(
            r["structuredContent"]["selected"].as_f64().unwrap() > 0.0,
            "{r}"
        );
    }

    /// L-18: unlocking all turns off every lock that is on.
    #[test]
    fn unlock_all_turns_every_lock_off() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 8, "height": 6}));
        tool(&mut s, "layer", json!({"action": "duplicate"}));
        tool(
            &mut s,
            "layer",
            json!({"action": "lock", "lock": "position"}),
        );
        tool(&mut s, "layer", json!({"action": "lock", "lock": "pixels"}));
        let r = tool(&mut s, "layer", json!({"action": "unlock", "lock": "all"}));
        assert!(
            said(&r).contains("Lock image pixels, Lock position"),
            "{}",
            said(&r)
        );
        let r = tool(&mut s, "layer", json!({"action": "move", "dx": 2}));
        assert_ne!(r["isError"], true, "{r}");
        let r = tool(&mut s, "layer", json!({"action": "unlock"}));
        assert_eq!(said(&r), "No lock was on.");
    }

    /// AC-10: only JSON-RPC 2.0, and an id this side can give back exactly.
    #[test]
    fn the_version_and_the_id_are_checked() {
        let mut s = Server::new();
        let r = s
            .handle_line(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#)
            .unwrap();
        assert!(r.contains("-32600") && r.contains("2.0"), "{r}");
        let r = s.handle_line(r#"{"id":1,"method":"ping"}"#).unwrap();
        assert!(r.contains("-32600"), "{r}");
        let r = s
            .handle_line(r#"{"jsonrpc":"2.0","id":123456789012345678901234567890,"method":"ping"}"#)
            .unwrap();
        assert!(r.contains("-32600") && r.contains("whole number"), "{r}");
        let r = s
            .handle_line(r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#)
            .unwrap();
        assert!(r.contains("-32600"), "{r}");
        let r = s
            .handle_line(r#"{"jsonrpc":"2.0","id":18446744073709551615,"method":"ping"}"#)
            .unwrap();
        assert!(r.contains(r#""id":18446744073709551615"#), "{r}");
    }

    /// AS-42: a size without a position is at the corner; a position alone
    /// is still refused.
    #[test]
    fn a_size_alone_is_at_the_corner() {
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 64, "height": 48}));
        let r = tool(&mut s, "view_image", json!({"width": 64, "height": 48}));
        assert!(r.to_string().contains("region x=0 y=0 64x48"), "{r}");
        let bad = tool(&mut s, "view_image", json!({"x": 3, "y": 4}));
        assert!(bad.to_string().contains("`width`"), "{bad}");
    }

    /// AS-11: cells by name.
    #[test]
    fn cells_are_named_and_make_a_box() {
        assert_eq!(cell_name(0, 0), "A1");
        assert_eq!(cell_name(25, 2), "Z3");
        assert_eq!(cell_name(26, 0), "AA1");
        assert_eq!(parse_cell("f2"), Some((5, 1)));
        assert_eq!(parse_cell("AA10"), Some((26, 9)));
        assert_eq!(parse_cell("2F"), None);
        assert_eq!(parse_cell("F0"), None);
        let r = cells_box(&["F2".into(), "F3".into()], 100, 1400, 933).unwrap();
        assert_eq!((r.x, r.y, r.w, r.h), (475, 75, 150, 250));
        let r = cells_box(&["A1".into()], 200, 1400, 933).unwrap();
        assert_eq!((r.x, r.y, r.w, r.h), (0, 0, 250, 250));
        assert!(cells_box(&["x".into()], 100, 10, 10).is_err());
        assert!(cells_box(&[], 100, 10, 10).is_err());
        // Cells alone mean shape object (the model error then names the
        // missing model or runs it).
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 300, "height": 200}));
        let r = tool(&mut s, "select", json!({"cells": ["B2"]}));
        assert!(
            !r["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("missing `shape`"),
            "{r}"
        );
    }

    /// AS-10: the ruler.
    #[test]
    fn the_ruler_labels_image_coordinates() {
        assert_eq!(ruler_step(300), 50);
        assert_eq!(ruler_step(1400), 200);
        assert_eq!(ruler_step(4000), 500);
        assert_eq!(ruler_step(12000), 1000);
        let mut s = Server::new();
        tool(&mut s, "new_image", json!({"width": 300, "height": 200}));
        let plain = tool(&mut s, "view_image", json!({"max_size": 300}));
        let ruled = tool(
            &mut s,
            "view_image",
            json!({"max_size": 300, "ruler": true}),
        );
        assert!(
            ruled["content"][1]["text"]
                .as_str()
                .unwrap()
                .contains("Ruler: lines every 50 image pixels")
        );
        let png = |r: &Value| {
            crate::assistant::picture::decode_base64(r["content"][0]["data"].as_str().unwrap())
                .unwrap()
        };
        let (a, b) = (
            formats::load_bytes(&png(&plain), None).unwrap(),
            formats::load_bytes(&png(&ruled), None).unwrap(),
        );
        assert_eq!((a.w, a.h), (b.w, b.h));
        // Lines at x = 50 and y = 50; none at (45, 40), nor a label.
        assert_ne!(a.get(50, 75), b.get(50, 75));
        assert_ne!(a.get(150, 50), b.get(150, 50));
        assert_eq!(a.get(45, 40), b.get(45, 40));
    }

    /// AS-30, AS-33: the two halves of generating.
    #[test]
    fn generate_material_and_place_make_a_masked_layer() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 200, "height": 100, "color": "#404040"}),
        );
        let r = tool(&mut s, "generate_material", json!({"prompt": "x"}));
        assert_eq!(r["isError"], true, "needs a selection");
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("select where")
        );
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 80, "y": 40, "width": 40, "height": 20}),
        );
        let r = tool(&mut s, "generate_material", json!({"prompt": "a boat"}));
        assert_eq!(r["isError"], false, "{r}");
        assert_eq!(r["content"][0]["type"], "image");
        assert_eq!(r["content"][1]["type"], "image");
        let info: Value = serde_json::from_str(r["content"][2]["text"].as_str().unwrap()).unwrap();
        // The bounds grown by half (at least 16) on every side.
        assert_eq!(
            (
                info["x"].clone(),
                info["y"].clone(),
                info["width"].clone(),
                info["height"].clone()
            ),
            (json!(60), json!(24), json!(80), json!(52))
        );
        assert_eq!(info["prompt"], "a boat");
        let mask = formats::load_bytes(
            &crate::assistant::picture::decode_base64(r["content"][1]["data"].as_str().unwrap())
                .unwrap(),
            None,
        )
        .unwrap();
        // A small area is scaled up to 512 across for the model, in
        // multiples of 16 (AS-90).
        assert_eq!((mask.w, mask.h), (512, 336));
        assert_eq!(
            (info["sent_width"].as_u64(), info["sent_height"].as_u64()),
            (Some(512), Some(336))
        );
        assert_eq!(mask.get(256, 166), [255, 255, 255], "inside the selection");
        assert_eq!(mask.get(8, 8), [0, 0, 0]);
        // A picture half the size comes back: scaled to the area, masked.
        let png = formats::encode(&Image::new(40, 26, [0, 200, 0]), Format::Png).unwrap();
        let r = tool(
            &mut s,
            "generate_place",
            json!({"png": base64(&png), "x": 60, "y": 24, "width": 80, "height": 52, "prompt": "a boat"}),
        );
        assert_eq!(r["isError"], false, "{r}");
        assert_eq!(r["structuredContent"]["steps"], json!(["Generate: a boat"]));
        // A rectangle beyond what a picture can be is refused in words (it
        // aborted on allocation).
        for (w, h) in [(100000, 100000), (30000, 30000), (30001, 10)] {
            let r = tool(
                &mut s,
                "generate_place",
                json!({"png": base64(&png), "x": 0, "y": 0, "width": w, "height": h}),
            );
            assert_eq!(r["isError"], true, "{r}");
            assert!(said(&r).contains("too large"), "{}", said(&r));
        }
        let img = s.session.image(&s.session.list()[0].0).unwrap();
        assert_eq!(img.get(100, 50), [0, 200, 0], "inside the selection");
        assert_eq!(
            img.get(65, 30),
            [64, 64, 64],
            "in the area, outside the selection"
        );
        let layers = tool(&mut s, "layers", json!({}));
        assert!(
            layers["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Generated: a boat")
        );
        assert_eq!(
            generate_area(
                Rect {
                    x: 0,
                    y: 0,
                    w: 10,
                    h: 10
                },
                20,
                20
            ),
            Rect {
                x: 0,
                y: 0,
                w: 20,
                h: 20
            }
        );
    }

    /// AC-12: the names match the Crop tool's targets.
    #[test]
    fn the_fit_for_names_match_the_crop_tools_targets() {
        let sizes = [
            (1080, 1350),
            (1080, 1080),
            (1080, 1920),
            (1280, 720),
            (1200, 630),
            (1000, 1500),
            (2000, 2000),
            (600, 600),
            (600, 771),
            (600, 840),
            (390, 567),
        ];
        assert_eq!(FIT_FOR.len(), crate::ui::crop::FITS.len());
        for (i, (_, w, h, _)) in crate::ui::crop::FITS.iter().enumerate() {
            assert_eq!((*w, *h), sizes[i], "{}", FIT_FOR[i]);
        }
    }

    /// AC-12: a copy fitted to a target is that size, cut from the middle;
    /// the picture is unchanged; the options that clash are refused.
    #[test]
    fn save_image_can_fit_a_copy_to_a_target() {
        let dir = tempfile::tempdir().unwrap();
        // Red, with a blue column 100 px wide in the middle.
        let mut photo = Image::new(400, 200, [255, 0, 0]);
        for y in 0..200 {
            for x in 150..250 {
                photo.set(x, y, [0, 0, 255]);
            }
        }
        let src = dir.path().join("wide.png");
        std::fs::write(&src, formats::encode(&photo, Format::Png).unwrap()).unwrap();
        let mut s = Server::new();
        tool(&mut s, "open_image", json!({"path": &src}));
        let out = dir.path().join("sq.png");
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &out, "fit_for": "square_post"}),
        );
        assert_eq!(r["isError"], false, "{r}");
        assert!(
            said(&r).contains("1080 × 1080 px, cropped to fit for square_post"),
            "{}",
            said(&r)
        );
        let img = formats::load_bytes(&std::fs::read(&out).unwrap(), None).unwrap();
        assert_eq!((img.w, img.h), (1080, 1080));
        // 200 x 200 from the middle (x 100..300): blue in the middle, red at the sides.
        assert_eq!(img.get(540, 540), [0, 0, 255]);
        assert_eq!(img.get(10, 540), [255, 0, 0]);
        assert_eq!(
            s.session.image(&s.session.list()[0].0).unwrap().w,
            400,
            "unchanged"
        );
        let out = dir.path().join("st.jpg");
        let r = tool(
            &mut s,
            "save_image",
            json!({"path": &out, "fit_for": "story"}),
        );
        assert_eq!(r["isError"], false, "{r}");
        let img = formats::load_bytes(&std::fs::read(&out).unwrap(), None).unwrap();
        assert_eq!((img.w, img.h), (1080, 1920));
        for (bad, why) in [
            (json!({"fit_for": "poster"}), "is one of portrait_post"),
            (
                json!({"fit_for": "pin", "long_side": 500}),
                "leave long_side out",
            ),
            (
                json!({"fit_for": "pin", "path": dir.path().join("x.ora")}),
                "only on a copy",
            ),
        ] {
            let mut args = json!({"path": dir.path().join("bad.png")});
            for (k, v) in bad.as_object().unwrap() {
                args[k] = v.clone();
            }
            let r = tool(&mut s, "save_image", args);
            assert_eq!(r["isError"], true, "{bad}");
            assert!(said(&r).contains(why), "{}", said(&r));
        }
    }

    /// RE-2: an edit with a selection leaves every pixel outside the
    /// selection exactly as it was, on a 24 MP picture, for a generated
    /// layer and for an operation, with a feather.
    #[test]
    fn an_edit_in_a_selection_leaves_the_rest_of_a_large_photo_untouched() {
        let (w, h) = (6000usize, 4000usize);
        let mut photo = Image::new(w, h, [0, 0, 0]);
        let mut seed = 12345u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = (seed >> 24) as u8;
                photo.set(x, y, [n, (x * 255 / w) as u8, (y * 255 / h) as u8]);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.png");
        std::fs::write(&path, formats::encode(&photo, Format::Png).unwrap()).unwrap();
        let (sx, sy, sw, sh, feather) = (2500usize, 1500usize, 800usize, 600usize, 20usize);
        let outside = |img: &Image| {
            let mut changed = 0usize;
            for y in 0..h {
                for x in 0..w {
                    let near = x + feather >= sx
                        && x < sx + sw + feather
                        && y + feather >= sy
                        && y < sy + sh + feather;
                    if !near && img.get(x, y) != photo.get(x, y) {
                        changed += 1;
                    }
                }
            }
            changed
        };
        {
            let mut s = Server::new();
            tool(&mut s, "open_image", json!({"path": &path}));
            tool(
                &mut s,
                "select",
                json!({"shape": "rectangle", "x": sx, "y": sy, "width": sw, "height": sh, "feather": feather}),
            );
            let green = formats::encode(&Image::new(64, 48, [0, 200, 0]), Format::Png).unwrap();
            let r = tool(
                &mut s,
                "generate_place",
                json!({"png": base64(&green), "x": sx - 100, "y": sy - 100, "width": sw + 200, "height": sh + 200}),
            );
            assert_eq!(r["isError"], false, "{r}");
            let img = s.session.image(&s.session.list()[0].0).unwrap();
            assert_eq!(outside(&img), 0, "generate_place, feather {feather}");
            assert_eq!(img.get(sx + sw / 2, sy + sh / 2), [0, 200, 0]);
            tool(&mut s, "undo", json!({}));
            let r = tool(&mut s, "apply", json!({"operation": "invert"}));
            assert_eq!(r["isError"], false, "{r}");
            let img = s.session.image(&s.session.list()[0].0).unwrap();
            assert_eq!(outside(&img), 0, "invert, feather {feather}");
            assert_ne!(
                img.get(sx + sw / 2, sy + sh / 2),
                photo.get(sx + sw / 2, sy + sh / 2)
            );
        }
    }

    /// RE-3: with `match_grain`, a smooth picture placed over a large area
    /// gets the fine texture of the photo around the selection; without it
    /// the area stays smooth; outside the selection nothing changes.
    #[test]
    fn a_large_generated_area_can_take_the_photos_grain() {
        use crate::ops::develop::detail::texture;
        let (w, h) = (2000usize, 1000usize);
        let mut photo = Image::new(w, h, [0, 0, 0]);
        let mut seed = 99u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = ((seed >> 24) as i32 - 128) / 6;
                let base = 110 + (x * 60 / w) as i32;
                let v = |b: i32| (b + n).clamp(0, 255) as u8;
                photo.set(x, y, [v(base), v(base + 20), v(base - 20)]);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grainy.png");
        std::fs::write(&path, formats::encode(&photo, Format::Png).unwrap()).unwrap();
        let smooth = formats::encode(&Image::new(128, 64, [130, 150, 110]), Format::Png).unwrap();
        let (sx, sy, sw, sh) = (500usize, 200usize, 1000usize, 600usize);
        let inside = |x: usize, y: usize| {
            (sx + 20..sx + sw - 20).contains(&x) && (sy + 20..sy + sh - 20).contains(&y)
        };
        let ring = |x: usize, y: usize| {
            !(sx.saturating_sub(40)..sx + sw + 40).contains(&x)
                || !(sy.saturating_sub(40)..sy + sh + 40).contains(&y)
        };
        let mut textures = vec![];
        for grain in [false, true] {
            let mut s = Server::new();
            tool(&mut s, "open_image", json!({"path": &path}));
            tool(
                &mut s,
                "select",
                json!({"shape": "rectangle", "x": sx, "y": sy, "width": sw, "height": sh}),
            );
            let r = tool(
                &mut s,
                "generate_place",
                json!({"png": base64(&smooth), "x": 0, "y": 0, "width": w, "height": h, "match_grain": grain}),
            );
            assert_eq!(r["isError"], false, "{r}");
            assert_eq!(
                said(&r).contains("grain was matched"),
                grain,
                "{}",
                said(&r)
            );
            let img = s.session.image(&s.session.list()[0].0).unwrap();
            textures.push(texture(&img, &inside));
            for (x, y) in [
                (10, 10),
                (w - 10, h - 10),
                (sx - 5, sy + 100),
                (sx + sw + 5, sy + 100),
            ] {
                assert_eq!(img.get(x, y), photo.get(x, y), "outside at {x},{y}");
            }
        }
        let around = texture(&photo, &ring);
        assert!(
            textures[0] < around * 0.2,
            "smooth without it: {textures:?} vs {around}"
        );
        assert!(
            (textures[1] - around).abs() <= around * 0.25,
            "RE-3: within 25 % of the surroundings: {textures:?} vs {around}"
        );
    }

    /// An operation's name used as a tool runs as apply.
    #[test]
    fn an_operation_name_as_a_tool_applies_it() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 8, "height": 8, "color": "#102030"}),
        );
        let r = tool(&mut s, "invert", json!({}));
        assert_eq!(r["isError"], false, "{r}");
        assert_eq!(r["structuredContent"]["steps"], json!(["Invert"]));
        let r = tool(&mut s, "pick_color", json!({"x": 1, "y": 1}));
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("#efdfcf")
        );
        let r = tool(&mut s, "no_such_tool", json!({}));
        assert_eq!(r["isError"], true);
    }

    /// AS-50: apply's shape sent to the operation's own tool is unwrapped.
    #[test]
    fn an_operation_tool_takes_apply_shaped_arguments() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 8, "height": 8, "color": "#808080"}),
        );
        let r = tool(
            &mut s,
            "light",
            json!({"operation": "light", "parameters": {"exposure": 1.0}}),
        );
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(&mut s, "pick_color", json!({"x": 1, "y": 1}));
        assert!(
            !r["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("#808080"),
            "exposure applied: {r}"
        );
    }

    #[test]
    fn edit_session() {
        let mut s = Server::new();
        let r = tool(
            &mut s,
            "new_image",
            json!({"width": 64, "height": 48, "color": "#808080"}),
        );
        assert_eq!(r["isError"], false);
        let r = tool(
            &mut s,
            "select",
            json!({"shape": "ellipse", "x": 8, "y": 8, "width": 32, "height": 24, "feather": 4}),
        );
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "fill", "parameters": {"color": "#ff0000"}}),
        );
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(&mut s, "pick_color", json!({"x": 24, "y": 20}));
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("#ff0000"),
            "{r}"
        );
        let r = tool(&mut s, "pick_color", json!({"x": 0, "y": 0}));
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("#808080")
        );
        let r = tool(&mut s, "view_image", json!({"max_size": 64}));
        assert_eq!(r["content"][0]["type"], "image");
        let r = tool(&mut s, "undo", json!({"steps": 2}));
        assert_eq!(r["isError"], false);
        let r = tool(&mut s, "apply", json!({"operation": "nonsense"}));
        assert_eq!(r["isError"], true);
    }

    #[test]
    fn operations_on_two_images_and_point_lists() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 40, "height": 30, "color": "#202020"}),
        );
        tool(
            &mut s,
            "new_image",
            json!({"width": 20, "height": 30, "color": "#e0e0e0"}),
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"image": "untitled-1", "operation": "stitch",
                                              "parameters": {"other": "untitled-2", "side": "right"}}),
        );
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(&mut s, "image_info", json!({"image": "untitled-1"}));
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"width\": 60"),
            "{r}"
        );
        // Combine > Layer was retired (real layers do it).
        let r = tool(
            &mut s,
            "apply",
            json!({"image": "untitled-1", "operation": "layer",
                                              "parameters": {"layer": "untitled-2", "x": 0, "y": 0}}),
        );
        assert_eq!(r["isError"], true, "{r}");
        assert!(r.to_string().contains("retired"), "{r}");
        let r = tool(
            &mut s,
            "apply",
            json!({"image": "untitled-1", "operation": "curves",
                                              "parameters": {"points": [[128, 200]], "smooth": false}}),
        );
        assert_eq!(r["isError"], false, "{r}");
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "layer", "parameters": {"layer": "missing"}}),
        );
        assert_eq!(r["isError"], true);
        let r = tool(&mut s, "split_channels", json!({"image": "untitled-1"}));
        assert_eq!(r["isError"], false, "{r}");
    }

    #[test]
    fn a_rectangle_names_everything_it_lacks_at_once() {
        let rect = |v: Value| shape_rect(v.as_object().unwrap());
        let e = rect(json!({"x": 233, "y": 0})).unwrap_err();
        assert!(e.ends_with("missing width and height"), "{e}");
        let e = rect(json!({"x": 233, "y": 0, "width": 933})).unwrap_err();
        assert!(e.ends_with("missing height"), "{e}");
        assert_eq!(
            rect(json!({"width": 9, "height": 7})).unwrap(),
            (0, 0, 9, 7)
        );
        assert_eq!(
            rect(json!({"x": 2, "y": 3, "width": 9, "height": 7})).unwrap(),
            (2, 3, 9, 7)
        );
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    /// AS-113: a person's part written where the shape goes is read as
    /// person_part with that part; anything else is left alone.
    #[test]
    fn a_part_written_as_the_shape_is_understood() {
        let read = |v: Value| {
            part_as_shape(v.as_object().unwrap()).map(|(m, note)| (Value::Object(m), note))
        };
        let (m, note) = read(json!({"shape": "clothes"})).unwrap();
        assert_eq!(m, json!({"shape": "person_part", "part": "clothes"}));
        assert!(note.contains("person_part, part clothes"), "{note}");
        let (m, _) = read(json!({"shape": "person_part, part: hair, feather: 4"})).unwrap();
        assert_eq!(
            m,
            json!({"shape": "person_part", "part": "hair", "feather": 4})
        );
        let (m, _) = read(json!({"shape": "clothes, feather: 4", "feather": 8})).unwrap();
        assert_eq!(
            m,
            json!({"shape": "person_part", "part": "clothes", "feather": 8})
        );
        let (m, _) = read(json!({"shape": "face_skin", "mode": "add"})).unwrap();
        assert_eq!(m["mode"], "add");
        assert!(read(json!({"shape": "sky"})).is_none());
        assert!(read(json!({"shape": "person_part", "part": "hair"})).is_none());
        assert!(read(json!({"shape": "banana"})).is_none());
        assert!(read(json!({"shape": "hair, banana"})).is_none());
        assert!(read(json!({"shape": "person_part, part: tail"})).is_none());
    }

    /// AS-115: undo to a step by its name: it and every step after it go;
    /// a name the History does not have is refused with its steps.
    #[test]
    fn undo_goes_back_to_a_step_by_its_name() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 16, "height": 16, "color": "#808080"}),
        );
        for (op, p) in [
            ("light", json!({"exposure": 0.4})),
            (
                "white_balance",
                json!({"method": "manual", "temperature": 30}),
            ),
            ("invert", json!({})),
        ] {
            let r = tool(&mut s, "apply", json!({"operation": op, "parameters": p}));
            assert_ne!(r["isError"], json!(true), "{}", said(&r));
        }
        let r = tool(&mut s, "undo", json!({"to": "white balance"}));
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let t = said(&r);
        assert!(t.contains("White balance") && t.contains("Invert"), "{t}");
        let info = said(&tool(&mut s, "image_info", json!({})));
        assert!(
            info.contains("Light") && !info.contains("White balance"),
            "{info}"
        );
        let r = tool(&mut s, "undo", json!({"to": "Vignette"}));
        assert_eq!(r["isError"], json!(true));
        assert!(said(&r).contains("Light"), "{}", said(&r));
    }

    /// AS-116: `target: whole` clears a selection left from before, so the
    /// edit reaches the whole picture; without it the edit stays inside.
    #[test]
    fn an_edit_for_the_whole_picture_clears_a_selection_left_from_before() {
        let mut s = Server::new();
        tool(
            &mut s,
            "new_image",
            json!({"width": 20, "height": 20, "color": "#808080"}),
        );
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 0, "y": 0, "width": 5, "height": 5}),
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "invert", "target": "whole"}),
        );
        assert_ne!(r["isError"], json!(true), "{}", said(&r));
        let t = said(&r);
        assert!(
            t.contains("the whole image") && t.contains("cleared first"),
            "{t}"
        );
        let info = said(&tool(&mut s, "image_info", json!({})));
        assert!(info.contains("Deselect"), "{info}");
        tool(
            &mut s,
            "select",
            json!({"shape": "rectangle", "x": 0, "y": 0, "width": 5, "height": 5}),
        );
        let r = tool(&mut s, "apply", json!({"operation": "invert"}));
        assert!(
            said(&r).contains("the selection (Select rectangle"),
            "{}",
            said(&r)
        );
        let r = tool(
            &mut s,
            "apply",
            json!({"operation": "invert", "target": "half"}),
        );
        assert_eq!(r["isError"], json!(true));
    }
}
