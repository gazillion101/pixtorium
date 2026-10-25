//! The interface's languages (docs/requirements/localization.md): the
//! pseudo-language over the main screens (LC-9), View › Language (LC-5),
//! and what agents read staying English (LC-2).
//!
//! A test binary of its own: the language is one for the whole program, so
//! the tests here take turns, and the other end-to-end tests (another
//! process) only ever see English.

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use pixtorium::core::Image;
use pixtorium::formats;
use pixtorium::i18n::{self, Lang, tr};
use pixtorium::ui::App;

/// One test at a time: they change the program's language.
static ONE: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

struct Run {
    h: Harness<'static, App>,
    _dir: tempfile::TempDir,
}

const W: f32 = 1400.0;
const H: f32 = 900.0;

/// The app with a 160 × 100 photo and `ini` as its settings.
fn start(ini: &str, with_photo: bool) -> Run {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, ini).expect("settings");
    // SAFETY: the tests here run one at a time (ONE), and nothing else in
    // this process reads the environment meanwhile.
    unsafe {
        std::env::set_var("PIXTORIUM_SETTINGS", &settings);
        std::env::set_var("PIXTORIUM_LANG", "en");
    }
    let paths = if with_photo {
        vec![photo(dir.path())]
    } else {
        vec![]
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(W, H))
        .build_eframe(move |cc| App::new(cc, paths, false));
    h.run_steps(4);
    Run { h, _dir: dir }
}

fn photo(dir: &Path) -> PathBuf {
    let mut img = Image::new(160, 100, [0, 0, 0]);
    for y in 0..100 {
        for x in 0..160 {
            img.set(x, y, [(x * 255 / 160) as u8, (y * 255 / 100) as u8, 90]);
        }
    }
    let p = dir.join("a.png");
    formats::save(&p, &img, None).expect("save test photo");
    p
}

/// A node's text: a label's value, else its name.
fn text_of(n: &egui_kittest::Node<'_>) -> Option<String> {
    let a = n.accesskit_node();
    let t = if a.role() == egui::accesskit::Role::Label {
        a.value().or_else(|| a.label())
    } else {
        a.label()
    };
    t.map(|t| t.to_string()).filter(|t| !t.trim().is_empty())
}

/// What is on the screen: (node id, text, bounds).
type Seen = Vec<(String, String, Option<egui::accesskit::Rect>)>;

fn seen(r: &Run) -> Seen {
    r.h.query_all_by(|_| true)
        .filter_map(|n| {
            let t = text_of(&n)?;
            let a = n.accesskit_node();
            Some((format!("{:?}", a.id()), t, a.bounding_box()))
        })
        .collect()
}

/// Words people can read that are allowed to stay as they are: shortcut
/// keys, product names, the languages' own names (LC-5).
const KEPT: &[&str] = &[
    "Ctrl", "Shift", "Alt", "Esc", "Enter", "Delete", "Claude", "Code", "Codex", "Desktop",
    "ChatGPT", "English", "png",
];

/// English left in a text shown in the pseudo-language: a word of two or
/// more Latin letters outside the pseudo-language's brackets.
fn english_in(s: &str) -> Option<String> {
    let mut s = s.to_string();
    for l in Lang::ALL {
        s = s.replace(l.native_name(), "");
    }
    let mut outside = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find('[') {
        outside.push_str(&rest[..i]);
        match rest[i..].find("·]") {
            Some(end) => rest = &rest[i + end + "·]".len()..],
            None => {
                outside.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    outside.push_str(rest);
    outside
        .split(|c: char| !c.is_ascii_alphabetic())
        .find(|w| w.len() >= 2 && !KEPT.contains(w))
        .map(|w| w.to_string())
}

/// Labels still in English that the check expects for now: the parts of
/// the interface not yet passed through `tr` (LC-7), one per line in
/// `tests/l10n_gaps.txt` (an icon's glyph and the spaces around are
/// ignored). Each line is removed as its part is translated
/// (docs/requirements/localization.md, Order of work, step 2); the test
/// fails on a line that no screen shows in English any more, so the list
/// only shrinks.
const GAPS: &str = include_str!("l10n_gaps.txt");

fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !('\u{e000}'..='\u{f8ff}').contains(c))
        .collect::<String>()
        .trim()
        .to_string()
}

static GAP_USED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn known_gap(text: &str) -> bool {
    let t = plain(text);
    let hit = GAPS.lines().any(|l| l == t);
    if hit {
        GAP_USED.lock().unwrap_or_else(|e| e.into_inner()).push(t);
    }
    hit
}

/// Lines of the gaps list that no screen showed in English.
fn stale_gaps() -> Vec<&'static str> {
    let used = GAP_USED.lock().unwrap_or_else(|e| e.into_inner());
    GAPS.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !used.iter().any(|u| u == l))
        .collect()
}

