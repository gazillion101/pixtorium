//! AS-124: help from the app, not from memory. Every menu command (its
//! label, menu path and shortcut) and every operation (its title, menu path,
//! description and the help of its settings), in all of the app's
//! languages, searched by the words of a question in any of them.

use crate::i18n::{Lang, path_in, text_in};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// One thing the help knows about.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The English title, as the menu shows it.
    pub title: String,
    /// The English menu path to it, its title last: "Image › Adjust › Curves".
    pub path: String,
    pub shortcut: Option<&'static str>,
    /// The catalog operation it runs, if any (for apply or show_panel).
    pub operation: Option<&'static str>,
    pub description: String,
    /// The settings: name and help.
    pub settings: Vec<(&'static str, &'static str)>,
    /// People's words for it (English; translated as "search words").
    pub words: &'static str,
}

struct Index {
    entries: Vec<Entry>,
    /// Each entry's trigrams: of its title in every language, and of
    /// everything about it (path, description, settings) in every language.
    titles: Vec<HashSet<String>>,
    all: Vec<HashSet<String>>,
    idf: HashMap<String, f32>,
}

fn entries() -> Vec<Entry> {
    let mut seen = std::collections::HashSet::new();
    crate::ui::shell::help_items()
        .into_iter()
        .filter(|h| seen.insert(h.path.clone()))
        .map(|h| {
            let op = h.operation.and_then(crate::engine::catalog::find);
            Entry {
                title: h
                    .path
                    .rsplit(" › ")
                    .next()
                    .unwrap_or(&h.path)
                    .trim_end_matches('…')
                    .to_string(),
                path: h.path.trim_end_matches('…').to_string(),
                shortcut: h.shortcut,
                operation: h.operation,
                description: if h.description.is_empty() {
                    op.map(|o| o.description).unwrap_or("").to_string()
                } else {
                    h.description.to_string()
                },
                settings: op
                    .map(|o| {
                        o.params
                            .iter()
                            .filter(|p| !p.help.is_empty())
                            .map(|p| (p.name, p.help))
                            .collect()
                    })
                    .unwrap_or_default(),
                words: h.words,
            }
        })
        .collect()
}

/// Lower case, letters and digits only (any script), words joined by one space.
fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().to_string()
}

/// Character trigrams of each word (a word of one or two letters is itself):
/// they match across inflections, compounds and scripts without word breaks.
fn grams(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in plain(s).split(' ').filter(|w| !w.is_empty()) {
        let cs: Vec<char> = format!(" {w} ").chars().collect();
        if cs.len() <= 4 {
            out.push(w.to_string());
        }
        for i in 0..cs.len().saturating_sub(2) {
            out.push(cs[i..i + 3].iter().collect());
        }
    }
    out
}

fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let entries = entries();
        let langs: Vec<Lang> = Lang::ALL
            .iter()
            .copied()
            .filter(|l| *l != Lang::Pseudo)
            .collect();
        let (mut titles, mut all) = (Vec::new(), Vec::new());
        let mut df: HashMap<String, f32> = HashMap::new();
        for e in &entries {
            let (mut title, mut text) = (String::new(), String::new());
            for &l in &langs {
                title.push(' ');
                title.push_str(&text_in(l, &e.title));
                if !e.words.is_empty() {
                    title.push(' ');
                    title.push_str(&crate::i18n::text_in_ctx(l, "search words", e.words));
                }
                text.push_str(&format!(
                    " {} {}",
                    path_in(l, &e.path),
                    text_in(l, &e.description)
                ));
                for (_, h) in &e.settings {
                    text.push(' ');
                    text.push_str(&text_in(l, h));
                }
            }
            if let Some(op) = e.operation {
                title.push(' ');
                title.push_str(&op.replace('_', " "));
            }
            let t: HashSet<String> = grams(&title).into_iter().collect();
            let mut x: HashSet<String> = grams(&text).into_iter().collect();
            x.extend(t.iter().cloned());
            // How rare a trigram is, among the titles and people's words:
            // what tells one entry from another (paths share "Layer ›").
            for g in &t {
                *df.entry(g.clone()).or_default() += 1.0;
            }
            titles.push(t);
            all.push(x);
        }
        let n = entries.len() as f32;
        // A trigram only in descriptions is as rare as can be.
        for x in &all {
            for g in x {
                df.entry(g.clone()).or_insert(1.0);
            }
        }
        let idf = df
            .into_iter()
            .map(|(g, d)| (g, (1.0 + n / d).ln()))
            .collect();
        Index {
            entries,
            titles,
            all,
            idf,
        }
    })
}

