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
use std::sync::atomic::{AtomicU32, Ordering};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use pixtorium::core::Image;
use pixtorium::formats;
use pixtorium::i18n::{self, Lang, tr};
use pixtorium::ui::App;

/// A translation as the accessibility tree names it: Arabic as written,
/// not the codes it is drawn with (LC-20).
fn named(english: &'static str) -> String {
    pixtorium::arabic::written_as(i18n::tr(english))
}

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

/// The window's size in points, of the latest `start`: what text must stay
/// inside (LC-9).
static WINDOW: (AtomicU32, AtomicU32) = (AtomicU32::new(W as u32), AtomicU32::new(H as u32));

fn window() -> (f64, f64) {
    (
        WINDOW.0.load(Ordering::Relaxed) as f64,
        WINDOW.1.load(Ordering::Relaxed) as f64,
    )
}

/// The app with a 160 × 100 photo and `ini` as its settings.
fn start(ini: &str, with_photo: bool) -> Run {
    start_sized(ini, with_photo, W, H)
}

fn start_sized(ini: &str, with_photo: bool, w: f32, h: f32) -> Run {
    WINDOW.0.store(w as u32, Ordering::Relaxed);
    WINDOW.1.store(h as u32, Ordering::Relaxed);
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
        .with_size(egui::vec2(w, h))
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
    "Ctrl",
    "Shift",
    "Alt",
    "Esc",
    "Enter",
    "Delete",
    "Claude",
    "Code",
    "Codex",
    "Desktop",
    "ChatGPT",
    "English",
    "png",
    "Ollama",
    "KB",
    "MB",
    "px",
    "Pixtorium",
];