/// What a screen shows that is still English or runs off the window.
fn problems(screen: &str, shown: &Seen) -> Vec<String> {
    let mut out = Vec::new();
    for (_, t, b) in shown {
        if let Some(w) = english_in(t)
            && !known_gap(t)
        {
            out.push(format!("{screen}: English \"{w}\" in {t:?}"));
        }
        if let Some(b) = b
            && (b.x0 < -0.5 || b.y0 < -0.5 || b.x1 > W as f64 + 0.5 || b.y1 > H as f64 + 0.5)
        {
            out.push(format!("{screen}: {t:?} runs off the window ({b:?})"));
        }
    }
    out
}

/// What appeared since `before`.
fn new_since(before: &Seen, now: Seen) -> Seen {
    let ids: std::collections::HashSet<&String> = before.iter().map(|(i, _, _)| i).collect();
    now.into_iter()
        .filter(|(i, _, _)| !ids.contains(i))
        .collect()
}

/// The menus and submenus checked, by their English names. Menus or
/// items whose commands are all operations (Adjust's groups, Filters,
/// Enhance, Effects' submenus) are opened too; their operation titles are
/// known gaps.
const MENUS: &[&[&str]] = &[
    &["File"],
    &["File", "Open a sample"],
    &["Edit"],
    &["Edit", "Macros"],
    &["Select"],
    &["Image"],
    &["Adjust"],
    &["Adjust", "Tone"],
    &["Fill"],
    &["Fill", "Gradient"],
    &["Fill", "Pattern"],
    &["Filters"],
    &["Layer"],
    &["Layer", "Layer mask"],
    &["Enhance"],
    &["Effects"],
    &["Effects", "Stylize"],
    &["View"],
    &["View", "Zoom"],
    &["View", "Theme"],
    &["View", "Interface size"],
    &["View", "Language"],
    &["View", "Grid spacing"],
    &["Agents"],
    &["Help"],
];

/// The tools whose options bars are checked: their English names.
const TOOLS: &[&str] = &[
    "Move",
    "Rectangle",
    "Magic wand",
    "Text",
    "Brush",
    "Spot healing",
    "Eyedropper",
    "Ruler",
    "Gradient",
    "Shape",
    "Crop",
];