/// The entries that best answer `question`, best first, at most `n`: none
/// when nothing shares enough of its words. Each word of the question
/// counts by how rare its trigrams are (filler such as "how do I" counts
/// little), and only where most of its trigrams are found; a word in the
/// title (or people's words for it) counts most.
pub fn search(question: &str, n: usize) -> Vec<Entry> {
    let ix = index();
    let words: Vec<(Vec<String>, f32)> = plain(question)
        .split(' ')
        .filter(|w| !w.is_empty())
        .filter_map(|w| {
            let g: Vec<String> = grams(w)
                .into_iter()
                .filter(|g| ix.idf.contains_key(g))
                .collect();
            if g.is_empty() {
                return None;
            }
            let weight = g.iter().map(|g| ix.idf[g]).sum::<f32>() / g.len() as f32;
            Some((g, weight))
        })
        .collect();
    let total: f32 = words.iter().map(|(_, w)| w).sum();
    if total == 0.0 {
        return Vec::new();
    }
    let found = |set: &HashSet<String>| -> f32 {
        words
            .iter()
            .map(|(g, w)| {
                let share = g.iter().filter(|x| set.contains(*x)).count() as f32 / g.len() as f32;
                // Most of a word: "crop" is not found in "drops".
                if share >= 0.75 { share * w } else { 0.0 }
            })
            .sum::<f32>()
            / total
    };
    let mut scored: Vec<(f32, usize)> = (0..ix.entries.len())
        .map(|i| (0.75 * found(&ix.titles[i]) + 0.25 * found(&ix.all[i]), i))
        .filter(|(s, _)| *s > 0.2)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored
        .into_iter()
        .take(n)
        .map(|(_, i)| ix.entries[i].clone())
        .collect()
}

/// The answer the `help` tool gives: the matches in `lang`, as lines.
pub fn answer(question: &str, lang: Lang) -> String {
    answer_with(question, None, lang)
}

