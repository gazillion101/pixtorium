//! AS-121: the paths a person wrote in a request, for the refusal of a
//! folder call that lost them.

use std::path::{Path, PathBuf};

/// A path found in a request.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub path: String,
    /// It is a folder on this computer.
    pub folder: bool,
}

/// The words of `text` with where each starts.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                out.push((s, &text[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    out
}

/// Whether a word begins a path: `/…`, `~/…` or a drive (`C:\…`).
fn starts_a_path(w: &str) -> bool {
    let w = w.trim_start_matches(['"', '\'', '(', '「', '“']);
    let mut c = w.chars();
    match (c.next(), c.next(), c.next()) {
        (Some('/'), Some(n), _) => n != '/' && !n.is_whitespace(),
        (Some('~'), Some('/'), _) => true,
        (Some(d), Some(':'), Some('\\' | '/')) => d.is_ascii_alphabetic(),
        _ => false,
    }
}

/// What closes a word: the end of a sentence or a quote.
const CLOSERS: [char; 14] = [
    ',', ';', ':', '.', '!', '?', ')', '"', '\'', '」', '”', '、', '。', '，',
];

/// A word without its opening quote and what closes it.
fn trimmed(w: &str) -> &str {
    w.trim_start_matches(['"', '\'', '(', '「', '“'])
        .trim_end_matches(CLOSERS)
}

/// Whether a word ends with a closer (a path goes no further).
fn closes(w: &str) -> bool {
    w.ends_with(CLOSERS)
}

fn on_disk(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => Path::new(&h).join(rest),
        _ => PathBuf::from(p),
    }
}

/// The paths in `request`, in the order written. A path with spaces is the
/// longest run of words (up to eight) that is a folder or a file here; one
/// that is not there yet is its one word.
pub fn in_request(request: &str) -> Vec<Found> {
    let ws = words(request);
    let mut out: Vec<Found> = Vec::new();
    let mut i = 0;
    while i < ws.len() {
        if !starts_a_path(ws[i].1) {
            i += 1;
            continue;
        }
        let mut best: Option<(usize, String)> = None;
        for k in 1..=8.min(ws.len() - i) {
            let joined = ws[i..i + k]
                .iter()
                .map(|(_, w)| *w)
                .collect::<Vec<_>>()
                .join(" ");
            let t = trimmed(&joined).to_string();
            if on_disk(&t).exists() {
                best = Some((k, t));
            }
            // A word that closes with punctuation ends the path.
            if closes(ws[i + k - 1].1) {
                break;
            }
        }
        let (k, path) = best.unwrap_or_else(|| (1, trimmed(ws[i].1).to_string()));
        let folder = on_disk(&path).is_dir();
        if !path.is_empty() && !out.iter().any(|f| f.path == path) {
            out.push(Found { path, folder });
        }
        i += k;
    }
    out
}

/// What to add to a refusal that lost `from` or `to`, or `None` when the
/// request names no path.
pub fn hint(request: &str) -> Option<String> {
    let found = in_request(request);
    if found.is_empty() {
        return None;
    }
    let list: Vec<String> = found
        .iter()
        .map(|f| {
            format!(
                "`{}` ({})",
                f.path,
                if f.folder {
                    "an existing folder"
                } else {
                    "not there yet"
                }
            )
        })
        .collect();
    Some(format!(
        " The request names {}. The folder to convert is `from`; where the copies go is `to`.",
        list.join(" and ")
    ))
}

/// The parts of a path, without empty ones, `.` and the separators
/// (`/` or `\`).
fn parts(p: &str) -> Vec<&str> {
    p.split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != ".")
        .collect()
}

/// AS-137: the one path in `request` that `given` is the end of, part for
/// part, when `given` is not itself a path the request has. `None` when no
/// path or more than one ends with it.
pub fn completed(request: &str, given: &str) -> Option<String> {
    let found = in_request(request);
    if given.trim().is_empty() || found.iter().any(|f| f.path == given) {
        return None;
    }
    let tail = parts(given);
    if tail.is_empty() {
        return None;
    }
    let mut hits = found.iter().filter(|f| {
        let whole = parts(&f.path);
        whole.len() > tail.len() && whole.ends_with(&tail)
    });
    match (hits.next(), hits.next()) {
        (Some(f), None) => Some(f.path.clone()),
        _ => None,
    }
}