fn open_menu(r: &mut Run, path: &[&'static str]) -> Seen {
    let before = seen(r);
    for (i, name) in path.iter().enumerate() {
        let label = tr(name);
        if i == 0 {
            r.h.get_by_label_contains(label).click();
        } else {
            // A submenu's button ends with an arrow.
            let want = format!("{label} ⏵");
            r.h.get_by_label(&want).hover();
        }
        r.h.run_steps(3);
    }
    new_since(&before, seen(r))
}

fn close_menus(r: &mut Run) {
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
}

/// LC-9: in the pseudo-language the menus, the toolbox and the tool
/// options bars show no English and nothing runs off the window.
///
/// Known gaps, as the interface is translated part by part (localization.md,
/// Order of work, step 2), to be added here as screens when their part lands:
/// the Operation panel (an operation open), the Gallery, Layers, History and
/// Assistant panels, the welcome, the status line's hints and messages,
/// the dialogs, Help › Keyboard shortcuts and About.
fn menus_and_tools(r: &mut Run) -> Vec<String> {
    let mut found = Vec::new();
    for path in MENUS {
        let shown = open_menu(r, path);
        assert!(!shown.is_empty(), "{path:?} opened");
        found.extend(problems(&format!("menu {}", path.join(" › ")), &shown));
        close_menus(r);
    }
    // The menu bar itself.
    let bar: Seen = seen(r)
        .into_iter()
        .filter(|(_, _, b)| b.is_some_and(|b| b.y1 < 30.0))
        .collect();
    found.extend(problems("menu bar", &bar));
    // The toolbox (under the options bar): each tool's name and key, as
    // its tooltip and accessible name say.
    let toolbox: Seen = seen(r)
        .into_iter()
        .filter(|(_, _, b)| b.is_some_and(|b| b.x1 < 60.0 && b.y0 > 70.0 && b.y1 < H as f64 - 80.0))
        .collect();
    assert!(toolbox.len() >= 12, "{toolbox:?}");
    found.extend(problems("toolbox", &toolbox));
    // Each tool's options bar: the row that starts with the tool's name.
    for name in TOOLS {
        let label = tr(name);
        let button =
            r.h.get_all_by_label_contains(label)
                .find(|n| {
                    n.accesskit_node()
                        .bounding_box()
                        .is_some_and(|b| b.x1 < 60.0)
                })
                .unwrap_or_else(|| panic!("toolbox button for {name}"));
        button.click();
        r.h.run_steps(3);
        let all = seen(r);
        let Some(row) = all
            .iter()
            .filter(|(_, t, b)| t == label && b.is_some_and(|b| b.y0 > 20.0 && b.y1 < 70.0))
            .filter_map(|(_, _, b)| *b)
            .min_by(|a, b| a.y0.total_cmp(&b.y0))
        else {
            panic!("the options bar names the {name} tool");
        };
        let bar: Seen = all
            .into_iter()
            .filter(|(_, _, b)| {
                b.is_some_and(|b| {
                    let mid = (b.y0 + b.y1) / 2.0;
                    mid > row.y0 - 6.0 && mid < row.y1 + 6.0
                })
            })
            .collect();
        // The bar scrolls sideways when its tool's options are wider than
        // the window (UX-257), so only the words are checked here.
        let words: Seen = bar.into_iter().map(|(i, t, _)| (i, t, None)).collect();
        found.extend(problems(&format!("{name} options"), &words));
    }
    found
}

/// The parts of the window below the menu bar and above the status line,
/// as words: for the panels, the dialogs and the palette (the canvas has
/// none).
fn window_words(r: &Run) -> Seen {
    seen(r).into_iter().map(|(i, t, _)| (i, t, None)).collect()
}

fn click_menu(r: &mut Run, path: &[&str]) {
    for (i, name) in path.iter().enumerate() {
        let label = i18n::pseudo(name);
        if i == 0 {
            r.h.get_by_label_contains(&label).click();
        } else if i + 1 < path.len() {
            let want = format!("{label} ⏵");
            r.h.get_by_label(&want).hover();
        } else {
            r.h.get_by_label_contains(&label).click();
        }
        r.h.run_steps(3);
    }
}

/// LC-9, step 2 of the order of work: an open operation (its title,
/// description, parameter labels and choices), the Gallery and the other
/// panels, and the command palette show no English.
fn panels(r: &mut Run) -> Vec<String> {
    let mut found = Vec::new();
    // An operation with sliders, and one with choices (Blur: method).
    for path in [
        &["Adjust", "Light"][..],
        &["Filters", "Blur", "Gaussian"][..],
    ] {
        click_menu(r, path);
        found.extend(problems(&format!("panel {path:?}"), &window_words(r)));
    }
    for tab in ["Gallery", "Layers", "History", "Assistant"] {
        match r.h.query_by_label_contains(&i18n::pseudo(tab)) {
            Some(b) => b.click(),
            // Still in English: reported as English with the rest.
            None => r.h.get_by_label_contains(tab).click(),
        }
        r.h.run_steps(3);
        if tab == "Gallery" {
            // The thumbnails are made in the background: wait until no
            // more arrive.
            let (mut last, mut quiet) = (0, 0);
            for _ in 0..800 {
                let now = seen(r)
                    .iter()
                    .filter(|(_, t, _)| t.contains("preview"))
                    .count();
                if now > 0 && now == last {
                    quiet += 1;
                    if quiet >= 12 {
                        break;
                    }
                } else {
                    quiet = 0;
                    last = now;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
                r.h.run_steps(1);
            }
        }
        found.extend(problems(&format!("{tab} panel"), &window_words(r)));
    }
    // The command palette.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    r.h.run_steps(3);
    found.extend(problems("palette", &window_words(r)));
    found
}

/// The status line: hints for each tool, messages, notices and errors
/// (step 2, part 3).
fn status_line(r: &mut Run) -> Vec<String> {
    let _ = r;
    Vec::new()
}

/// The dialogs and windows: New, Save As, Export, Batch, Resize, Canvas
/// size, text, macros, confirmations, Welcome, Help, About, Feedback,
/// Settings (step 2, part 4).
fn dialogs(r: &mut Run) -> Vec<String> {
    let _ = r;
    Vec::new()
}

/// LC-9: in the pseudo-language the menus, the toolbox, the tool options
/// bars, an open operation, the panels and the command palette show no
/// English and nothing runs off the window (the open operation's and
/// panels' words are checked, not their places).
///
/// Known gaps, as the interface is translated part by part (localization.md,
/// Order of work, step 2), are in `l10n_gaps.txt`.
#[test]
fn the_pseudo_language_leaves_no_english_on_the_translated_screens() {
    let _turn = one_at_a_time();
    let mut r = start("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n", true);
    assert_eq!(i18n::current(), Lang::Pseudo, "the setting is read");
    let mut found = menus_and_tools(&mut r);
    found.extend(panels(&mut r));
    found.extend(status_line(&mut r));
    found.extend(dialogs(&mut r));
    let stale = stale_gaps();
    assert!(
        found.is_empty() && stale.is_empty(),
        "{} problems:\n{}\nthese lines of l10n_gaps.txt are no longer English on any screen, remove them:\n{}",
        found.len(),
        found.join("\n"),
        stale.join("\n")
    );
}

/// LC-5: the system's language at first (here English, as
/// `PIXTORIUM_LANG` says), marked in View › Language; a choice changes
/// the interface at once and is kept in the settings.
#[test]
fn view_language_switches_at_once_and_is_kept() {
    let _turn = one_at_a_time();
    let mut r = start("[ONBOARDING]\nDONE=1\n", true);
    assert_eq!(i18n::current(), Lang::En);
    r.h.get_by_label("View").click();
    r.h.run_steps(2);
    r.h.get_by_label("Language ⏵").hover();
    r.h.run_steps(3);
    r.h.get_by_label("English (system)");
    r.h.get_by_label("Deutsch (beta)");
    r.h.get_by_label("Русский (beta)");
    r.h.get_by_label("日本語 (beta)");
    r.h.get_by_label("Pseudo").click();
    r.h.run_steps(3);
    assert_eq!(i18n::current(), Lang::Pseudo);
    // The next frame is in the new language.
    assert!(r.h.query_by_label("View").is_none());
    r.h.get_by_label(&i18n::pseudo("View"));
    let ini = std::fs::read_to_string(r._dir.path().join("pixtorium.ini")).unwrap_or_default();
    assert!(ini.contains("LANGUAGE=pseudo"), "{ini}");
    // And back, through the menus in the pseudo-language.
    r.h.get_by_label(&i18n::pseudo("View")).click();
    r.h.run_steps(2);
    r.h.get_by_label(&format!("{} ⏵", i18n::pseudo("Language")))
        .hover();
    r.h.run_steps(3);
    r.h.get_by_label_contains("English").click();
    r.h.run_steps(3);
    assert_eq!(i18n::current(), Lang::En);
    r.h.get_by_label("View");
    let ini = std::fs::read_to_string(r._dir.path().join("pixtorium.ini")).unwrap_or_default();
    assert!(ini.contains("LANGUAGE=en"), "{ini}");
}

/// LC-5: with nothing chosen, the system's language, if Pixtorium has it.
#[test]
fn the_first_run_follows_the_system_language() {
    let _turn = one_at_a_time();
    for (locale, want) in [
        ("de_DE.UTF-8", Lang::De),
        ("zh-CN", Lang::ZhHans),
        ("pt_BR.UTF-8", Lang::En),
    ] {
        // SAFETY: one test at a time (ONE); `start` reads it as the app starts.
        unsafe { std::env::set_var("PIXTORIUM_LANG", locale) };
        let dir = tempfile::tempdir().expect("temp dir");
        let settings = dir.path().join("pixtorium.ini");
        std::fs::write(&settings, "[ONBOARDING]\nDONE=1\n").expect("settings");
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", &settings) };
        let mut h = Harness::builder()
            .with_size(egui::vec2(W, H))
            .build_eframe(move |cc| App::new(cc, vec![], false));
        h.run_steps(2);
        assert_eq!(i18n::current(), want, "{locale}");
        assert_eq!(i18n::system(), want, "{locale}");
    }
    i18n::set(Lang::En);
}

/// LC-2: agents see the same Pixtorium whatever the interface's
/// language: the tool list, list_operations and a tool's reply are the
/// same in the pseudo-language as in English.
#[test]
fn what_agents_read_stays_english() {
    let _turn = one_at_a_time();
    let talk = |lang: Lang| -> Vec<String> {
        i18n::set(lang);
        let mut s = pixtorium::mcp::Server::new();
        let mut call = |id: u32, method: &str, params: serde_json::Value| {
            let line =
                serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            s.handle_line(&line.to_string()).unwrap_or_default()
        };
        vec![
            call(1, "tools/list", serde_json::json!({})),
            call(
                2,
                "tools/call",
                serde_json::json!({"name": "list_operations", "arguments": {}}),
            ),
            call(
                3,
                "tools/call",
                serde_json::json!({"name": "new_image", "arguments": {"width": 40, "height": 30}}),
            ),
            call(
                4,
                "tools/call",
                serde_json::json!({"name": "apply", "arguments": {"operation": "invert"}}),
            ),
        ]
    };
    let english = talk(Lang::En);
    let pseudo = talk(Lang::Pseudo);
    i18n::set(Lang::En);
    assert!(english[0].contains("list_operations"), "{}", english[0]);
    assert!(english[1].contains("invert"), "list_operations answered");
    assert!(!english[3].contains("isError\":true"), "{}", english[3]);
    for (e, p) in english.iter().zip(&pseudo) {
        assert_eq!(e, p);
    }
}