/// AS-131: the matches of the model's `question` and of the person's own
/// `request`, taken in turn (the first of each, then the second...), each
/// once, up to five: a small model often looks up a vague word ("mask" for
/// a clipping mask), and the person's words find what they asked about.
pub fn answer_with(question: &str, request: Option<&str>, lang: Lang) -> String {
    let mut found = search(question, 5);
    if let Some(r) = request.filter(|r| !r.trim().is_empty()) {
        let theirs = search(r, 3);
        let mut merged: Vec<Entry> = Vec::new();
        for k in 0..found.len().max(theirs.len()) {
            for e in [found.get(k), theirs.get(k)].into_iter().flatten() {
                if !merged.iter().any(|m| m.path == e.path) {
                    merged.push(e.clone());
                }
            }
        }
        merged.truncate(5);
        found = merged;
    }
    if found.is_empty() {
        return "help: nothing in Pixtorium's menus or operations matches that. Say so; do not guess a menu or a shortcut. (A question about photography is answered from what you know.)".into();
    }
    let mut out = format!(
        "help: what Pixtorium has for this, in {} (answer from these, never from memory):",
        lang.tag()
    );
    for (k, e) in found.iter().enumerate() {
        let mut line = format!(
            "\n{}. {} — {}",
            k + 1,
            text_in(lang, &e.title),
            path_in(lang, &e.path)
        );
        if let Some(key) = e.shortcut {
            line.push_str(&format!(" ({key})"));
        }
        if !e.description.is_empty() {
            line.push_str(&format!(": {}", text_in(lang, &e.description)));
        }
        if !e.settings.is_empty() {
            let s: Vec<String> = e
                .settings
                .iter()
                .take(4)
                .map(|(n, h)| format!("{n}: {}", text_in(lang, h)))
                .collect();
            line.push_str(&format!(" Settings: {}.", s.join("; ")));
        }
        if let Some(op) = e.operation {
            line.push_str(&format!(
                " [operation `{op}`: apply it, or show_panel {{operation: {op}}} to open it]"
            ));
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AS-131: a vague word from the model and the person's own words:
    /// the thing they asked about is among the matches.
    #[test]
    fn help_looks_up_the_persons_words_too() {
        let alone = answer("mask", Lang::De);
        let both = answer_with(
            "mask",
            Some("Wie erstelle oder hebe ich eine Schnittmaske auf?"),
            Lang::De,
        );
        assert!(both.contains("Ctrl+Alt+G"), "{both}");
        assert!(both.lines().count() <= 6, "{both}");
        // Each entry once.
        let paths: Vec<&str> = both
            .lines()
            .skip(1)
            .filter_map(|l| l.split(" — ").nth(1))
            .collect();
        let mut unique = paths.clone();
        unique.dedup();
        assert_eq!(paths.len(), unique.len());
        // Without the person's words, the answer is as before.
        assert_eq!(answer_with("mask", None, Lang::De), alone);
    }

    /// AS-131: a choice shown as a menu command is in the person's language.
    #[test]
    fn a_choice_in_a_menu_path_is_translated() {
        let fr = crate::i18n::path_in(Lang::Fr, "Adjust › Smart tune › Inside flash");
        assert!(fr.ends_with("Flash en intérieur"), "{fr}");
    }

    fn titles(q: &str) -> Vec<String> {
        search(q, 5).into_iter().map(|e| e.path).collect()
    }

    /// AS-124: a question in English finds the command, with its menu path
    /// and shortcut; the operation it runs is named.
    #[test]
    fn help_finds_the_command_in_english() {
        let found = search("how do I adjust curves", 5);
        assert!(
            found.iter().any(|e| e.operation == Some("curves")),
            "{:?}",
            titles("how do I adjust curves")
        );
        let undo = search("undo", 5);
        assert!(
            undo.iter()
                .any(|e| e.title.starts_with("Undo") && e.shortcut.is_some()),
            "{undo:?}"
        );
    }

    /// AS-124: a question in another language finds it by that language's
    /// words, and the answer is in the language asked.
    #[test]
    fn help_answers_in_the_language_asked() {
        for lang in [Lang::Ja, Lang::Ru, Lang::De, Lang::Ar] {
            let word = text_in(lang, "Curves");
            assert_ne!(word, "Curves", "{lang:?} has a word for Curves");
            let found = search(&word, 5);
            assert!(
                found.iter().any(|e| e.operation == Some("curves")),
                "{lang:?} {word}: {:?}",
                titles(&word)
            );
            let said = answer(&word, lang);
            assert!(said.contains(&word), "{lang:?}: {said}");
            assert!(said.contains("[operation `curves`"), "{said}");
        }
    }

    /// AS-124: the name of a thing finds it in any of the app's languages,
    /// and the answer comes in the language asked: an English word answered
    /// in Japanese, a Chinese one finding Undo with its shortcut.
    #[test]
    fn a_name_in_any_language_finds_the_thing() {
        let first = |q: &str| {
            search(q, 1)
                .first()
                .map(|e| e.path.clone())
                .unwrap_or_default()
        };
        assert_eq!(first("undo"), "Edit › Undo");
        assert_eq!(first("撤销"), "Edit › Undo");
        assert_eq!(first("layers"), "Panel › Layers");
        assert_eq!(first("calques"), "Panel › Layers");
        assert!(
            search("crop", 2)
                .iter()
                .any(|e| e.path == "Tools › Crop tool")
        );
        let said = answer("undo", Lang::Ja);
        assert!(
            said.contains(&path_in(Lang::Ja, "Edit › Undo")) && said.contains("Ctrl+Z"),
            "{said}"
        );
    }

    /// AS-124: nothing matching is said so, never guessed.
    #[test]
    fn help_says_when_nothing_matches() {
        assert!(search("qqqqxx zzzzyy", 5).is_empty());
        assert!(answer("qqqqxx zzzzyy", Lang::En).contains("nothing in Pixtorium"));
        assert!(search("", 5).is_empty());
    }

    /// Every operation in a menu is in the help.
    #[test]
    fn every_placed_operation_is_in_the_help() {
        let ops: std::collections::HashSet<&str> =
            index().entries.iter().filter_map(|e| e.operation).collect();
        let placed = crate::ui::commands::placed_ops();
        let missing: Vec<&&str> = placed.keys().filter(|k| !ops.contains(**k)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