/// English left in a text shown in the pseudo-language: a word of two or
/// more Latin letters outside the pseudo-language's brackets.
fn english_in(s: &str) -> Option<String> {
    let mut s = s.to_string();
    for l in Lang::ALL {
        s = s.replace(l.native_name(), "").replace(l.display_name(), "");
    }
    // The language list's marks are the same in every language (LC-5).
    s = s.replace("(system)", "").replace("(beta)", "");
    // What is outside the brackets, which nest when a pseudo-text fills
    // a placeholder of another.
    let mut outside = String::new();
    let (mut depth, mut open_at) = (0usize, 0usize);
    let mut at = 0;
    while at < s.len() {
        let rest = &s[at..];
        if depth > 0 && rest.starts_with("·]") {
            depth -= 1;
            at += "·]".len();
        } else if rest.starts_with('[') {
            if depth == 0 {
                open_at = at;
            }
            depth += 1;
            at += 1;
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            if depth == 0 {
                outside.push(c);
            }
            at += c.len_utf8();
        }
    }
    if depth > 0 {
        outside.push_str(&s[open_at..]);
    }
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

/// The release notes are the changelog, which stays in English (a record
/// of what each version did, not interface text).
const CHANGELOG: &str = include_str!("../CHANGELOG.md");

/// Words the toolkit itself puts on screen (none: windows have our own,
/// translated close button, UX-286).
const TOOLKIT: &[&str] = &[];

fn known_gap(text: &str) -> bool {
    let t = plain(text);
    if TOOLKIT.contains(&t.as_str())
        || CHANGELOG.lines().any(|l| {
            l.trim()
                .trim_start_matches("- ")
                .trim_start_matches("# ")
                .trim_start_matches("## ")
                == t
        })
    {
        return true;
    }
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

/// The texts of a screen that run off the window (LC-9).
fn runs_off(screen: &str, shown: &Seen) -> Vec<String> {
    let (w, h) = window();
    shown
        .iter()
        .filter_map(|(_, t, b)| {
            let b = (*b)?;
            (b.x0 < -0.5 || b.y0 < -0.5 || b.x1 > w + 0.5 || b.y1 > h + 0.5)
                .then(|| format!("{screen}: {t:?} runs off the window ({b:?})"))
        })
        .collect()
}

/// The texts of a row (the menu bar, the status line) that run into each
/// other: two words in one row whose places overlap.
fn overlapping(screen: &str, row: &Seen) -> Vec<String> {
    let mut out = Vec::new();
    for (i, (_, ta, a)) in row.iter().enumerate() {
        for (_, tb, b) in &row[i + 1..] {
            let (Some(a), Some(b)) = (a, b) else { continue };
            let across = a.x1.min(b.x1) - a.x0.max(b.x0);
            let down = a.y1.min(b.y1) - a.y0.max(b.y0);
            // One text inside another is a container with its label.
            let inside = (a.x0 >= b.x0 - 0.5
                && a.x1 <= b.x1 + 0.5
                && a.y0 >= b.y0 - 0.5
                && a.y1 <= b.y1 + 0.5)
                || (b.x0 >= a.x0 - 0.5
                    && b.x1 <= a.x1 + 0.5
                    && b.y0 >= a.y0 - 0.5
                    && b.y1 <= a.y1 + 0.5);
            if across > 1.0 && down > 1.0 && !inside {
                out.push(format!("{screen}: {ta:?} and {tb:?} overlap"));
            }
        }
    }
    out
}

/// `shown` checked sideways only: the places of what a scrolled page shows,
/// up and down left out (LC-9).
fn sideways(shown: Seen) -> Seen {
    shown
        .into_iter()
        .map(|(i, t, b)| {
            let b = b.map(|b| egui::accesskit::Rect {
                y0: 0.0,
                y1: 1.0,
                ..b
            });
            (i, t, b)
        })
        .collect()
}

#[test]
fn a_scrolled_page_is_checked_only_sideways() {
    let (w, h) = window();
    let at = |x1: f64, y1: f64| egui::accesskit::Rect {
        x0: 10.0,
        y0: y1 - 15.0,
        x1,
        y1,
    };
    let shown: Seen = vec![
        (
            "a".into(),
            "below the fold".into(),
            Some(at(100.0, h + 40.0)),
        ),
        (
            "b".into(),
            "past the side".into(),
            Some(at(w + 40.0, 100.0)),
        ),
    ];
    let off = runs_off("page", &sideways(shown));
    assert_eq!(off.len(), 1, "{off:?}");
    assert!(off[0].contains("past the side"));
}

/// What a screen shows that is still English or runs off the window.
fn problems(screen: &str, shown: &Seen) -> Vec<String> {
    let mut out = Vec::new();
    for (_, t, _) in shown {
        if let Some(w) = english_in(t)
            && !known_gap(t)
        {
            out.push(format!("{screen}: English \"{w}\" in {t:?}"));
        }
    }
    out.extend(runs_off(screen, shown));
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
    &["Edit", "Fill"],
    &["Edit", "Fill", "Gradient"],
    &["Edit", "Fill", "Pattern"],
    &["Image", "Transform"],
    &["Filters"],
    &["Filters", "Blur"],
    &["Filters", "Noise & artifacts"],
    &["Filters", "Outlines & edges"],
    &["Filters", "Retouch"],
    &["Filters", "Face & skin"],
    &["Filters", "Restore"],
    &["Layer"],
    &["Layer", "Layer mask"],
    &["Effects"],
    &["Effects", "Paper art"],
    &["Effects", "Paint & ink"],
    &["Effects", "Flat & graphic"],
    &["Effects", "Mosaic & tiles"],
    &["Effects", "Warp & liquify"],
    &["Effects", "Water & glass"],
    &["Effects", "Texture"],
    &["Effects", "Explosions and collapses"],
    &["View"],
    &["View", "Zoom"],
    &["View", "Appearance"],
    &["View", "Appearance", "Theme"],
    &["View", "Appearance", "Interface size"],
    &["View", "Appearance", "Language"],
    &["View", "Show"],
    &["View", "Show", "Grid spacing"],
    &["View", "Panels"],
    &["File", "New"],
    &["File", "Prepare for"],
    &["Edit", "Snapshots"],
    &["Select", "Find"],
    &["Select", "Saved selections"],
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

/// UX-266: brings the named tool's button into its toolbox slot, by its
/// group's flyout when the slot shows another tool (checking the flyout).
fn reach_tool(r: &mut Run, name: &'static str, found: &mut Vec<String>) {
    let label = tr(name);
    let in_slot = |r: &Run| {
        r.h.query_all_by_label_contains(label)
            .find(|n| {
                n.accesskit_node()
                    .bounding_box()
                    .is_some_and(|b| b.x1 < 60.0)
            })
            .is_some()
    };
    // UX-266: a tool the slot does not show is in its group's flyout.
    if !in_slot(r) {
        let group = match name {
            "Magic wand" => "Selection tools",
            "Spot healing" => "Painting tools",
            "Eyedropper" | "Ruler" => "Picking tools",
            _ => "Drawing tools",
        };
        let marker =
            r.h.query_all_by_label_contains(tr(group))
                .find(|n| {
                    n.accesskit_node()
                        .bounding_box()
                        .is_some_and(|b| b.x1 < 60.0)
                })
                .unwrap_or_else(|| panic!("the flyout marker for {group}"));
        marker.click();
        r.h.run_steps(3);
        let flyout: Seen = seen(r)
            .into_iter()
            .filter(|(_, _, b)| b.is_some_and(|b| b.x0 > 50.0 && b.x1 < 320.0 && b.y0 > 70.0))
            .collect();
        found.extend(problems(&format!("flyout {group}"), &flyout));
        let item =
            r.h.query_all_by_label_contains(label)
                .find(|n| {
                    n.accesskit_node()
                        .bounding_box()
                        .is_some_and(|b| b.x0 > 50.0 && b.x1 < 320.0)
                })
                .unwrap_or_else(|| panic!("flyout item for {name}"));
        item.click();
        r.h.run_steps(3);
    }
}

fn open_menu(r: &mut Run, path: &[&'static str]) -> Seen {
    let before = seen(r);
    for (i, name) in path.iter().enumerate() {
        let label = tr(name);
        if i == 0 {
            r.h.get_by_label_contains(label).click();
        } else {
            // A submenu's button ends with an arrow.
            // (The Language entry has a globe in front.)
            let globe = if *name == "Language" {
                format!("{} ", egui_phosphor::regular::GLOBE)
            } else {
                String::new()
            };
            let want = format!("{globe}{label} ⏵");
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
    assert!(toolbox.len() >= 8, "{toolbox:?}");
    found.extend(problems("toolbox", &toolbox));
    // Each tool's options bar: the row that starts with the tool's name.
    for name in TOOLS {
        let label = tr(name);
        reach_tool(r, name, &mut found);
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

/// The panels' words and their places, sideways only: the panels scroll up
/// and down, so what is below the fold is not out of place, but nothing
/// may run past the window's side (LC-9).
fn panel_nodes(r: &Run) -> Seen {
    let (w, h) = window();
    seen(r)
        .into_iter()
        .map(|(i, t, b)| {
            let b = b.map(|b| {
                // The panel's frame keeps 8 points of room at its edge:
                // text in it that reaches the window's edge is cut by it.
                let in_dock = b.y0 > 60.0 && b.y1 < h - 80.0 && b.x0 > w / 2.0;
                egui::accesskit::Rect {
                    y0: 0.0,
                    y1: 1.0,
                    x1: if in_dock { b.x1 + 8.0 } else { b.x1 },
                    ..b
                }
            });
            (i, t, b)
        })
        .collect()
}

fn click_menu(r: &mut Run, path: &[&str]) {
    for (i, name) in path.iter().enumerate() {
        let label = i18n::pseudo(name);
        if i == 0 {
            r.h.get_by_label(&label).click();
        } else if i + 1 < path.len() {
            let want = format!("{label} ⏵");
            r.h.get_by_label(&want).hover();
        } else {
            r.h.get_all_by_label_contains(&label)
                .next()
                .unwrap_or_else(|| panic!("{path:?}"))
                .click();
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
        // The editors on a histogram and the lists, with their Load rows.
    ] {
        click_menu(r, path);
        found.extend(problems(&format!("panel {path:?}"), &panel_nodes(r)));
    }
    // The long Adjust menu runs off a short window: by the palette (an
    // English query finds it in any language).
    for (query, title) in [
        ("curves", "Curves"),
        ("levels", "Levels"),
        ("selective color", "Selective color"),
        ("gradient map", "Gradient map"),
        ("color lookup", "Color lookup"),
    ] {
        r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
        r.h.run_steps(2);
        r.h.event(egui::Event::Text(query.to_string()));
        r.h.run_steps(2);
        r.h.key_press(egui::Key::Enter);
        r.h.run_steps(3);
        let heading = i18n::pseudo(title);
        assert!(
            seen(r).iter().any(|(_, t, _)| *t == heading),
            "{title} is open in its panel"
        );
        found.extend(problems(&format!("panel {query}"), &panel_nodes(r)));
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
        found.extend(problems(&format!("{tab} panel"), &panel_nodes(r)));
    }
    found.extend(panel_states(r));
    // The command palette.
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    r.h.run_steps(3);
    found.extend(problems("palette", &window_words(r)));
    found
}

/// Clicks the first button or label that holds `english` (as the
/// pseudo-language shows it, else as it is, which `problems` reports).
fn press(r: &mut Run, english: &str) {
    let want = i18n::pseudo(english);
    let node = r.h.query_all_by_label_contains(&want).next();
    match node {
        Some(n) => n.click(),
        None => r.h.get_by_label_contains(english).click(),
    }
    r.h.run_steps(3);
}

/// The panels in their other states: a look open in the Operation panel,
/// Layers with a locked layer, a group, an adjustment layer being edited
/// and the question about deleting a group, History with steps, and the
/// Assistant's model settings.
fn panel_states(r: &mut Run) -> Vec<String> {
    let mut found = Vec::new();
    let mut check = |r: &mut Run, name: &str| found.extend(problems(name, &panel_nodes(r)));
    // A built-in look opens in the Operation panel, with Blend and Preview.
    press(r, "Gallery");
    press(r, "Vivid");
    check(r, "a look open");
    press(r, "Cancel");
    // Layers: a new layer, locked; a group; an adjustment layer.
    press(r, "Layers");
    press(r, "New layer");
    press(r, "Lock all");
    check(r, "a locked layer");
    press(r, "Lock all");
    press(r, "Group layer");
    check(r, "a group");
    press(r, "Delete layer");
    check(r, "delete the group?");
    press(r, "Group and contents");
    press(r, "Adjustment");
    press(r, "Light");
    check(r, "an adjustment layer open");
    press(r, "Apply");
    press(r, "Layers");
    check(r, "Layers with an adjustment");
    press(r, "Mask");
    check(r, "the Mask menu");
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(2);
    press(r, "History");
    check(r, "History with steps");
    press(r, "Assistant");
    press(r, "Model settings");
    check(r, "the model settings");
    found
}

/// The status line: hints for each tool, messages, notices and errors
/// (step 2, part 3).
fn status_line(_shared: &mut Run) -> Vec<String> {
    /// The words in the status bar, along the window's bottom edge.
    fn bar(r: &Run) -> Seen {
        seen(r)
            .into_iter()
            .filter(|(_, _, b)| b.is_some_and(|b| b.y0 > H as f64 - 40.0))
            .map(|(i, t, _)| (i, t, None))
            .collect()
    }
    // Its own window, so that the other screens start from the usual state.
    let mut own = start("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n", true);
    let r = &mut own;
    let mut found = Vec::new();
    // No image yet: how to start.
    {
        let empty = start("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n", false);
        let words = bar(&empty);
        assert!(!words.is_empty(), "the status bar says how to start");
        found.extend(problems("status line (no image)", &words));
    }
    // The hint for each tool, over the whole image and over a selection.
    for name in TOOLS {
        let label = tr(name);
        reach_tool(r, name, &mut found);
        r.h.get_all_by_label_contains(label)
            .find(|n| {
                n.accesskit_node()
                    .bounding_box()
                    .is_some_and(|b| b.x1 < 60.0)
            })
            .unwrap_or_else(|| panic!("toolbox button for {name}"))
            .click();
        r.h.run_steps(3);
        found.extend(problems(&format!("status line ({name})"), &bar(r)));
    }
    // A message about a command that cannot run yet, and the notice that
    // follows an applied operation.
    click_menu(r, &["Image", "Crop to selection"]);
    let words = bar(r);
    assert!(!words.is_empty(), "a message is said");
    found.extend(problems("status line (message)", &words));
    click_menu(r, &["Adjust", "Light"]);
    // The Crop tool waits while a panel is open.
    r.h.key_press(egui::Key::C);
    r.h.run_steps(3);
    found.extend(problems("status line (Crop, panel open)", &bar(r)));
    r.h.get_by_label_contains(tr("Apply")).click();
    r.h.run_steps(4);
    found.extend(problems("status line (applied)", &bar(r)));
    found
}

/// The dialogs and windows: New, Save As, Export, Batch, Resize, Canvas
/// size, text, macros, confirmations, Welcome, Help, About, Feedback,
/// Settings (step 2, part 4).
fn dialogs(r: &mut Run) -> Vec<String> {
    let mut found = Vec::new();
    // Whatever the screens before left open (the palette).
    close_all(r);
    // The Text dialog.
    r.h.key_press(egui::Key::T);
    r.h.run_steps(2);
    let at = canvas_rect(r).min + egui::vec2(40.0, 40.0);
    let base = seen(r);
    drag(r, at, at);
    let text = new_since(&base, seen(r));
    if !seen(r)
        .iter()
        .any(|(_, t, _)| *t == i18n::pseudo("Make a text-shaped selection instead"))
    {
        found.push("the Text dialog did not open".into());
    }
    found.extend(problems("dialog Text", &text));
    close_all(r);
    // Select › Modify and Save selection need a selection: a rectangle.
    r.h.key_press(egui::Key::M);
    r.h.run_steps(2);
    let canvas = canvas_rect(r);
    drag(
        r,
        canvas.min + egui::vec2(20.0, 20.0),
        canvas.min + egui::vec2(80.0, 60.0),
    );
    // Opened from the menus; Escape closes each.
    let paths: &[&[&str]] = &[
        &["Select", "Modify", "Expand"],
        &["Select", "Saved selections", "Save selection…"],
        &["File", "New", "New…"],
        &["File", "Export…"],
        &["File", "Batch convert…"],
        &["Image", "Size…"],
        &["Image", "Canvas size"],
        &["Select", "Color Range…"],
        &["Select", "Gradient…"],
        &["File", "New", "New collage…"],
        &["View", "Show", "Add guide…"],
        &["Help", "Keyboard shortcuts…"],
        &["Help", "Release notes…"],
        &["Help", "About Pixtorium…"],
    ];
    for path in paths {
        let before = seen(r);
        click_leaf(r, path);
        let now = new_since(&before, seen(r));
        if now.is_empty() {
            found.push(format!("{path:?} opened nothing"));
        }
        // The panel-hosted operations and the scrolling windows are checked
        // for words, not places (the panels have their own check).
        let words_only = matches!(
            path[1],
            "New…" | "Size…" | "Canvas size" | "Keyboard shortcuts…" | "Release notes…"
        );
        let now: Seen = if words_only {
            now.into_iter().map(|(i, t, _)| (i, t, None)).collect()
        } else {
            now
        };
        found.extend(problems(&format!("dialog {}", path.join(" › ")), &now));
        close_all(r);
    }
    // Record a macro, then name it.
    let base = seen(r);
    click_leaf(r, &["Edit", "Macros", "Record a macro"]);
    let stop = i18n::tr_n(
        "Stop recording ({n} step)…",
        "Stop recording ({n} steps)…",
        0,
        &[],
    );
    click_leaf_text(r, &["Edit", "Macros"], &stop);
    found.extend(problems(
        "dialog Keep the macro",
        &new_since(&base, seen(r)),
    ));
    r.h.get_by_label(&i18n::pseudo("Cancel")).click();
    r.h.run_steps(3);
    // The recording goes on: cancel it.
    click_leaf(r, &["Edit", "Macros", "Cancel recording"]);
    // The welcome, page by page.
    let base = seen(r);
    click_leaf(r, &["Help", "Welcome and setup…"]);
    for page in 0..3 {
        // A page scrolls when the window is short (Skip and Next stay put):
        // what is below its fold is not off the window; past its side is.
        found.extend(problems(
            &format!("welcome page {page}"),
            &sideways(new_since(&base, seen(r))),
        ));
        if page < 2 {
            r.h.get_by_label(&i18n::pseudo("Next")).click();
            r.h.run_steps(3);
        }
    }
    close_all(r);
    // Close with unsaved changes.
    click_leaf(r, &["Layer", "New layer"]);
    let base = seen(r);
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
    r.h.run_steps(3);
    found.extend(problems("dialog Save changes", &new_since(&base, seen(r))));
    r.h.get_by_label(&i18n::pseudo("Cancel")).click();
    r.h.run_steps(3);
    // The generative window, with a picture model set up.
    let mut g = start(
        "[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n[PICTURES]\nKEY=pk\n",
        true,
    );
    for path in [
        &["Image", "Smart resize", "Generative expand…"][..],
        &["File", "New", "New from a description…"][..],
    ] {
        let base = seen(&g);
        click_leaf(&mut g, path);
        let now = new_since(&base, seen(&g));
        if now.is_empty() {
            found.push(format!("{path:?} opened nothing"));
        }
        found.extend(problems(&format!("dialog {}", path.join(" › ")), &now));
        close_all(&mut g);
    }
    found
}

fn canvas_rect(r: &Run) -> egui::Rect {
    r.h.query_by_label(&i18n::pseudo("Canvas"))
        .or_else(|| r.h.query_by_label("Canvas"))
        .expect("the canvas")
        .rect()
}

/// A drag on the picture from `a` to `b` (a click when they are the same).
fn drag(r: &mut Run, a: egui::Pos2, b: egui::Pos2) {
    r.h.hover_at(a);
    r.h.run_steps(1);
    r.h.drag_at(a);
    r.h.run_steps(1);
    if a != b {
        for k in 1..=6 {
            r.h.hover_at(a + (b - a) * (k as f32 / 6.0));
            r.h.run_steps(1);
        }
    }
    r.h.drop_at(b);
    r.h.run_steps(3);
}

/// Closes the dialog or panel that is open (one Escape; more would also
/// drop the selection).
fn close_all(r: &mut Run) {
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
}

/// Opens the menu path; the last item is clicked (the last match, since the
/// panels can carry the same words).
fn click_leaf(r: &mut Run, path: &[&str]) {
    let (last, menus) = path.split_last().expect("a path");
    click_leaf_text(r, menus, &i18n::pseudo(last));
}

fn click_leaf_text(r: &mut Run, menus: &[&str], leaf: &str) {
    for (i, name) in menus.iter().enumerate() {
        let label = i18n::pseudo(name);
        if i == 0 {
            r.h.get_by_label_contains(&label).click();
        } else {
            let want = format!("{label} ⏵");
            r.h.get_by_label(&want).hover();
            r.h.run_steps(3);
            // A submenu that did not open on the pointer opens on a click.
            let opened = r.h.query_all_by_label_contains(leaf).next().is_some();
            if !opened {
                r.h.get_by_label(&want).click();
            }
        }
        r.h.run_steps(3);
    }
    r.h.query_all_by_label_contains(leaf)
        .last()
        .unwrap_or_else(|| {
            let all: Vec<String> = seen(r).into_iter().map(|(_, t, _)| t).collect();
            panic!("no menu item {leaf}; on screen: {all:?}")
        })
        .click();
    r.h.run_steps(3);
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
    // The pseudo language exists in debug builds only (i18n.rs).
    if !cfg!(debug_assertions) {
        return;
    }
    let _turn = one_at_a_time();
    let mut r = start("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n", true);
    assert_eq!(i18n::current(), Lang::Pseudo, "the setting is read");
    // While working on one part: L10N_ONLY=panels (or status, dialogs)
    // runs only it and skips the check for lines no longer needed.
    let only = std::env::var("L10N_ONLY").ok();
    let part = |name: &str| only.as_deref().is_none_or(|o| o == name);
    let mut found = Vec::new();
    if part("menus") {
        found.extend(menus_and_tools(&mut r));
    }
    if part("panels") {
        found.extend(panels(&mut r));
    }
    if part("status") {
        found.extend(status_line(&mut r));
    }
    if part("dialogs") {
        found.extend(dialogs(&mut r));
    }
    let stale = if only.is_some() {
        // Not every screen was visited: say what this part left unused.
        for l in stale_gaps() {
            eprintln!("UNUSED GAP: {l}");
        }
        Vec::new()
    } else {
        stale_gaps()
    };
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
    // The pseudo language exists in debug builds only (i18n.rs).
    if !cfg!(debug_assertions) {
        return;
    }
    let _turn = one_at_a_time();
    let mut r = start("[ONBOARDING]\nDONE=1\n", true);
    assert_eq!(i18n::current(), Lang::En);
    r.h.get_by_label("View").click();
    r.h.run_steps(2);
    r.h.get_by_label("Appearance ⏵").hover();
    r.h.run_steps(3);
    r.h.get_by_label(&format!("{} Language ⏵", egui_phosphor::regular::GLOBE))
        .hover();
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
    r.h.get_by_label(&format!("{} ⏵", i18n::pseudo("Appearance")))
        .hover();
    r.h.run_steps(3);
    r.h.get_by_label(&format!(
        "{} {} ⏵",
        egui_phosphor::regular::GLOBE,
        i18n::pseudo("Language")
    ))
    .hover();
    r.h.run_steps(3);
    r.h.get_by_label_contains("English").click();
    r.h.run_steps(3);
    assert_eq!(i18n::current(), Lang::En);
    r.h.get_by_label("View");
    let ini = std::fs::read_to_string(r._dir.path().join("pixtorium.ini")).unwrap_or_default();
    assert!(ini.contains("LANGUAGE=en"), "{ini}");
}

/// LC-5: the first-run welcome has the language drop-down, each language in
/// its own name; a choice changes the welcome at once and is kept.
#[test]
fn the_welcome_lets_you_choose_the_language() {
    let _turn = one_at_a_time();
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = dir.path().join("pixtorium.ini");
    std::fs::write(&settings, "").expect("settings");
    // SAFETY: one test at a time (ONE); the app reads these as it starts.
    unsafe {
        std::env::set_var("PIXTORIUM_SETTINGS", &settings);
        std::env::set_var("PIXTORIUM_LANG", "en");
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(W, H))
        .build_eframe(|cc| App::new(cc, vec![], false).welcome_if_new());
    h.run_steps(4);
    h.get_by_label("Welcome to Pixtorium");
    h.get_by_role(egui::accesskit::Role::ComboBox).click();
    h.run_steps(3);
    h.get_by_label_contains("Deutsch (beta)");
    h.get_by_label_contains("日本語 (beta)");
    h.get_by_label_contains("Español (beta)").click();
    h.run_steps(4);
    assert_eq!(i18n::current(), Lang::Es);
    assert!(h.query_by_label("Welcome to Pixtorium").is_none());
    h.get_by_label(tr("Welcome to Pixtorium"));
    let ini = std::fs::read_to_string(&settings).unwrap_or_default();
    assert!(ini.contains("LANGUAGE=es"), "{ini}");
    i18n::set(Lang::En);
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

/// LC-4, LC-2: the names Pixtorium gives are in the person's language when
/// a person's action makes them, and English when an agent does; History
/// keeps its step names in English (the panel shows them translated).
#[test]
fn default_names_follow_who_asked() {
    use pixtorium::engine::layers::{LayerCmd, Stack};
    let _turn = one_at_a_time();
    i18n::set(Lang::Pseudo);
    let img = Image::new(8, 8, [10, 20, 30]);
    // An agent (MCP) makes English names.
    let mut agent = Stack::new(img.clone());
    agent.apply_cmd(&LayerCmd::New, None).expect("new layer");
    let names: Vec<String> = agent.layers.iter().map(|l| l.name.clone()).collect();
    assert_eq!(names, ["Background", "Layer 1"]);
    // A person's action makes them in the interface's language.
    let mut person = i18n::as_person(|| Stack::new(img));
    i18n::as_person(|| person.apply_cmd(&LayerCmd::New, None)).expect("new layer");
    i18n::as_person(|| person.apply_cmd(&LayerCmd::Group, None)).expect("group");
    let names: Vec<String> = person.layers.iter().map(|l| l.name.clone()).collect();
    assert_eq!(names[0], i18n::pseudo("Background"));
    assert_eq!(names[1], i18n::pseudo("Layer {n}").replace("{n}", "1"));
    assert_eq!(names[2], i18n::pseudo("Group {n}").replace("{n}", "1"));
    // The step names stay English and are shown translated.
    assert_eq!(LayerCmd::New.label(), "New layer");
    assert_eq!(i18n::shown("New layer"), i18n::pseudo("New layer"));
    i18n::set(Lang::En);
}

/// LC-2, LC-1: what the engine says to a person is English text (agents
/// read it as it is), and the interface shows it in the person's language
/// from the template it was made from.
#[test]
fn what_the_engine_says_is_english_and_shown_translated() {
    let _turn = one_at_a_time();
    let template = "There isn't enough memory left in the browser for this (about {mb} MB more is needed). Close other images or layers you don't need, or use the desktop app for very large pictures.";
    let english = pixtorium::mem::check_with(0, 5_000_000_000, 1).unwrap_err();
    assert!(
        english.contains("about 5000 MB more is needed"),
        "{english}"
    );
    i18n::set(Lang::Pseudo);
    // The text itself does not change with the language.
    let again = pixtorium::mem::check_with(0, 5_000_000_000, 1).unwrap_err();
    assert_eq!(again, english);
    // The interface shows it in the language, with the numbers filled.
    let want = i18n::fill(&i18n::pseudo(template), &[("mb", &5000)]);
    assert_eq!(i18n::shown(&again), want);
    // A count picks its form; a text that was not made this way is
    // translated as it stands, else shown as it is.
    let one = i18n::en_n("{n} clipped layer", "{n} clipped layers", 1, &[]);
    let two = i18n::en_n("{n} clipped layer", "{n} clipped layers", 2, &[]);
    assert_eq!(
        (one.as_str(), two.as_str()),
        ("1 clipped layer", "2 clipped layers")
    );
    assert_eq!(
        i18n::shown(&two),
        i18n::tr_n("{n} clipped layer", "{n} clipped layers", 2, &[])
    );
    assert_eq!(i18n::shown("Not a message"), i18n::pseudo("Not a message"));
    i18n::set(Lang::En);
    assert_eq!(i18n::shown(&again), english);
}

/// LC-1, LC-2: the assistant's transcript lines, its "where it runs" line
/// and the hardware advice are shown in the interface's language; the
/// English forms (tests, agents) are unchanged.
#[test]
fn the_assistant_panel_texts_are_shown_translated() {
    use pixtorium::assistant::local::{hardware_advice, hardware_advice_shown};
    use pixtorium::assistant::{step_words, step_words_shown, where_it_runs, where_it_runs_shown};
    let _turn = one_at_a_time();
    i18n::set(Lang::Pseudo);
    let args = r#"{"shape":"all"}"#;
    assert_eq!(step_words("select", args), "Selecting everything");
    assert_eq!(
        step_words_shown("select", args),
        i18n::pseudo("Selecting everything")
    );
    assert_eq!(
        step_words_shown("apply", r#"{"operation":"invert"}"#),
        i18n::pseudo("Applying {title}").replace("{title}", &i18n::pseudo("Invert"))
    );
    assert_eq!(
        where_it_runs("auto", false),
        "Runs on this computer: your words and pictures stay here."
    );
    assert_eq!(
        where_it_runs_shown("auto", false),
        i18n::pseudo("Runs on this computer: your words and pictures stay here.")
    );
    // A count in the advice takes its plural form.
    let gb = 1024 * 1024 * 1024;
    let one = hardware_advice(Some(8 * gb), 1).expect("advice");
    assert!(one.contains("With 1 processor core,"), "{one}");
    let two = hardware_advice(Some(8 * gb), 2).expect("advice");
    assert!(two.contains("With 2 processor cores,"), "{two}");
    let shown = hardware_advice_shown(Some(8 * gb), 1).expect("advice");
    assert!(
        shown.contains(
            &i18n::pseudo("With {n} processor core, expect replies to take minutes.")
                .replace("{n}", "1")
        ),
        "{shown}"
    );
    i18n::set(Lang::En);
}

/// LC-12, LC-13: choosing Simplified Chinese, Japanese or Arabic in View ›
/// Language puts that language's font in place at once and the app keeps
/// drawing; choosing another language takes it away.
#[test]
fn choosing_a_language_that_needs_a_font_adds_the_font() {
    use pixtorium::fonts::{Script, applied};
    let _turn = one_at_a_time();
    let mut r = start("[ONBOARDING]\nDONE=1\n", true);
    assert_eq!(applied(&r.h.ctx), None, "English needs no extra font");
    for (name, lang, script) in [
        ("简体中文", Lang::ZhHans, Script::Sc),
        ("日本語", Lang::Ja, Script::Jp),
        (Lang::Ar.native_name(), Lang::Ar, Script::Ar),
        ("English", Lang::En, Script::Ar),
    ] {
        r.h.get_by_label(&named("View")).click();
        r.h.run_steps(2);
        r.h.get_by_label(&pixtorium::arabic::written_as(&format!(
            "{} ⏵",
            tr("Appearance")
        )))
        .hover();
        r.h.run_steps(3);
        r.h.get_by_label(&pixtorium::arabic::written_as(&format!(
            "{} {} ⏵",
            egui_phosphor::regular::GLOBE,
            tr("Language")
        )))
        .hover();
        r.h.run_steps(3);
        r.h.get_by_label_contains(name).click();
        r.h.run_steps(4);
        assert_eq!(i18n::current(), lang);
        if lang == Lang::En {
            assert_eq!(applied(&r.h.ctx), None, "English drops the extra font");
        } else {
            assert_eq!(applied(&r.h.ctx), Some(script), "{name}");
            // The window still draws and answers.
            r.h.get_by_label(&named("View"));
        }
    }
}

/// LC-20: in the Arabic interface the accessibility tree names the
/// controls in Arabic letters, not the private-use codes they are drawn
/// with: the File menu is found by its Arabic name and opens.
#[test]
fn the_arabic_interface_names_its_controls_in_arabic() {
    let _turn = one_at_a_time();
    let mut r = start("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=ar\n", true);
    let shaped = seen(&r)
        .into_iter()
        .filter(|(_, t, _)| pixtorium::arabic::is_shaped(t))
        .map(|(_, t, _)| t)
        .collect::<Vec<_>>();
    r.h.get_by_label("ملف").click();
    r.h.run_steps(3);
    let open = r.h.query_all_by_label_contains("فتح").next().is_some();
    i18n::set(Lang::En);
    assert!(shaped.is_empty(), "drawing codes in the tree: {shaped:?}");
    assert!(open, "the File menu opened by its Arabic name");
}

/// LC-13: in Arabic, text with no translation yet stays English and is
/// left alone by the shaper (the shaping itself: `arabic` unit tests).
#[test]
fn untranslated_text_stays_english_in_arabic() {
    use pixtorium::i18n::{tr_args, tr_n};
    let _turn = one_at_a_time();
    i18n::set(Lang::Ar);
    assert_eq!(
        tr("A sentence no language file has"),
        "A sentence no language file has",
        "untranslated text stays English"
    );
    assert_eq!(
        tr_args("Applied {name}", &[("name", &"Blur")]),
        "Applied Blur"
    );
    assert_eq!(
        tr_n("{n} unknown thing", "{n} unknown things", 2, &[]),
        "2 unknown things"
    );
    i18n::set(Lang::En);
}

/// Runs the command a palette query finds first (an English query finds it
/// in any language).
fn palette(r: &mut Run, query: &str) {
    r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    r.h.run_steps(2);
    r.h.event(egui::Event::Text(query.to_string()));
    r.h.run_steps(2);
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(4);
}

/// The window's rows that are not in the dock: the menu bar and the status
/// line (and the prompt bar above it), as words with their places.
fn bar_rows(r: &Run) -> (Seen, Seen) {
    let (_, h) = window();
    let all = seen(r);
    let top = all
        .iter()
        .filter(|(_, _, b)| b.is_some_and(|b| b.y1 < 30.0))
        .cloned()
        .collect();
    let bottom = all
        .into_iter()
        .filter(|(_, _, b)| b.is_some_and(|b| b.y0 > h - 30.0))
        .collect();
    (top, bottom)
}

/// LC-9, at one window width: with every string about 40% longer, the menu
/// bar and the status line keep their words apart and inside the window,
/// and the dock (its tabs, an open operation with its footer buttons, the
/// Layers, Gallery, History and Assistant panels) and the dialogs keep
/// everything inside it.
fn sweep(w: f32, h: f32) -> Vec<String> {
    let mut found = Vec::new();
    let mut r = start_sized(
        "[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n",
        true,
        w,
        h,
    );
    let at = |name: &str| format!("{name} at {w} points");
    let (top, bottom) = bar_rows(&r);
    found.extend(runs_off(&at("menu bar"), &top));
    found.extend(overlapping(&at("menu bar"), &top));
    found.extend(runs_off(&at("status line"), &bottom));
    found.extend(overlapping(&at("status line"), &bottom));
    // The prompt bar's buttons (the bar is made for the longest of them).
    for word in ["Ask", "Guide me"] {
        for b in r.h.query_all_by_label_contains(&i18n::pseudo(word)) {
            if let Some(rect) = b.accesskit_node().bounding_box()
                && rect.x1 > w as f64
            {
                found.push(format!(
                    "the prompt bar's {word} runs off the window at {w} points"
                ));
            }
        }
    }
    // Operations: sliders, choices, a histogram editor, and a table.
    for (query, title) in [
        ("light", "Light"),
        ("gaussian blur", "Gaussian"),
        ("curves", "Curves"),
        ("levels", "Levels"),
        ("selective color", "Selective color"),
        ("color lookup", "Color lookup"),
    ] {
        palette(&mut r, query);
        let name = at(&format!("operation {title}"));
        found.extend(runs_off(&name, &panel_nodes(&r)));
        // Apply is in reach.
        match r.h.query_by_label_contains(&i18n::pseudo("Apply")) {
            Some(b) => {
                let rect = b
                    .accesskit_node()
                    .bounding_box()
                    .expect("Apply has a place");
                if rect.x1 > w as f64 {
                    found.push(format!("{name}: Apply runs off the window"));
                }
            }
            None => found.push(format!("{name}: no Apply button")),
        }
        r.h.key_press(egui::Key::Escape);
        r.h.run_steps(3);
    }
    for tab in ["Gallery", "Layers", "History", "Assistant"] {
        press(&mut r, tab);
        r.h.run_steps(3);
        found.extend(runs_off(&at(&format!("{tab} panel")), &panel_nodes(&r)));
    }
    // Layers with a locked layer, and an adjustment layer being edited.
    press(&mut r, "Layers");
    press(&mut r, "Lock all");
    found.extend(runs_off(&at("a locked layer"), &panel_nodes(&r)));
    press(&mut r, "Lock all");
    press(&mut r, "Adjustment");
    press(&mut r, "Light");
    found.extend(runs_off(&at("an adjustment layer open"), &panel_nodes(&r)));
    press(&mut r, "Apply");
    // The Assistant's settings.
    press(&mut r, "Assistant");
    press(&mut r, "Model settings");
    found.extend(runs_off(&at("the model settings"), &panel_nodes(&r)));
    // Dialogs and windows.
    for (query, what) in [
        ("new", "New"),
        ("export", "Export"),
        ("image size", "Size"),
        ("canvas size", "Canvas size"),
        ("batch", "Batch"),
        ("keyboard shortcuts", "Shortcuts"),
        ("about", "About"),
        ("welcome", "Welcome"),
    ] {
        let before = seen(&r);
        palette(&mut r, query);
        let now = new_since(&before, seen(&r));
        if now.is_empty() {
            found.push(at(&format!("{what} opened nothing")));
        }
        // The search itself must have found something to open.
        if now
            .iter()
            .any(|(_, t, _)| *t == i18n::pseudo("Nothing matches."))
        {
            found.push(at(&format!("the search for {query:?} matched nothing")));
        }
        let now = now
            .into_iter()
            .map(|(i, t, b)| {
                // The dock holds some of them: sideways only.
                let b = b.map(|b| egui::accesskit::Rect {
                    y0: b.y0.max(0.0),
                    y1: b.y1.min(h as f64),
                    ..b
                });
                // The shortcuts window scrolls (UX-288): words, not places.
                let b = if what == "Shortcuts" { None } else { b };
                (i, t, b)
            })
            .collect();
        found.extend(runs_off(&at(&format!("dialog {what}")), &now));
        close_all(&mut r);
    }
    found
}

/// LC-9: the main screens in the pseudo-language at several window widths
/// (a phone's, a narrow window's, the usual, and wide ones): no text runs
/// off the window or into its neighbor, Apply stays in reach, and the
/// menu bar folds into one menu before its names no longer fit.
/// UX-265: the real languages, not only the pseudo-language: in each of
/// them the main screen (the menu bar, the status line, the dock, the prompt
/// bar's buttons) stays inside the window at common widths. German, French,
/// Russian and the other Latin or Cyrillic languages are the longest.
#[test]
fn the_real_languages_fit_the_main_screen() {
    let _turn = one_at_a_time();
    let mut found = Vec::new();
    for tag in ["es", "fr", "de", "it", "ru", "zh-Hans", "ja", "ar"] {
        for (w, h) in [(900.0, 800.0), (1058.0, 800.0), (1400.0, 900.0)] {
            let r = start_sized(
                &format!("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE={tag}\n"),
                true,
                w,
                h,
            );
            let at = |name: &str| format!("{name} in {tag} at {w} points");
            let (top, bottom) = bar_rows(&r);
            found.extend(runs_off(&at("menu bar"), &top));
            found.extend(overlapping(&at("menu bar"), &top));
            found.extend(runs_off(&at("status line"), &bottom));
            found.extend(overlapping(&at("status line"), &bottom));
            found.extend(runs_off(&at("the dock"), &panel_nodes(&r)));
            for word in ["Ask", "Guide me"] {
                for b in r.h.query_all_by_label_contains(&named(word)) {
                    if let Some(rect) = b.accesskit_node().bounding_box()
                        && rect.x1 > w as f64
                    {
                        found.push(at(&format!("the prompt bar's {word} runs off the window")));
                    }
                }
            }
        }
    }
    i18n::set(Lang::En);
    assert!(
        found.is_empty(),
        "{} problems:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// LC-15: in every language, each tool's options strip keeps its words
/// apart (the strip scrolls when it is too long, but never overlaps).
#[test]
fn the_tool_strips_keep_their_words_apart_in_every_language() {
    let _turn = one_at_a_time();
    let mut found = Vec::new();
    let mut words = 0;
    for tag in ["es", "fr", "de", "it", "ru", "zh-Hans", "ja", "ar"] {
        let mut r = start_sized(
            &format!("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE={tag}\n"),
            true,
            1058.0,
            800.0,
        );
        for key in [
            egui::Key::M,
            egui::Key::W,
            egui::Key::B,
            egui::Key::I,
            egui::Key::C,
            egui::Key::J,
            egui::Key::U,
            egui::Key::G,
        ] {
            r.h.key_press(key);
            r.h.run_steps(3);
            let strip: Seen = seen(&r)
                .into_iter()
                .filter(|(_, _, b)| b.is_some_and(|b| b.y0 > 22.0 && b.y1 < 66.0 && b.x0 > 56.0))
                .collect();
            words += strip.len();
            found.extend(overlapping(&format!("the {key:?} strip in {tag}"), &strip));
        }
    }
    i18n::set(Lang::En);
    assert!(
        words > 200,
        "only {words} words met: the test looked at nothing"
    );
    assert!(
        found.is_empty(),
        "{} problems:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// LC-15: in every language, with a hosted provider and no key, the
/// Assistant tab's introduction keeps clear of its two buttons.
#[test]
fn the_assistant_intro_keeps_clear_of_its_buttons_in_every_language() {
    let _turn = one_at_a_time();
    let mut found = Vec::new();
    let mut words = 0;
    for tag in ["en", "es", "fr", "de", "it", "ru", "zh-Hans", "ja", "ar"] {
        let mut r = start_sized(
            &format!("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE={tag}\n"),
            true,
            1058.0,
            800.0,
        );
        r.h.state_mut().set_provider_for_test("anthropic");
        r.h.state_mut().show_dock_tab_for_test(4);
        r.h.run_steps(4);
        let head: Seen = seen(&r)
            .into_iter()
            .filter(|(_, _, b)| b.is_some_and(|b| b.x0 > 700.0 && b.y0 > 70.0 && b.y1 < 220.0))
            .collect();
        words += head.len();
        found.extend(overlapping(&format!("the Assistant tab in {tag}"), &head));
    }
    i18n::set(Lang::En);
    assert!(
        words > 20,
        "only {words} words met: the test looked at nothing"
    );
    assert!(
        found.is_empty(),
        "{} problems:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// LC-15: in every language, the dock's tabs and some open operations keep
/// their words apart.
#[test]
fn the_dock_keeps_its_words_apart_in_every_language() {
    let _turn = one_at_a_time();
    let mut found = Vec::new();
    let mut words = 0;
    for tag in ["en", "es", "fr", "de", "it", "ru", "zh-Hans", "ja", "ar"] {
        let mut r = start_sized(
            &format!("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE={tag}\n"),
            true,
            1058.0,
            800.0,
        );
        let dock = |r: &Run| -> Seen {
            seen(r)
                .into_iter()
                .filter(|(_, _, b)| b.is_some_and(|b| b.x0 > 700.0 && b.y0 > 60.0 && b.y1 < 760.0))
                .collect()
        };
        for tab in [1, 2, 3, 4] {
            r.h.state_mut().show_dock_tab_for_test(tab);
            r.h.run_steps(4);
            let here = dock(&r);
            words += here.len();
            found.extend(overlapping(&format!("dock tab {tab} in {tag}"), &here));
        }
        for op in [
            "gaussian_blur",
            "levels",
            "rippled_glass",
            "frost",
            "selective_color",
            "resize",
        ] {
            r.h.state_mut().open_operation_for_test(op);
            r.h.run_steps(4);
            let here = dock(&r);
            words += here.len();
            found.extend(overlapping(&format!("{op} in {tag}"), &here));
            if let Some(c) = r.h.query_by_label(&named("Cancel")) {
                c.click();
                r.h.run_steps(2);
            }
        }
    }
    i18n::set(Lang::En);
    assert!(
        words > 300,
        "only {words} words met: the test looked at nothing"
    );
    assert!(
        found.is_empty(),
        "{} problems:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// UX-288: in a narrow window with long words, the shortcuts window stays on
/// the screen: its close button is in reach.
#[test]
fn the_shortcuts_window_keeps_its_close_button_on_screen() {
    // The pseudo language exists in debug builds only (i18n.rs).
    if !cfg!(debug_assertions) {
        return;
    }
    let _turn = one_at_a_time();
    for w in [390.0, 640.0, 900.0] {
        let mut r = start_sized(
            "[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n",
            true,
            w,
            800.0,
        );
        palette(&mut r, "keyboard shortcuts");
        let close =
            r.h.query_all_by_label(&i18n::pseudo("Close"))
                .filter_map(|n| n.accesskit_node().bounding_box())
                .find(|b| b.y0 > 50.0 && b.x0 > 20.0)
                .unwrap_or_else(|| panic!("the close button at {w} points"));
        assert!(
            close.x0 >= 0.0 && close.x1 <= w as f64,
            "at {w} points the close button is at {close:?}"
        );
    }
    i18n::set(Lang::En);
}

/// UX-293: in every language, the command search finds each operation by
/// its title as the language writes it (not Arabic: the titles the program
/// holds are shaped for display, which nobody types).
#[test]
fn the_search_finds_every_operation_by_its_translated_title() {
    let _turn = one_at_a_time();
    // Found through their parents (see UX-290).
    const BY_THEIR_PARENT: [&str; 2] = ["gradient_line", "pure_deform"];
    let mut found = Vec::new();
    let mut tried = 0;
    for tag in ["es", "fr", "de", "it", "ru", "zh-Hans", "ja"] {
        let mut r = start_sized(
            &format!("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE={tag}\n"),
            true,
            1400.0,
            900.0,
        );
        for op in pixtorium::engine::catalog::all() {
            if BY_THEIR_PARENT.contains(&op.name) {
                continue;
            }
            let title = i18n::tr_ctx("operation", op.title).to_lowercase();
            tried += 1;
            r.h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
            r.h.run_steps(2);
            r.h.event(egui::Event::Text(title.clone()));
            r.h.run_steps(2);
            if r.h.query_by_label(&named("Nothing matches.")).is_some() {
                found.push(format!("{tag}: {} ({title:?})", op.name));
            }
            r.h.key_press(egui::Key::Escape);
            r.h.run_steps(2);
        }
    }
    i18n::set(Lang::En);
    assert!(tried > 800, "only {tried} searches");
    assert!(
        found.is_empty(),
        "{} not found:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// The About box is as tall as its text, with no scroll bar, in every
/// language in a window of ordinary height.
#[test]
fn the_about_box_needs_no_scroll_bar() {
    let _turn = one_at_a_time();
    let mut found = Vec::new();
    for tag in ["en", "es", "fr", "de", "it", "ru", "zh-Hans", "ja", "ar"] {
        let (w, h) = (1058.0_f32, 420.0_f32);
        let mut r = start_sized(
            &format!("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE={tag}\n"),
            true,
            w,
            h,
        );
        r.h.get_by_label_contains(&named("Help")).click();
        r.h.run_steps(3);
        r.h.get_by_label_contains(&named("About Pixtorium…"))
            .click();
        r.h.run_steps(4);
        let top =
            r.h.get_by_label("Pixtorium")
                .accesskit_node()
                .bounding_box();
        let ok =
            r.h.get_by_label(&named("OK"))
                .accesskit_node()
                .bounding_box();
        if let (Some(a), Some(b)) = (top, ok) {
            // Everything between the frame's margins: no scrolling.
            if b.y1 - a.y0 > (h - 48.0 - 16.0) as f64 {
                found.push(format!(
                    "{tag}: the About box is {} points tall",
                    b.y1 - a.y0
                ));
            }
        }
    }
    i18n::set(Lang::En);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Where the window is too short for the text, the text scrolls but OK stays
/// in view, below it: nobody scrolls to reach the button.
#[test]
fn the_about_boxs_ok_is_always_in_reach() {
    let _turn = one_at_a_time();
    let mut found = Vec::new();
    for tag in ["en", "de", "ru", "ja", "ar"] {
        for (w, h) in [(1058.0_f32, 300.0_f32), (700.0, 240.0), (420.0, 360.0)] {
            let mut r = start_sized(
                &format!("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE={tag}\n"),
                true,
                w,
                h,
            );
            // The menus fold in a narrow window: open it directly.
            r.h.state_mut().open_about_for_test();
            r.h.run_steps(4);
            let ok_name = named("OK");
            let Some(ok) = r.h.query_by_label(&ok_name) else {
                found.push(format!("{tag} at {w} x {h}: no OK button"));
                continue;
            };
            let b = ok.accesskit_node().bounding_box().unwrap();
            if b.y0 < 0.0 || b.y1 > h as f64 || b.x0 < 0.0 || b.x1 > w as f64 {
                found.push(format!("{tag} at {w} x {h}: OK is at {b:?}"));
            }
        }
    }
    i18n::set(Lang::En);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn long_text_fits_the_window_at_every_width() {
    // The pseudo language exists in debug builds only (i18n.rs).
    if !cfg!(debug_assertions) {
        return;
    }
    let _turn = one_at_a_time();
    let mut found = Vec::new();
    for (w, h) in [
        (640.0, 900.0),
        (760.0, 800.0),
        (900.0, 800.0),
        (1058.0, 800.0),
        (1400.0, 900.0),
        (1920.0, 1080.0),
    ] {
        found.extend(sweep(w, h));
    }
    assert!(
        found.is_empty(),
        "{} problems:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// LC-1, AS-6: the line the editor adds under an assistant's answer (what
/// was done, that nothing was, a selection left, a failed last step) is in
/// the interface's language, its steps as History shows them.
#[test]
fn the_assistant_record_lines_are_in_the_interface_language() {
    use pixtorium::assistant::policy::{Event, Policy};
    let _turn = one_at_a_time();
    let line = |steps: &[&str], fail: bool| {
        let mut p = Policy::default();
        if !steps.is_empty() {
            p.step(Event::Adjust(steps.iter().map(|s| s.to_string()).collect()));
        }
        if fail {
            p.step(Event::Fail);
        }
        p.record_line()
    };
    i18n::set(Lang::En);
    assert_eq!(line(&[], false), "Nothing was changed.");
    assert_eq!(line(&["Invert"], false), "Done: Invert.");
    for lang in Lang::ALL {
        if lang == Lang::En || lang == Lang::Pseudo {
            continue;
        }
        i18n::set(lang);
        let tag = lang.tag();
        let none = line(&[], false);
        let done = line(&["Invert"], false);
        let selected = line(&["Select subject"], false);
        let failed = line(&["Invert"], true);
        i18n::set(Lang::En);
        for (what, text) in [
            ("nothing", &none),
            ("done", &done),
            ("selected", &selected),
            ("failed", &failed),
        ] {
            for english in [
                "Nothing was changed",
                "Done:",
                "selection is still active",
                "last step",
            ] {
                assert!(!text.contains(english), "{tag} {what}: {text}");
            }
        }
        assert_ne!(none, "Nothing was changed.", "{tag}");
        assert!(selected.lines().count() == 2, "{tag}: {selected}");
        assert!(failed.lines().count() == 2, "{tag}: {failed}");
    }
    i18n::set(Lang::En);
}

/// LC-4: the first layer of a picture opened at start-up is named in the
/// interface's language ("Background"), as one opened later is.
#[test]
fn the_first_layer_of_an_opened_picture_is_named_in_the_interface_language() {
    // The pseudo language exists in debug builds only (i18n.rs).
    if !cfg!(debug_assertions) {
        return;
    }
    let _turn = one_at_a_time();
    let mut r = start("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n", true);
    press(&mut r, "Layers");
    let names: Vec<String> = seen(&r).into_iter().map(|(_, t, _)| t).collect();
    let want = i18n::pseudo("Background");
    assert!(names.iter().any(|t| t.contains(&want)), "{names:?}");
    assert!(!names.iter().any(|t| t == "Background"), "{names:?}");
    // The same for the sample photo, opened from the welcome.
    let mut r = start("[ONBOARDING]\nDONE=1\n[VIEW]\nLANGUAGE=pseudo\n", false);
    press(&mut r, "Try a sample");
    r.h.run_steps(10);
    press(&mut r, "Layers");
    let names: Vec<String> = seen(&r).into_iter().map(|(_, t, _)| t).collect();
    assert!(names.iter().any(|t| t.contains(&want)), "{names:?}");
    assert!(!names.iter().any(|t| t == "Background"), "{names:?}");
    i18n::set(Lang::En);
}

/// LC-1, LC-2: a filter that does not suit the picture says so in the
/// interface's language to a person (the engine's text, English for
/// agents, is shown translated).
#[test]
fn a_filter_that_does_not_suit_the_picture_is_explained_in_the_language() {
    use pixtorium::engine::catalog;
    let _turn = one_at_a_time();
    let flat = Image::new(64, 64, [120, 130, 140]);
    let op = catalog::find("jpeg_artifacts").expect("the filter");
    let err = catalog::run(
        op,
        &serde_json::Map::new(),
        &flat,
        None,
        &catalog::Images::new(),
    )
    .expect_err("a picture with no block grid");
    assert!(err.contains("no JPEG block grid"), "{err}");
    i18n::set(Lang::Pseudo);
    assert_eq!(i18n::shown(&err), i18n::pseudo(&err), "{err}");
    i18n::set(Lang::En);
}

/// LC-1, LC-2: errors the engine words in English for agents are shown to a
/// person in the interface's language (the three that were plain strings: an
/// area too small, a file name missing, the assistant's step limit).
#[test]
fn engine_errors_that_were_plain_text_are_shown_translated() {
    use pixtorium::engine::catalog;
    let _turn = one_at_a_time();
    let tiny = Image::new(20, 20, [100, 110, 120]);
    let op = catalog::find("reel_scratches").expect("the filter");
    let err = catalog::run(
        op,
        &serde_json::Map::new(),
        &tiny,
        None,
        &catalog::Images::new(),
    )
    .expect_err("an area too small");
    assert!(err.contains("at least 64 pixels"), "{err}");
    i18n::set(Lang::Pseudo);
    let shown = i18n::shown(&err);
    i18n::set(Lang::En);
    assert_ne!(shown, err, "{err}");
    assert!(!shown.contains("needs an area"), "{shown}");
    assert!(shown.contains("64"), "{shown}");
}
