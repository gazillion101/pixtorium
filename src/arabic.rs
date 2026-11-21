//! Arabic text for a toolkit that draws neither joined letters nor right to
//! left (docs/requirements/localization.md, LC-13, LC-14).
//!
//! [`shape`] turns a line in logical order into what to draw left to right:
//! each letter in its joined form (initial, medial, final or isolated, with
//! the lam-alef ligatures), taken from the Arabic Presentation Forms blocks
//! that the bundled font (assets/fonts/noto-ar.ttf) has; then the line is
//! put in visual order by the Unicode bidirectional rules (a compact
//! version of them, for a right-to-left paragraph): Latin words and numbers
//! keep their own order inside the Arabic sentence, brackets are mirrored.
//! Vowel marks are left out: the toolkit cannot place them.

/// How a letter joins its neighbours.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Join {
    /// Joins on both sides (four forms).
    Dual,
    /// Joins to the letter before it only (two forms).
    Right,
}

/// A letter and its forms: isolated, final, initial, medial (0: none).
struct Letter {
    ch: char,
    join: Join,
    forms: [u32; 4],
}

const fn dual(ch: u32, base: u32) -> Letter {
    Letter {
        ch: char::from_u32(ch).unwrap(),
        join: Join::Dual,
        forms: [base, base + 1, base + 2, base + 3],
    }
}

const fn right(ch: u32, base: u32) -> Letter {
    Letter {
        ch: char::from_u32(ch).unwrap(),
        join: Join::Right,
        forms: [base, base + 1, 0, 0],
    }
}

/// The Arabic letters (Presentation Forms-B), plus the few Persian and
/// Urdu ones (Presentation Forms-A) the language files may use.
static LETTERS: &[Letter] = &[
    Letter {
        ch: '\u{621}',
        join: Join::Right,
        forms: [0xFE80, 0, 0, 0],
    },
    right(0x622, 0xFE81),
    right(0x623, 0xFE83),
    right(0x624, 0xFE85),
    right(0x625, 0xFE87),
    dual(0x626, 0xFE89),
    right(0x627, 0xFE8D),
    dual(0x628, 0xFE8F),
    right(0x629, 0xFE93),
    dual(0x62A, 0xFE95),
    dual(0x62B, 0xFE99),
    dual(0x62C, 0xFE9D),
    dual(0x62D, 0xFEA1),
    dual(0x62E, 0xFEA5),
    right(0x62F, 0xFEA9),
    right(0x630, 0xFEAB),
    right(0x631, 0xFEAD),
    right(0x632, 0xFEAF),
    dual(0x633, 0xFEB1),
    dual(0x634, 0xFEB5),
    dual(0x635, 0xFEB9),
    dual(0x636, 0xFEBD),
    dual(0x637, 0xFEC1),
    dual(0x638, 0xFEC5),
    dual(0x639, 0xFEC9),
    dual(0x63A, 0xFECD),
    dual(0x641, 0xFED1),
    dual(0x642, 0xFED5),
    dual(0x643, 0xFED9),
    dual(0x644, 0xFEDD),
    dual(0x645, 0xFEE1),
    dual(0x646, 0xFEE5),
    dual(0x647, 0xFEE9),
    right(0x648, 0xFEED),
    right(0x649, 0xFEEF),
    dual(0x64A, 0xFEF1),
    // Persian and Urdu: pe, tcheh, jeh, gaf, keheh, farsi yeh.
    dual(0x67E, 0xFB56),
    dual(0x686, 0xFB7A),
    right(0x698, 0xFB8A),
    dual(0x6A9, 0xFB8E),
    dual(0x6AF, 0xFB92),
    dual(0x6CC, 0xFBFC),
];

/// Lam followed by an alef: the ligature's isolated and final forms.
static LAM_ALEF: &[(char, u32)] = &[
    ('\u{622}', 0xFEF5),
    ('\u{623}', 0xFEF7),
    ('\u{625}', 0xFEF9),
    ('\u{627}', 0xFEFB),
];

const LAM: char = '\u{644}';
const TATWEEL: char = '\u{640}';