/// AS-137: `from` and `to` of a folder call put right from the request:
/// the arguments to use and a note for the result, or `None` when nothing
/// was changed.
pub fn put_right(request: &str, args: &serde_json::Value) -> Option<(serde_json::Value, String)> {
    let mut out = args.clone();
    let mut notes = Vec::new();
    for key in ["from", "to"] {
        let Some(given) = args.get(key).and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(path) = completed(request, given) {
            notes.push(format!(
                " `{given}` was taken as `{path}`, the path in the request."
            ));
            out[key] = serde_json::Value::String(path);
        }
    }
    (!notes.is_empty()).then(|| (out, notes.concat()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AS-137: a folder cut at the start, or written relative, is the one
    /// path in the request that ends with it, part for part; two, none, or
    /// a path the request has as written are left alone.
    #[test]
    fn a_cut_folder_is_the_one_in_the_request() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir
            .path()
            .join("work")
            .join("target")
            .join("bench")
            .join("batch")
            .join("in");
        std::fs::create_dir_all(&src).unwrap();
        let spaced = dir.path().join("Trip to Rome 2024").join("raw files");
        std::fs::create_dir_all(&spaced).unwrap();
        let (from, to) = (
            src.display().to_string(),
            src.with_file_name("out").display().to_string(),
        );
        let req = format!("Make a copy of every picture in {from} as JPEG and put them in {to}");
        assert_eq!(completed(&req, "batch/in").as_deref(), Some(from.as_str()));
        assert_eq!(
            completed(&req, "/target/bench/batch/in").as_deref(),
            Some(from.as_str())
        );
        assert_eq!(
            completed(&req, "target/bench/batch/out").as_deref(),
            Some(to.as_str())
        );
        assert_eq!(
            completed(&req, "./batch/out/").as_deref(),
            Some(to.as_str())
        );
        // Written as the request has it: left alone.
        assert_eq!(completed(&req, &from), None);
        // Not the end of any: `in` is not the end of `…/main`, `batch` ends neither.
        assert_eq!(completed(&req, "batch"), None);
        assert_eq!(completed(&req, "elsewhere/in"), None);
        assert_eq!(completed(&req, ""), None);
        // Two that end with it: left alone.
        let two = format!("Copy {from} and {}/x/in", dir.path().display());
        assert_eq!(completed(&two, "in"), None);
        // A path with spaces.
        let s = spaced.display().to_string();
        let req2 = format!("Shrink the photos in {s} to 1000 px and save them in /tmp/small");
        assert_eq!(completed(&req2, "raw files").as_deref(), Some(s.as_str()));
        // Both arguments at once, with a note for each.
        let (args, note) = put_right(
            &req,
            &serde_json::json!({"from": "batch/in", "to": to, "format": "jpg"}),
        )
        .unwrap();
        assert_eq!(args["from"], serde_json::json!(from));
        assert_eq!(args["to"], serde_json::json!(to));
        assert_eq!(args["format"], serde_json::json!("jpg"));
        assert_eq!(
            note,
            format!(" `batch/in` was taken as `{from}`, the path in the request.")
        );
        assert!(put_right(&req, &serde_json::json!({"from": from, "to": to})).is_none());
    }

    /// AS-121: paths are found in the order written, a path with spaces as
    /// the run of words that is a folder here, a new one as its one word,
    /// quotes and the end of a sentence left off.
    #[test]
    fn the_paths_a_request_names_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let shop = dir.path().join("Shop photos 2026").join("shop");
        std::fs::create_dir_all(&shop).unwrap();
        let (from, to) = (
            shop.display().to_string(),
            dir.path().join("out-1").display().to_string(),
        );
        let req = format!("Convert everything in {from} to JPG in {to}, max 1200 px.");
        let found = in_request(&req);
        assert_eq!(
            found,
            vec![
                Found {
                    path: from.clone(),
                    folder: true
                },
                Found {
                    path: to.clone(),
                    folder: false
                },
            ]
        );
        // Quoted, and with the end of a sentence.
        let found = in_request(&format!("Copy \"{from}\" into '{to}'."));
        assert_eq!(
            (found[0].path.as_str(), found[1].path.as_str()),
            (from.as_str(), to.as_str())
        );
        // Another language, and a path twice.
        let found = in_request(&format!("{from} の写真を {to} に保存して。 {from}"));
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[1].path, to);
        // Not a path: a slash inside a word, a fraction, a URL's double slash.
        assert!(in_request("make it 3/4 and see http://site.example/a or and/or").is_empty());
        assert_eq!(hint("no paths here"), None);
        let h = hint(&req).unwrap();
        assert!(h.contains(&format!("`{from}` (an existing folder)")), "{h}");
        assert!(h.contains(&format!("`{to}` (not there yet)")), "{h}");
        assert!(h.contains("`from`") && h.contains("`to`"), "{h}");
    }
}