fn letter(c: char) -> Option<&'static Letter> {
    LETTERS.iter().find(|l| l.ch == c)
}

/// Vowel marks and the dagger alef: not drawn.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{64B}'..='\u{65F}' | '\u{670}')
}

/// Whether a letter reaches toward the letter after it.
fn joins_next(c: char) -> bool {
    c == TATWEEL || letter(c).is_some_and(|l| l.join == Join::Dual)
}

/// Whether a letter reaches toward the letter before it.
fn joins_prev(c: char) -> bool {
    c == TATWEEL || letter(c).is_some_and(|l| l.forms[1] != 0)
}

/// Whether `s` has any Arabic letter (the only text that needs this).
/// #645: whether a line has a right-to-left letter (Arabic or Hebrew), so
/// it is put in visual order.
pub fn needs_reordering(s: &str) -> bool {
    s.chars().any(|c| class(c) == Class::R)
}

pub fn needs_shaping(s: &str) -> bool {
    s.chars().any(is_arabic)
}

fn is_arabic(c: char) -> bool {
    matches!(c, '\u{600}'..='\u{6FF}' | '\u{750}'..='\u{77F}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
}

/// The letters of one line in joined forms, still in logical order.
pub fn join_letters(s: &str) -> Vec<char> {
    let chars: Vec<char> = s.chars().filter(|c| !is_mark(*c)).collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let prev_joins = i > 0 && joins_next(chars[i - 1]);
        // A lam and an alef make one ligature.
        if c == LAM
            && let Some(&(_, iso)) = chars
                .get(i + 1)
                .and_then(|n| LAM_ALEF.iter().find(|(a, _)| a == n))
        {
            let form = if prev_joins { iso + 1 } else { iso };
            out.push(char::from_u32(form).unwrap_or(c));
            i += 2;
            continue;
        }
        if let Some(l) = letter(c) {
            let next_joins = chars.get(i + 1).is_some_and(|n| joins_prev(*n));
            let idx = match (l.join, prev_joins, next_joins) {
                (Join::Dual, true, true) => 3,
                (Join::Dual, true, false) => 1,
                (Join::Dual, false, true) => 2,
                (Join::Right, true, _) => 1,
                _ => 0,
            };
            let f = if l.forms[idx] != 0 {
                l.forms[idx]
            } else {
                l.forms[0]
            };
            out.push(char::from_u32(f).unwrap_or(c));
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    /// Right-to-left letter.
    R,
    /// Left-to-right letter.
    L,
    /// A digit.
    En,
    /// Separator between digits (`.` `,` `:` `/`), sign (`+` `-`).
    Sep,
    /// Sign that follows or precedes digits (`%` `$` `°` `#`).
    Term,
    /// Anything else: spaces, punctuation.
    Neutral,
}

fn class(c: char) -> Class {
    match c {
        '0'..='9' | '\u{660}'..='\u{669}' | '\u{6F0}'..='\u{6F9}' => Class::En,
        '.' | ',' | ':' | '/' | '+' | '-' | '\u{60C}' => Class::Sep,
        '%' | '$' | '#' | '°' | '\u{66A}' | '€' | '£' => Class::Term,
        c if is_arabic(c) || matches!(c, '\u{590}'..='\u{5FF}') => Class::R,
        c if c.is_alphabetic() => Class::L,
        _ => Class::Neutral,
    }
}

fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        c => c,
    }
}

/// A line of text in logical order, as the right-to-left paragraph it is,
/// in the order to draw it from left to right.
pub fn reorder(chars: &[char]) -> Vec<char> {
    reorder_in(chars, true)
}

/// UX-418: whether a line is a right-to-left paragraph: its first strong
/// letter is right to left (UAX #9's P2 and P3); a line with none is left
/// to right.
pub fn starts_right_to_left(s: &str) -> bool {
    s.chars()
        .find_map(|c| match class(c) {
            Class::R => Some(true),
            Class::L => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// UX-418: a text layer's line joined and in visual order, its direction
/// that of its first strong letter: "Hello مرحبا" reads left to right with
/// the Arabic run right to left inside it; "مرحبا Hello" is a right-to-left
/// line. (The interface's own texts are right-to-left paragraphs: `shape`.)
pub fn shape_paragraph(line: &str) -> String {
    if !needs_reordering(line) {
        return line.to_string();
    }
    let rtl = starts_right_to_left(line);
    reorder_in(&join_letters(line), rtl)
        .into_iter()
        .map(private)
        .collect()
}

/// [`reorder`] for a paragraph of either direction (`rtl`: right to left).
fn reorder_in(chars: &[char], rtl: bool) -> Vec<char> {
    let n = chars.len();
    let mut cls: Vec<Class> = chars.iter().map(|c| class(*c)).collect();
    // Digits with their separators and signs are one number.
    for i in 0..n {
        match cls[i] {
            Class::Sep
                if i > 0 && i + 1 < n && cls[i - 1] == Class::En && cls[i + 1] == Class::En =>
            {
                cls[i] = Class::En
            }
            _ => {}
        }
    }
    for i in 0..n {
        if cls[i] == Class::Term {
            let near = (i > 0 && cls[i - 1] == Class::En) || (i + 1 < n && cls[i + 1] == Class::En);
            if near {
                cls[i] = Class::En;
            }
        }
    }
    for c in cls.iter_mut() {
        if matches!(*c, Class::Sep | Class::Term) {
            *c = Class::Neutral;
        }
    }
    // A number that follows left-to-right letters is part of that run
    // ("http://127.0.0.1:8737/mcp", "Pixtorium 0.5.0"): UAX #9's W7, with
    // the paragraph itself right to left.
    let mut last = if rtl { Class::R } else { Class::L };
    for c in cls.iter_mut() {
        match *c {
            Class::L | Class::R => last = *c,
            Class::En if last == Class::L => *c = Class::L,
            _ => {}
        }
    }
    // Levels: right-to-left letters 1, left-to-right letters and numbers 2;
    // a run of neutrals takes the direction of its neighbors if they agree
    // (numbers count as right to left), else the paragraph's.
    // In a left-to-right paragraph: left-to-right letters 0, right-to-left
    // 1, numbers 2 (UAX #9's I1 and I2).
    let (base, ltr_level) = if rtl { (1u8, 2u8) } else { (0u8, 0u8) };
    let mut level = vec![base; n];
    for i in 0..n {
        level[i] = match cls[i] {
            Class::L => ltr_level,
            Class::En => 2,
            Class::R => 1,
            _ => base,
        };
    }
    let strong = |c: Class| matches!(c, Class::L | Class::R | Class::En);
    let dir = |c: Class| if c == Class::L { ltr_level } else { 1u8 };
    let mut i = 0;
    while i < n {
        if strong(cls[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && !strong(cls[i]) {
            i += 1;
        }
        let before = if start > 0 { dir(cls[start - 1]) } else { base };
        let after = if i < n { dir(cls[i]) } else { base };
        // Numbers act as right to left for the neutrals around them.
        let lv = if before == after { before } else { base };
        for l in &mut level[start..i] {
            *l = lv;
        }
    }
    // Reverse runs from the highest level down to the lowest odd one.
    let mut idx: Vec<usize> = (0..n).collect();
    let max = level.iter().copied().max().unwrap_or(1);
    for lv in (1..=max).rev() {
        let mut i = 0;
        while i < n {
            if level[idx[i]] >= lv {
                let s = i;
                while i < n && level[idx[i]] >= lv {
                    i += 1;
                }
                idx[s..i].reverse();
            } else {
                i += 1;
            }
        }
    }
    idx.into_iter()
        .map(|k| {
            if level[k] % 2 == 1 {
                mirror(chars[k])
            } else {
                chars[k]
            }
        })
        .collect()
}

/// The private-use code point the font draws a joined form at. The toolkit
/// shapes the text it draws itself: Arabic letters, even the Presentation
/// Forms, it takes for right-to-left text and turns round again, so the line
/// ordered here would come out scrambled. A code point of no script is drawn
/// as it is, in the order given, so each form has one of those in the font
/// (the last plane's private-use area; no icon font uses it).
pub fn private(c: char) -> char {
    let cp = c as u32;
    match cp {
        0xFB50..=0xFDFF => char::from_u32(0xF0000 + cp - 0xFB50).unwrap_or(c),
        0xFE70..=0xFEFF => char::from_u32(0xF0300 + cp - 0xFE70).unwrap_or(c),
        _ => c,
    }
}

/// A text ready to draw: each line (and what comes before a tab, where a
/// menu item's shortcut follows) joined and put in visual order.
/// Text with no Arabic letter in it is returned as it is.
pub fn shape(s: &str) -> String {
    if !needs_shaping(s) {
        return s.to_string();
    }
    // Words shaped already (a translated name put into a translated
    // template) are read back first, or the line's reordering would turn
    // them round again.
    let s = &logical_runs(s);
    let out = shape_lines(s);
    remember(&out, s);
    out
}

/// Each run of drawn codes (and the spaces between them) in `s`, back in
/// letters and in reading order; the rest is left as it is.
fn logical_runs(s: &str) -> String {
    if !is_shaped(s) {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let drawn = |c: char| is_shaped(c.encode_utf8(&mut [0; 4]));
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        if !drawn(chars[i]) {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // The run: drawn codes, with spaces inside it.
        let start = i;
        let mut end = i;
        while i < chars.len() && (drawn(chars[i]) || chars[i] == ' ') {
            if drawn(chars[i]) {
                end = i + 1;
            }
            i += 1;
        }
        i = end;
        for c in chars[start..end].iter().rev() {
            out.extend(letters_of(*c));
        }
    }
    out
}

/// LC-20: what each shaped text was written as, for the accessibility
/// tree (the drawn codes are no letters a screen reader knows).
fn written() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    static WRITTEN: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, String>>,
    > = std::sync::OnceLock::new();
    WRITTEN.get_or_init(Default::default)
}

fn remember(shaped: &str, text: &str) {
    // A template filled with words shaped already ("Other tools: …" with
    // the tools' names): those words are read back too.
    let text = written_as(text);
    let mut m = written().lock().unwrap_or_else(|e| e.into_inner());
    // Filled templates are new texts every time: keep the table bounded.
    if m.len() >= 20_000 {
        m.clear();
    }
    if !m.contains_key(shaped) {
        m.insert(shaped.to_string(), text);
    }
}

/// Whether `s` has a code point [`shape`] draws Arabic with.
pub fn is_shaped(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c as u32, 0xF0000..=0xF02AF | 0xF0300..=0xF038F))
}

/// LC-20: the text a shaped one was written as: the one [`shape`] was
/// given, or, for a text put together after shaping (a shaped word inside
/// other words), its letters decoded and put back in reading order.
pub fn written_as(shaped: &str) -> String {
    if !is_shaped(shaped) {
        return shaped.to_string();
    }
    if let Some(t) = written()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(shaped)
    {
        return t.clone();
    }
    // Arabic letters as they are written beside the codes: a text put
    // together from a shaped word; only the runs of codes are turned.
    if shaped
        .chars()
        .any(|c| matches!(c, '\u{600}'..='\u{6FF}' | '\u{750}'..='\u{77F}'))
    {
        return logical_runs(shaped);
    }
    shaped
        .split('\n')
        .map(|line| {
            let (text, tail) = match line.find('\t') {
                Some(t) => line.split_at(t),
                None => (line, ""),
            };
            let letters: Vec<char> = text.chars().flat_map(letters_of).collect();
            // The reordering puts a line back as it undoes it.
            let mut l: String = reorder(&letters).into_iter().collect();
            l.push_str(tail);
            l
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The letters a drawn code stands for (a lam-alef is two).
fn letters_of(c: char) -> Vec<char> {
    let cp = c as u32;
    let form = match cp {
        0xF0000..=0xF02AF => 0xFB50 + cp - 0xF0000,
        0xF0300..=0xF038F => 0xFE70 + cp - 0xF0300,
        _ => return vec![c],
    };
    if let Some((alef, _)) = LAM_ALEF
        .iter()
        .find(|(_, iso)| form == *iso || form == *iso + 1)
    {
        return vec![LAM, *alef];
    }
    match LETTERS.iter().find(|l| l.forms.contains(&form)) {
        Some(l) => vec![l.ch],
        None => vec![char::from_u32(form).unwrap_or(c)],
    }
}

/// LC-20: an egui plugin that gives the accessibility tree the Arabic as
/// written instead of the codes it is drawn with: a screen reader reads the
/// words, the GUI driver and the tests find a control by its name.
pub struct Readable;

impl eframe::egui::Plugin for Readable {
    fn debug_name(&self) -> &'static str {
        "arabic::Readable"
    }

    fn output_hook(&mut self, _ctx: &eframe::egui::Context, output: &mut eframe::egui::FullOutput) {
        let Some(update) = output.platform_output.accesskit_update.as_mut() else {
            return;
        };
        for (_, node) in update.nodes.iter_mut() {
            if let Some(t) = node.label().filter(|t| is_shaped(t)) {
                let t = written_as(t);
                node.set_label(t);
            }
            if let Some(t) = node.value().filter(|t| is_shaped(t)) {
                let t = written_as(t);
                node.set_value(t);
            }
            if let Some(t) = node.description().filter(|t| is_shaped(t)) {
                let t = written_as(t);
                node.set_description(t);
            }
        }
    }
}

fn shape_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (k, line) in s.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
        }
        let (text, tail) = match line.find('\t') {
            Some(t) => line.split_at(t),
            None => (line, ""),
        };
        out.extend(reorder(&join_letters(text)).into_iter().map(private));
        out.push_str(tail);
    }
    out
}

/// [`shape`] for a text that is shown again every frame: the result is
/// kept (the texts are the language file's, a fixed set).
pub fn shape_cached(s: &'static str) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    if !needs_shaping(s) {
        return s;
    }
    let mut m = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    m.entry(s)
        .or_insert_with(|| Box::leak(shape(s).into_boxed_str()))
}

/// Every character [`shape`] can put out for Arabic letters (for the test
/// that the font has them all).
pub fn emitted_chars() -> Vec<char> {
    let mut v: Vec<char> = Vec::new();
    for l in LETTERS {
        v.extend(
            l.forms
                .iter()
                .filter(|f| **f != 0)
                .filter_map(|f| char::from_u32(*f)),
        );
    }
    for (_, iso) in LAM_ALEF {
        v.extend(char::from_u32(*iso));
        v.extend(char::from_u32(*iso + 1));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// LC-20: a shaped text is read back as it was written; one put
    /// together after shaping is decoded letter by letter.
    #[test]
    fn a_shaped_text_reads_back_as_written() {
        for t in [
            "ملف",
            "مساعدة",
            "حفظ باسم…",
            "الطبقة 2 من 3",
            "افتح Pixtorium 0.7",
        ] {
            let s = shape(t);
            assert!(is_shaped(&s), "{t}");
            assert_eq!(written_as(&s), t);
        }
        // Not through the table: decoded.
        let shaped = shape("مساعدة");
        let fresh: String = shaped.chars().collect();
        written().lock().unwrap().clear();
        assert_eq!(written_as(&fresh), "مساعدة");
        assert_eq!(written_as("Help"), "Help");
        // A template filled with a shaped word, then shaped as a whole.
        let filled = format!("أدوات أخرى: {}", shape("الفرشاة"));
        assert_eq!(written_as(&shape(&filled)), "أدوات أخرى: الفرشاة");
        // ... and drawn as if the word had been given in letters (it came
        // out turned round: "More tools: {group}" in the toolbox).
        assert_eq!(shape(&filled), shape("أدوات أخرى: الفرشاة"));
        assert_eq!(written_as(&filled), "أدوات أخرى: الفرشاة");
    }

    /// What `shape` puts out for these presentation forms.
    fn s(chars: &[u32]) -> String {
        chars
            .iter()
            .map(|c| private(char::from_u32(*c).unwrap()))
            .collect()
    }

    /// LC-14: Latin words, addresses and numbers after them keep their
    /// order inside an Arabic line (UAX #9 W7).
    #[test]
    fn an_address_and_a_version_keep_their_order() {
        let line = |t: &str| -> String {
            reorder(&t.chars().collect::<Vec<_>>())
                .into_iter()
                .collect()
        };
        let a = line("نقطة الوصول: http://127.0.0.1:8737/mcp");
        assert!(a.contains("http://127.0.0.1:8737/mcp"), "{a}");
        let b = line("نسخة Pixtorium 0.5.0 جاهزة");
        assert!(b.contains("Pixtorium 0.5.0"), "{b}");
        let c = line("الأمر claude mcp add pixtorium http://127.0.0.1:8737/mcp");
        assert!(
            c.contains("claude mcp add pixtorium http://127.0.0.1:8737/mcp"),
            "{c}"
        );
        // A number after Arabic letters stays a number of its own, and its
        // order too.
        let d = line("الإصدار 0.5.0 جاهز");
        assert!(d.contains("0.5.0"), "{d}");
    }

    #[test]
    fn salam_has_the_lam_alef_ligature() {
        // سلام: seen (initial), the lam-alef ligature (final), meem
        // (isolated: an alef does not join what follows). Visual, left to
        // right: meem, ligature, seen.
        assert_eq!(shape("سلام"), s(&[0xFEE1, 0xFEFC, 0xFEB3]));
    }

    #[test]
    fn letters_join_into_initial_medial_and_final_forms() {
        // بنت: beh initial, noon medial, teh final; shown right to left.
        assert_eq!(shape("بنت"), s(&[0xFE96, 0xFEE8, 0xFE91]));
    }

    #[test]
    fn lam_alef_makes_one_ligature() {
        // لا alone: the isolated ligature.
        assert_eq!(shape("لا"), s(&[0xFEFB]));
        // بلا: beh initial, then the final ligature; visual: ligature first.
        assert_eq!(shape("بلا"), s(&[0xFEFC, 0xFE91]));
        assert_eq!(shape("لأ"), s(&[0xFEF7]));
    }

    #[test]
    fn isolated_and_right_joining_letters() {
        assert_eq!(shape("ب"), s(&[0xFE8F]));
        // دد: dal does not join the next letter.
        assert_eq!(shape("دد"), s(&[0xFEA9, 0xFEA9]));
        // A waw joins nothing after it: all three stay isolated.
        assert_eq!(shape("وور"), s(&[0xFEAD, 0xFEED, 0xFEED]));
    }

    #[test]
    fn marks_are_dropped() {
        assert_eq!(shape("سَلام"), shape("سلام"));
    }

    #[test]
    fn latin_text_is_left_alone() {
        assert_eq!(shape("Open file"), "Open file");
        assert_eq!(shape(""), "");
    }

    #[test]
    fn latin_run_keeps_its_order_inside_arabic() {
        // alef, "Photoshop", beh: read right to left, so beh is at the left.
        let want: String = std::iter::once(private('\u{FE8F}'))
            .chain(" Photoshop ".chars())
            .chain(std::iter::once(private('\u{FE8D}')))
            .collect();
        assert_eq!(shape("ا Photoshop ب"), want);
    }

    #[test]
    fn number_keeps_its_digits_in_order() {
        // "الصفحة 12" -> the number stays 12 (left to right), at the left.
        let out = shape("صفحة 12");
        assert!(out.starts_with("12 "), "{out}");
        let out = shape("حجم 1.5 ميغابايت");
        assert!(out.contains("1.5"), "{out}");
    }

    #[test]
    fn mixed_sentence_reads_right_to_left_by_runs() {
        // Logical: ا (alef) space ab space ب (beh).
        // Visual, left to right: beh, space, ab, space, alef.
        assert_eq!(
            shape("ا ab ب"),
            s(&[0xFE8F, 0x20, 0x61, 0x62, 0x20, 0xFE8D])
        );
    }

    #[test]
    fn brackets_are_mirrored_in_right_to_left_runs() {
        // (ب): the visual string has the parentheses swapped.
        assert_eq!(shape("(ب)"), s(&[0x28, 0xFE8F, 0x29]));
        // Reversal puts ")" first, mirroring turns it back into "(" at left.
    }

    #[test]
    fn placeholders_survive_when_filled_first() {
        // tr_args fills the placeholder and then shapes the whole line.
        let filled = "تم تطبيق Blur";
        let out = shape(filled);
        assert!(out.starts_with("Blur "), "{out}");
    }

    #[test]
    fn lines_and_shortcuts_are_separate() {
        let out = shape("ب\nب");
        assert_eq!(out, format!("{0}\n{0}", private('\u{FE8F}')));
        assert!(shape("ب\tCtrl+B").ends_with("\tCtrl+B"));
    }

    #[test]
    fn emitted_forms_are_unique_and_in_the_presentation_blocks() {
        let v = emitted_chars();
        assert!(v.len() > 100);
        for c in v {
            assert!(
                matches!(c, '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'),
                "{c:?}"
            );
        }
    }

    /// The toolkit lays out what `shape` gives it glyph for glyph, left to
    /// right in the order given: each form is as wide as it is on its own,
    /// and there is no glyph more or fewer than there are characters.
    #[test]
    fn the_toolkit_draws_the_forms_in_the_order_given() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::definitions(crate::i18n::Lang::Ar));
        let _ = ctx.run_ui(Default::default(), |ui| {
            let widths = |t: &str| -> Vec<f32> {
                let g = ui.painter().layout_no_wrap(
                    t.to_string(),
                    egui::FontId::proportional(14.0),
                    egui::Color32::WHITE,
                );
                g.rows[0].glyphs.iter().map(|g| g.advance_width).collect()
            };
            let mut checked = 0;
            for w in [
                "مساعدة",
                "تحرير",
                "عرض",
                "صورة",
                "ملف",
                "التأثيرات",
                "سلام",
                "الوكلاء",
                "مرشحات",
            ] {
                let t = shape(w);
                let alone: Vec<f32> = t.chars().flat_map(|c| widths(&c.to_string())).collect();
                assert_eq!(widths(&t), alone, "{w}");
                checked += alone.len();
            }
            assert!(checked > 40);
        });
    }

    /// UX-418: a text layer's line takes the direction of its first strong
    /// letter; the interface's texts stay right-to-left paragraphs.
    #[test]
    fn a_line_reads_in_the_direction_of_its_first_letter() {
        let arabic = "مرحبا";
        let word: String = reorder_in(&join_letters(arabic), true)
            .into_iter()
            .map(private)
            .collect();
        // Latin first: left to right, the Arabic word drawn as in Arabic.
        assert_eq!(shape_paragraph("Hello مرحبا"), format!("Hello {word}"));
        assert_eq!(
            shape_paragraph("Hello مرحبا world"),
            format!("Hello {word} world")
        );
        // Arabic first: a right-to-left line, the Latin word at the left end.
        assert_eq!(shape_paragraph("مرحبا Hello"), format!("Hello {word}"));
        assert_eq!(shape_paragraph("مرحبا Hello"), shape("مرحبا Hello"));
        // A number after an Arabic word joins the Arabic run (UAX #9's W2
        // and N1), its digits still in their order: drawn left of the word.
        assert_eq!(
            shape_paragraph("Total: مرحبا 12"),
            format!("Total: 12 {word}")
        );
        assert!(starts_right_to_left("  (مرحبا)") && !starts_right_to_left("12 abc مرحبا"));
        assert!(!starts_right_to_left("123 ..."));
        assert_eq!(shape_paragraph("plain"), "plain");
        // #645: Persian's zero-width non-joiner ends the join: the yeh
        // before it takes its final form (U+FBFD), not the medial (U+FBFF).
        let j = join_letters("می\u{200C}خ");
        assert_eq!(j[1], '\u{FBFD}', "{j:?}");
        assert_eq!(join_letters("میخ")[1], '\u{FBFF}');
    }
}
