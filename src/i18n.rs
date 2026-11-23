//! The interface's languages (docs/requirements/localization.md).
//!
//! The code is written in English and passes each string a person reads
//! through [`tr`] (or [`tr_args`] with named `{placeholders}`, or [`tr_n`]
//! where a count is said). The English text is the key: a language's
//! `locales/<tag>.po` file gives the translation, and a string it lacks
//! shows in English (LC-7, LC-8). Strings that sit in tables (menus, tool
//! names) are marked with [`n_`] where they are written and translated
//! with [`tr`] where they are shown, so what is stored stays English (LC-2).
//!
//! The current language is one for the whole program; switching it takes
//! effect on the next frame, since every frame asks for its words again.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

/// A language of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Lang {
    En = 0,
    Es,
    Ru,
    Fr,
    De,
    It,
    Ar,
    ZhHans,
    Ja,
    /// LC-9: every string accented, longer and in brackets; debug builds
    /// and tests only.
    Pseudo,
}

impl Lang {
    pub const ALL: [Lang; 10] = [
        Lang::En,
        Lang::Es,
        Lang::Ru,
        Lang::Fr,
        Lang::De,
        Lang::It,
        Lang::Ar,
        Lang::ZhHans,
        Lang::Ja,
        Lang::Pseudo,
    ];

    /// The tag of its PO file and of the settings (BCP 47).
    pub fn tag(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
            Lang::Ru => "ru",
            Lang::Fr => "fr",
            Lang::De => "de",
            Lang::It => "it",
            Lang::Ar => "ar",
            Lang::ZhHans => "zh-Hans",
            Lang::Ja => "ja",
            Lang::Pseudo => "pseudo",
        }
    }

    /// Its name in itself, as View › Language lists it (LC-5).
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Es => "Español",
            Lang::Ru => "Русский",
            Lang::Fr => "Français",
            Lang::De => "Deutsch",
            Lang::It => "Italiano",
            Lang::Ar => "العربية",
            Lang::ZhHans => "简体中文",
            Lang::Ja => "日本語",
            Lang::Pseudo => "Pseudo",
        }
    }

    /// [`native_name`](Lang::native_name) as it is drawn: Arabic joined and
    /// in order (LC-13).
    pub fn display_name(self) -> &'static str {
        crate::arabic::shape_cached(self.native_name())
    }

    /// The line View › Language and the welcome list it by: its own name,
    /// then "(system)" when it is the system's and "(beta)" when it is not
    /// yet reviewed. All of it is the same in every interface language (a
    /// list of languages is read by people who may not read the current
    /// one), so none of it goes through `tr`.
    pub fn list_text(self, system: Lang) -> String {
        let mut text = self.display_name().to_string();
        if self == system {
            text.push_str(" (system)");
        }
        if self.beta() {
            text.push_str(" (beta)");
        }
        text
    }

    /// Its name in English, for the assistant's instructions (LC-3).
    pub fn english_name(self) -> &'static str {
        match self {
            Lang::En | Lang::Pseudo => "English",
            Lang::Es => "Spanish",
            Lang::Ru => "Russian",
            Lang::Fr => "French",
            Lang::De => "German",
            Lang::It => "Italian",
            Lang::Ar => "Arabic",
            Lang::ZhHans => "Simplified Chinese",
            Lang::Ja => "Japanese",
        }
    }

    /// LC-10: listed as "(beta)" until native speakers have reviewed it.
    pub fn beta(self) -> bool {
        !matches!(self, Lang::En | Lang::Pseudo)
    }

    /// The languages View › Language lists: the pseudo-language only in
    /// debug builds (and so in tests).
    pub fn listed() -> impl Iterator<Item = Lang> {
        Lang::ALL
            .into_iter()
            .filter(|l| *l != Lang::Pseudo || cfg!(debug_assertions))
    }

    /// The language a settings tag names (only the listed ones).
    pub fn from_tag(tag: &str) -> Option<Lang> {
        Lang::listed().find(|l| l.tag().eq_ignore_ascii_case(tag.trim()))
    }

    /// The language a system locale (`ru_RU.UTF-8`, `zh-CN`, `pt-BR`)
    /// means, if Pixtorium has it.
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let l = locale
            .split(['.', '@'])
            .next()
            .unwrap_or("")
            .replace('_', "-")
            .to_ascii_lowercase();
        let mut parts = l.split('-');
        let primary = parts.next().unwrap_or("");
        let rest: Vec<&str> = parts.collect();
        Some(match primary {
            "en" => Lang::En,
            "es" => Lang::Es,
            "ru" => Lang::Ru,
            "fr" => Lang::Fr,
            "de" => Lang::De,
            "it" => Lang::It,
            "ar" => Lang::Ar,
            "ja" => Lang::Ja,
            // Simplified Chinese: zh-Hans, mainland China, Singapore, or
            // no region; not the traditional script (Taiwan, Hong Kong).
            "zh" => {
                if rest.contains(&"hant") || rest.iter().any(|r| matches!(*r, "tw" | "hk" | "mo")) {
                    return None;
                }
                Lang::ZhHans
            }
            _ => return None,
        })
    }

    fn po(self) -> Option<&'static str> {
        Some(match self {
            Lang::Es => include_str!(concat!(env!("OUT_DIR"), "/es.po")),
            Lang::Ru => include_str!(concat!(env!("OUT_DIR"), "/ru.po")),
            Lang::Fr => include_str!(concat!(env!("OUT_DIR"), "/fr.po")),
            Lang::De => include_str!(concat!(env!("OUT_DIR"), "/de.po")),
            Lang::It => include_str!(concat!(env!("OUT_DIR"), "/it.po")),
            Lang::Ar => include_str!(concat!(env!("OUT_DIR"), "/ar.po")),
            Lang::ZhHans => include_str!(concat!(env!("OUT_DIR"), "/zh-Hans.po")),
            Lang::Ja => include_str!(concat!(env!("OUT_DIR"), "/ja.po")),
            Lang::En | Lang::Pseudo => return None,
        })
    }

    fn catalog(self) -> Option<&'static Catalog> {
        static CATALOGS: [OnceLock<Option<Catalog>>; 10] = [const { OnceLock::new() }; 10];
        CATALOGS[self as usize]
            .get_or_init(|| self.po().map(Catalog::parse))
            .as_ref()
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Lang::En as u8);

/// The interface's language now.
pub fn current() -> Lang {
    Lang::ALL[CURRENT.load(Ordering::Relaxed) as usize % Lang::ALL.len()]
}

/// Switches the interface's language; the next frame shows it.
pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

/// The system's language (the browser's on the web) if Pixtorium has it,
/// else English (LC-5). `PIXTORIUM_LANG` (a tag or a locale) overrides it
/// on the desktop, for tests and ad hoc runs.
pub fn system() -> Lang {
    system_locales()
        .iter()
        .find_map(|l| Lang::from_locale(l))
        .unwrap_or(Lang::En)
}

/// The language the web page was opened for: `?lang=es` in the address
/// (the site's pages for a language link to the editor that way, W-39),
/// which is a choice, so it wins over the browser's language and is kept
/// like one made in View › Language. A tag (`es`, `zh-Hans`) or a locale
/// (`pt-BR` is not one of ours: nothing).
pub fn requested() -> Option<Lang> {
    #[cfg(target_arch = "wasm32")]
    {
        let search = web_sys::window()?.location().search().ok()?;
        lang_from_query(&search)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

/// The `lang` of a query string (`?from=hero&lang=es`), if it names one of
/// the languages.
pub fn lang_from_query(query: &str) -> Option<Lang> {
    query
        .trim_start_matches('?')
        .split('&')
        .find_map(|kv| kv.strip_prefix("lang="))
        .and_then(|v| Lang::from_tag(v).or_else(|| Lang::from_locale(v)))
}

#[cfg(not(target_arch = "wasm32"))]
fn system_locales() -> Vec<String> {
    if let Some(v) = std::env::var("PIXTORIUM_LANG")
        .ok()
        .filter(|v| !v.is_empty())
    {
        if v.eq_ignore_ascii_case("pseudo") && cfg!(debug_assertions) {
            return vec![];
        }
        return vec![v];
    }
    sys_locale::get_locales().collect()
}

#[cfg(target_arch = "wasm32")]
fn system_locales() -> Vec<String> {
    let Some(nav) = web_sys::window().map(|w| w.navigator()) else {
        return vec![];
    };
    let mut out: Vec<String> = nav
        .languages()
        .iter()
        .filter_map(|v| v.as_string())
        .collect();
    if out.is_empty()
        && let Some(l) = nav.language()
    {
        out.push(l);
    }
    out
}

/// Marks a string for translation where it is written (a table, a
/// constant) without translating it there; [`tr`] translates it where it
/// is shown.
pub const fn n_(s: &'static str) -> &'static str {
    s
}

/// [`n_`] for a text that needs a context (see [`tr_ctx`]).
pub const fn nc_(_ctx: &'static str, s: &'static str) -> &'static str {
    s
}

/// Marks a menu path, "Layer › Layer mask › Invert", for translation where
/// it is written; [`path`] translates it where it is shown. Each part
/// between the arrows is a message of its own (the menus' words).
pub const fn p_(s: &'static str) -> &'static str {
    s
}

/// A menu path in the current language: each part translated, the arrows
/// kept.
pub fn path(s: &str) -> String {
    s.split(" › ").map(tr_str).collect::<Vec<_>>().join(" › ")
}

/// The current language's text for the English `s` (LC-7).
pub fn tr(s: &'static str) -> &'static str {
    lookup(None, s)
}

/// [`tr`] for an English text that means different things in different
/// places; `ctx` tells them apart (the PO file's `msgctxt`).
pub fn tr_ctx(ctx: &'static str, s: &'static str) -> &'static str {
    lookup(Some(ctx), s)
}

fn lookup(ctx: Option<&str>, s: &'static str) -> &'static str {
    match current() {
        Lang::En => s,
        Lang::Pseudo => pseudo_static(s),
        // LC-13: Arabic is joined and put in reading order where it
        // leaves `tr` (kept, since `tr` is asked every frame).
        Lang::Ar => match raw(Lang::Ar, ctx, s) {
            Some(t) => crate::arabic::shape_cached(t),
            None => s,
        },
        l => raw(l, ctx, s).unwrap_or(s),
    }
}

/// The catalog's text for `s`, as written in the language file.
fn raw(l: Lang, ctx: Option<&str>, s: &str) -> Option<&'static str> {
    l.catalog()
        .and_then(|c| c.get(ctx, s))
        .and_then(|f| f.first())
        .map(String::as_str)
}

/// AS-124: the text for the English `s` in `lang` (not the interface's
/// language), as written in its language file, not shaped for drawing; the
/// English when there is none.
pub fn text_in(lang: Lang, s: &str) -> String {
    match lang {
        Lang::En | Lang::Pseudo => s.to_string(),
        l => raw(l, None, s)
            .or_else(|| raw(l, Some("operation"), s))
            // AS-131: a choice shown as a menu command (Smart tune's kinds).
            .or_else(|| raw(l, Some("choice"), s))
            .map_or_else(|| s.to_string(), str::to_string),
    }
}

/// [`text_in`] for an English text with a context (`msgctxt`).
pub fn text_in_ctx(lang: Lang, ctx: &str, s: &str) -> String {
    match lang {
        Lang::En | Lang::Pseudo => s.to_string(),
        l => raw(l, Some(ctx), s).map_or_else(|| s.to_string(), str::to_string),
    }
}

/// [`text_in`] for a menu path ("Image › Adjust"), each part on its own.
pub fn path_in(lang: Lang, s: &str) -> String {
    s.split(" › ")
        .map(|p| text_in(lang, p))
        .collect::<Vec<_>>()
        .join(" › ")
}

/// A line made of translated and filled-in parts, ready to draw: in
/// Arabic, joined and in reading order (LC-13, LC-14); otherwise as it is.
fn finish(text: String) -> String {
    if current() == Lang::Ar {
        crate::arabic::shape(&text)
    } else {
        text
    }
}

/// [`tr`] for text known only while running (an operation's title, a
/// brush's name): its translation if there is one, else itself.
pub fn tr_str(s: &str) -> String {
    match current() {
        Lang::En => s.to_string(),
        Lang::Pseudo => pseudo(s),
        Lang::Ar => raw(Lang::Ar, None, s).map_or_else(
            || s.to_string(),
            |t| crate::arabic::shape_cached(t).to_string(),
        ),
        l => raw(l, None, s).map_or_else(|| s.to_string(), str::to_string),
    }
}

/// [`tr_str`] for a text that needs a context (the PO file's `msgctxt`).
pub fn tr_str_ctx(ctx: &str, s: &str) -> String {
    match current() {
        Lang::En => s.to_string(),
        Lang::Pseudo => pseudo(s),
        // LC-17: joined and in reading order like every other path out of
        // here (an operation's title, a parameter's label, a look's name
        // came out scrambled: the toolkit shaped the raw letters again).
        Lang::Ar => raw(Lang::Ar, Some(ctx), s).map_or_else(
            || s.to_string(),
            |t| crate::arabic::shape_cached(t).to_string(),
        ),
        l => raw(l, Some(ctx), s).map_or_else(|| s.to_string(), str::to_string),
    }
}

/// What the engine says when a person may read it too (an error, a note):
/// always the English text, which agents read (LC-2), made from the
/// `template`; its parts are remembered so that the interface can show it
/// in the person's language with [`shown`].
pub fn en_args(template: &'static str, args: &[(&str, &dyn Display)]) -> String {
    let text = fill(template, args);
    remember(&text, template, args);
    text
}

/// [`en_args`] for a text that says a count (the forms as in [`tr_n`]).
pub fn en_n(
    one: &'static str,
    many: &'static str,
    n: u64,
    args: &[(&str, &dyn Display)],
) -> String {
    let mut all: Vec<(&str, &dyn Display)> = args.to_vec();
    if !args.iter().any(|(k, _)| *k == "n") {
        all.push(("n", &n));
    }
    let text = fill(if n == 1 { one } else { many }, &all);
    remember_n(&text, one, many, n, args);
    text
}

thread_local! {
    static PERSON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` as a person's action in the interface: the default names the
/// engine gives meanwhile ("Layer 2", "Background", see [`default_name`])
/// are in the interface's language (LC-4). What agents do (MCP) is not run
/// this way, so the names they get stay English (LC-2).
pub fn as_person<T>(f: impl FnOnce() -> T) -> T {
    let before = PERSON.with(|p| p.replace(true));
    let out = f();
    PERSON.with(|p| p.set(before));
    out
}

/// A name Pixtorium gives (a layer, a group): the `template` filled with
/// `args`, translated when made inside [`as_person`], else English.
pub fn default_name(template: &'static str, args: &[(&str, &dyn Display)]) -> String {
    if PERSON.with(|p| p.get()) {
        tr_args(template, args)
    } else {
        fill(template, args)
    }
}

/// [`default_name`] for a text that is only translated: an operation's
/// title as the name of its adjustment layer.
pub fn default_text(ctx: &str, s: &str) -> String {
    if PERSON.with(|p| p.get()) {
        tr_str_ctx(ctx, s)
    } else {
        s.to_string()
    }
}

/// `tr` or, with `show` false, the English text itself: for code that
/// makes the same sentence for agents (English) and for the interface.
pub fn tl(show: bool, s: &'static str) -> &'static str {
    if show { tr(s) } else { s }
}

/// [`tr_args`] or, with `show` false, the English template filled.
pub fn tl_args(show: bool, template: &'static str, args: &[(&str, &dyn Display)]) -> String {
    if show {
        tr_args(template, args)
    } else {
        fill(template, args)
    }
}

/// [`tr_n`] or, with `show` false, the English form.
pub fn tl_n(
    show: bool,
    one: &'static str,
    many: &'static str,
    n: u64,
    args: &[(&str, &dyn Display)],
) -> String {
    if show {
        return tr_n(one, many, n, args);
    }
    let mut all: Vec<(&str, &dyn Display)> = args.to_vec();
    if !args.iter().any(|(k, _)| *k == "n") {
        all.push(("n", &n));
    }
    fill(if n == 1 { one } else { many }, &all)
}

/// How a remembered English text was made.
#[derive(Clone)]
struct Made {
    template: &'static str,
    /// `Some(many)` for a plural message (`template` is the singular).
    many: Option<&'static str>,
    n: u64,
    args: Vec<(String, String)>,
}

/// The most recent texts made by [`en_args`] and [`en_n`]; older ones are
/// forgotten, since a message is shown soon after it is made.
const REMEMBERED: usize = 256;

fn made() -> std::sync::MutexGuard<'static, std::collections::VecDeque<(String, Made)>> {
    static MADE: OnceLock<Mutex<std::collections::VecDeque<(String, Made)>>> = OnceLock::new();
    MADE.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn keep(text: &str, m: Made) {
    let mut q = made();
    if let Some(i) = q.iter().position(|(t, _)| t == text) {
        q.remove(i);
    }
    if q.len() >= REMEMBERED {
        q.pop_front();
    }
    q.push_back((text.to_string(), m));
}

fn remember(text: &str, template: &'static str, args: &[(&str, &dyn Display)]) {
    keep(
        text,
        Made {
            template,
            many: None,
            n: 0,
            args: args
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        },
    );
}

fn remember_n(
    text: &str,
    one: &'static str,
    many: &'static str,
    n: u64,
    args: &[(&str, &dyn Display)],
) {
    keep(
        text,
        Made {
            template: one,
            many: Some(many),
            n,
            args: args
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        },
    );
}

/// An English text from the engine (or a stored one) as the interface
/// shows it: made by [`en_args`] or [`en_n`], in the current language with
/// its parts; else a message of its own, translated as it stands; else as
/// it is.
pub fn shown(text: &str) -> String {
    if current() == Lang::En {
        return text.to_string();
    }
    let found = made()
        .iter()
        .find(|(t, _)| t == text)
        .map(|(_, m)| m.clone());
    match found {
        Some(m) => {
            // An argument named `…_en` is itself an English message of the
            // code: shown translated.
            let args: Vec<(String, String)> = m
                .args
                .iter()
                .map(|(k, v)| {
                    let v = if k.ends_with("_en") {
                        tr_str(v)
                    } else {
                        v.clone()
                    };
                    (k.clone(), v)
                })
                .collect();
            let args: Vec<(&str, &dyn Display)> = args
                .iter()
                .map(|(k, v)| (k.as_str(), v as &dyn Display))
                .collect();
            match m.many {
                None => tr_args(m.template, &args),
                Some(many) => tr_n(m.template, many, m.n, &args),
            }
        }
        None => tr_str(text),
    }
}

/// A template's translation with its `{name}` placeholders filled.
pub fn tr_args(template: &'static str, args: &[(&str, &dyn Display)]) -> String {
    match current() {
        // The values are filled in before the line is put in order, so a
        // file name or a number lands where it reads right (LC-14).
        Lang::Ar => match raw(Lang::Ar, None, template) {
            Some(text) => finish(fill(text, args)),
            None => fill(template, args),
        },
        _ => fill(tr(template), args),
    }
}

/// The form for a count `n`: `one` or `many` in English, the language's
/// own forms (its `Plural-Forms` rule) in a translation. `{n}` is the count
/// unless `args` names it otherwise.
pub fn tr_n(
    one: &'static str,
    many: &'static str,
    n: u64,
    args: &[(&str, &dyn Display)],
) -> String {
    let english = if n == 1 { one } else { many };
    let mut translated = false;
    let text: String = match current() {
        Lang::En => english.to_string(),
        Lang::Pseudo => pseudo(english),
        l => l
            .catalog()
            .and_then(|c| {
                let forms = c.get(None, one)?;
                forms.get(c.plural.index(n)).cloned()
            })
            .inspect(|_| translated = true)
            .unwrap_or_else(|| english.to_string()),
    };
    let mut all: Vec<(&str, &dyn Display)> = args.to_vec();
    if !args.iter().any(|(k, _)| *k == "n") {
        all.push(("n", &n));
    }
    let filled = fill(&text, &all);
    if translated { finish(filled) } else { filled }
}

/// Fills `{name}` placeholders from `args`; `{{` and `}}` are braces.
/// A placeholder with no value stays as written.
pub fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(i) = rest.find(['{', '}']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if tail.starts_with("{{") || tail.starts_with("}}") {
            out.push_str(&tail[..1]);
            rest = &tail[2..];
            continue;
        }
        if tail.starts_with('{')
            && let Some(end) = tail.find('}')
        {
            let name = &tail[1..end];
            match args.iter().find(|(k, _)| *k == name) {
                Some((_, v)) => {
                    use std::fmt::Write;
                    let _ = write!(out, "{v}");
                }
                None => out.push_str(&tail[..=end]),
            }
            rest = &tail[end + 1..];
            continue;
        }
        out.push_str(&tail[..1]);
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// The `{name}` placeholders of a text, sorted.
pub fn placeholders(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        let tail = &rest[i..];
        if let Some(after) = tail.strip_prefix("{{") {
            rest = after;
            continue;
        }
        match tail.find('}') {
            Some(end) => {
                out.push(tail[1..end].to_string());
                rest = &tail[end + 1..];
            }
            None => break,
        }
    }
    out.sort();
    out
}

fn pseudo_static(s: &'static str) -> &'static str {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut m = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    m.entry(s)
        .or_insert_with(|| Box::leak(pseudo(s).into_boxed_str()))
}

/// LC-9: the pseudo-language's form of an English text: each letter
/// accented, about 40% longer, in brackets: `[Ŏṗéñ…··]`. Placeholders
/// (`{name}`, `{{`), format specifiers (`%s`) and what follows a tab (a
/// shortcut) stay as they are.
pub fn pseudo(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2 + 8);
    out.push('[');
    let mut it = s.char_indices().peekable();
    let mut letters = 0usize;
    while let Some((i, c)) = it.next() {
        match c {
            '{' => {
                if s[i..].starts_with("{{") {
                    out.push_str("{{");
                    it.next();
                } else if let Some(end) = s[i..].find('}') {
                    out.push_str(&s[i..=i + end]);
                    while it.peek().is_some_and(|(j, _)| *j <= i + end) {
                        it.next();
                    }
                } else {
                    out.push(c);
                }
            }
            '%' if it.peek().is_some_and(|(_, n)| n.is_ascii_alphabetic()) => {
                out.push(c);
                out.push(it.next().map_or(' ', |(_, n)| n));
            }
            '\t' => {
                out.push_str(&s[i..]);
                break;
            }
            _ => {
                if c.is_alphanumeric() {
                    letters += 1;
                }
                out.push(accent(c));
            }
        }
    }
    let pad = (letters * 2).div_ceil(5).max(1);
    // Inside the brackets, before a shortcut kept after a tab.
    let at = out.find('\t').unwrap_or(out.len());
    out.insert_str(at, &format!("{}]", "·".repeat(pad)));
    out
}

fn accent(c: char) -> char {
    // Latin-1 and Latin Extended-A only: the interface font has them.
    const FROM: &str = "aAcCdDeEgGhHiIjJkKlLnNoOrRsStTuUwWyYzZ";
    const TO: &str = "åÅçÇďĎéÉĝĜĥĤíÍĵĴķĶĺĹñÑöÖŕŔšŠţŤûÛŵŴýÝžŽ";
    FROM.chars()
        .position(|f| f == c)
        .and_then(|i| TO.chars().nth(i))
        .unwrap_or(c)
}

/// One language's translations, from its PO file.
pub struct Catalog {
    plural: Plural,
    nplurals: usize,
    /// Keyed by `msgctxt` + U+0004 + `msgid` (or the `msgid` alone);
    /// the forms (`msgstr`, or `msgstr[0..]`).
    messages: HashMap<String, Vec<String>>,
}

/// A message of a PO file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PoEntry {
    pub ctx: Option<String>,
    pub id: String,
    pub plural: Option<String>,
    pub strs: Vec<String>,
    pub fuzzy: bool,
}

impl Catalog {
    /// A PO file's translations. Untranslated and fuzzy messages are left
    /// out (they show in English); so is anything it cannot read.
    pub fn parse(text: &str) -> Catalog {
        let entries = parse_po(text);
        let header = entries
            .iter()
            .find(|e| e.id.is_empty() && e.ctx.is_none())
            .and_then(|e| e.strs.first().cloned())
            .unwrap_or_default();
        let (nplurals, plural) = plural_forms(&header).unwrap_or((2, Plural::english()));
        let messages = entries
            .into_iter()
            .filter(|e| !e.id.is_empty() && !e.fuzzy && e.strs.iter().all(|s| !s.is_empty()))
            .filter(|e| !e.strs.is_empty())
            .map(|e| (key(e.ctx.as_deref(), &e.id), e.strs))
            .collect();
        Catalog {
            plural,
            nplurals,
            messages,
        }
    }

    pub fn get(&self, ctx: Option<&str>, id: &str) -> Option<&Vec<String>> {
        match ctx {
            None => self.messages.get(id),
            Some(_) => self.messages.get(&key(ctx, id)),
        }
    }

    pub fn nplurals(&self) -> usize {
        self.nplurals
    }

    /// The form index for a count.
    pub fn plural_index(&self, n: u64) -> usize {
        self.plural.index(n)
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }
}

fn key(ctx: Option<&str>, id: &str) -> String {
    match ctx {
        Some(c) => format!("{c}\u{4}{id}"),
        None => id.to_string(),
    }
}

/// The messages of a PO file, in order (the header first, as an entry
/// with an empty `msgid`). Obsolete (`#~`) messages are skipped.
pub fn parse_po(text: &str) -> Vec<PoEntry> {
    #[derive(PartialEq)]
    enum Field {
        None,
        Ctx,
        Id,
        Plural,
        Str(usize),
    }
    let mut out = Vec::new();
    let mut cur = PoEntry::default();
    let mut field = Field::None;
    let mut started = false;
    let mut fuzzy_next = false;
    let flush = |cur: &mut PoEntry, out: &mut Vec<PoEntry>, started: &mut bool| {
        if *started {
            out.push(std::mem::take(cur));
        }
        *started = false;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(flags) = line.strip_prefix("#,") {
            fuzzy_next |= flags.split(',').any(|f| f.trim() == "fuzzy");
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if line.starts_with('"') {
            let s = unquote(line);
            match field {
                Field::Ctx => cur.ctx.get_or_insert_with(String::new).push_str(&s),
                Field::Id => cur.id.push_str(&s),
                Field::Plural => cur.plural.get_or_insert_with(String::new).push_str(&s),
                Field::Str(i) => {
                    if let Some(x) = cur.strs.get_mut(i) {
                        x.push_str(&s);
                    }
                }
                Field::None => {}
            }
            continue;
        }
        let (kw, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let value = unquote(rest.trim());
        match kw {
            "msgctxt" => {
                flush(&mut cur, &mut out, &mut started);
                started = true;
                cur.fuzzy = std::mem::take(&mut fuzzy_next);
                cur.ctx = Some(value);
                field = Field::Ctx;
            }
            "msgid" => {
                // A msgid right after a msgctxt belongs to the same message.
                if field != Field::Ctx {
                    flush(&mut cur, &mut out, &mut started);
                    started = true;
                    cur.fuzzy = std::mem::take(&mut fuzzy_next);
                }
                cur.id = value;
                field = Field::Id;
            }
            "msgid_plural" => {
                cur.plural = Some(value);
                field = Field::Plural;
            }
            "msgstr" => {
                cur.strs = vec![value];
                field = Field::Str(0);
            }
            _ => {
                if let Some(i) = kw
                    .strip_prefix("msgstr[")
                    .and_then(|k| k.strip_suffix(']'))
                    .and_then(|k| k.parse::<usize>().ok())
                {
                    if cur.strs.len() <= i {
                        cur.strs.resize(i + 1, String::new());
                    }
                    cur.strs[i] = value;
                    field = Field::Str(i);
                }
            }
        }
    }
    flush(&mut cur, &mut out, &mut started);
    out
}

/// A quoted PO string's text, its escapes undone.
fn unquote(s: &str) -> String {
    let s = s.strip_prefix('"').unwrap_or(s);
    let s = s.strip_suffix('"').unwrap_or(s);
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('a') => out.push('\u{7}'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('v') => out.push('\u{b}'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// `nplurals` and the `plural` rule of a PO header.
fn plural_forms(header: &str) -> Option<(usize, Plural)> {
    let line = header
        .lines()
        .find_map(|l| l.trim().strip_prefix("Plural-Forms:"))?;
    let mut n = None;
    let mut rule = None;
    for part in line.split(';') {
        let (k, v) = match part.split_once('=') {
            Some(kv) => kv,
            None => continue,
        };
        match k.trim() {
            "nplurals" => n = v.trim().parse::<usize>().ok(),
            // The expression itself holds '=' signs.
            "plural" => rule = Some(part.split_once('=').map_or("", |x| x.1).trim()),
            _ => {}
        }
    }
    let plural = Plural::parse(rule?)?;
    Some((n?, plural))
}

/// A `Plural-Forms` rule: the C-like expression of `n` gettext uses
/// (`n%10==1 && n%100!=11 ? 0 : ...`), evaluated for each count.
#[derive(Clone, Debug)]
pub struct Plural(Expr);

#[derive(Clone, Debug)]
enum Expr {
    N,
    Num(u64),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl Plural {
    fn english() -> Plural {
        Plural::parse("n != 1").expect("english rule")
    }

    /// The rule, or None if it is not a well-formed expression.
    pub fn parse(src: &str) -> Option<Plural> {
        let toks = tokenize(src)?;
        let mut p = Parser { toks, at: 0 };
        let e = p.ternary()?;
        (p.at == p.toks.len()).then_some(Plural(e))
    }

    /// The form index for a count.
    pub fn index(&self, n: u64) -> usize {
        eval(&self.0, n) as usize
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    N,
    Num(u64),
    Sym(&'static str),
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    const SYMS: [&str; 19] = [
        "||", "&&", "==", "!=", "<=", ">=", "<", ">", "+", "-", "*", "/", "%", "!", "?", ":", "(",
        ")", ";",
    ];
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'n' {
            out.push(Tok::N);
            i += 1;
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            out.push(Tok::Num(s[start..i].parse().ok()?));
        } else {
            let sym = SYMS.iter().find(|x| s[i..].starts_with(*x))?;
            i += sym.len();
            if *sym != ";" {
                out.push(Tok::Sym(sym));
            }
        }
    }
    Some(out)
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
}

impl Parser {
    fn peek_sym(&self, s: &str) -> bool {
        matches!(self.toks.get(self.at), Some(Tok::Sym(x)) if *x == s)
    }

    fn ternary(&mut self) -> Option<Expr> {
        let c = self.binary(0)?;
        if self.peek_sym("?") {
            self.at += 1;
            let a = self.ternary()?;
            if !self.peek_sym(":") {
                return None;
            }
            self.at += 1;
            let b = self.ternary()?;
            return Some(Expr::If(Box::new(c), Box::new(a), Box::new(b)));
        }
        Some(c)
    }

    /// Binary operators by C's precedence, lowest first.
    fn binary(&mut self, level: usize) -> Option<Expr> {
        const LEVELS: [&[(&str, Op)]; 6] = [
            &[("||", Op::Or)],
            &[("&&", Op::And)],
            &[("==", Op::Eq), ("!=", Op::Ne)],
            &[("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)],
            &[("+", Op::Add), ("-", Op::Sub)],
            &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Rem)],
        ];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        loop {
            let Some((_, op)) = LEVELS[level].iter().find(|(s, _)| self.peek_sym(s)) else {
                return Some(left);
            };
            self.at += 1;
            let right = self.binary(level + 1)?;
            left = Expr::Bin(*op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> Option<Expr> {
        if self.peek_sym("!") {
            self.at += 1;
            return Some(Expr::Not(Box::new(self.unary()?)));
        }
        if self.peek_sym("(") {
            self.at += 1;
            let e = self.ternary()?;
            if !self.peek_sym(")") {
                return None;
            }
            self.at += 1;
            return Some(e);
        }
        let t = self.toks.get(self.at)?.clone();
        self.at += 1;
        match t {
            Tok::N => Some(Expr::N),
            Tok::Num(v) => Some(Expr::Num(v)),
            Tok::Sym(_) => None,
        }
    }
}

fn eval(e: &Expr, n: u64) -> u64 {
    match e {
        Expr::N => n,
        Expr::Num(v) => *v,
        Expr::Not(a) => (eval(a, n) == 0) as u64,
        Expr::If(c, a, b) => {
            if eval(c, n) != 0 {
                eval(a, n)
            } else {
                eval(b, n)
            }
        }
        Expr::Bin(op, a, b) => {
            let x = eval(a, n);
            // && and || do not look at the right side when the left decides.
            match op {
                Op::Or => return (x != 0 || eval(b, n) != 0) as u64,
                Op::And => return (x != 0 && eval(b, n) != 0) as u64,
                _ => {}
            }
            let y = eval(b, n);
            match op {
                Op::Eq => (x == y) as u64,
                Op::Ne => (x != y) as u64,
                Op::Lt => (x < y) as u64,
                Op::Le => (x <= y) as u64,
                Op::Gt => (x > y) as u64,
                Op::Ge => (x >= y) as u64,
                Op::Add => x.wrapping_add(y),
                Op::Sub => x.wrapping_sub(y),
                Op::Mul => x.wrapping_mul(y),
                Op::Div => x.checked_div(y).unwrap_or(0),
                Op::Rem => x.checked_rem(y).unwrap_or(0),
                Op::Or | Op::And => unreachable!(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(lang: Lang) -> Catalog {
        Catalog::parse(lang.po().expect("po"))
    }

    /// The language list reads the same whatever the interface's language:
    /// the marks are fixed English words, never translated.
    #[test]
    fn the_language_list_is_the_same_in_every_language() {
        let before = current();
        let mut seen = Vec::new();
        for ui in [Lang::En, Lang::Ar, Lang::Ja] {
            set(ui);
            seen.push(
                Lang::listed()
                    .map(|l| l.list_text(Lang::De))
                    .collect::<Vec<_>>(),
            );
        }
        set(before);
        assert_eq!(seen[0], seen[1]);
        assert_eq!(seen[0], seen[2]);
        assert!(seen[0].contains(&"Deutsch (system) (beta)".to_string()));
        assert!(seen[0].contains(&"English".to_string()));
    }

    /// LC-17: a translation leaves every path joined and in reading order,
    /// with no raw Arabic letter left for the toolkit to shape again: an
    /// operation's title and a parameter's label (the context paths) came
    /// out scrambled on the panel.
    #[test]
    fn every_translation_path_shapes_arabic() {
        let before = current();
        set(Lang::Ar);
        let raw = |s: &str| s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
        let texts = [
            tr("Exposure").to_string(),
            tr_str("Exposure"),
            tr_str_ctx("parameter", "Exposure"),
            tr_str_ctx("operation", "Light"),
            tr_args("Applied {op}", &[("op", &"Light")]),
            tr_n("{n} layer", "{n} layers", 3, &[]),
        ];
        set(before);
        for t in &texts {
            assert!(!t.is_empty());
            assert!(!raw(t), "raw Arabic letters in {t:?}");
        }
        // The context paths are translated, not just left in English.
        assert_ne!(texts[2], "Exposure");
        assert_ne!(texts[3], "Light");
    }

    /// The nine languages' Plural-Forms, as their PO files carry them,
    /// give the forms CLDR gives for these counts.
    #[test]
    fn each_languages_plural_rule_picks_its_forms() {
        // The language, its number of forms, and counts with their form.
        type Case = (Lang, usize, &'static [(u64, usize)]);
        let cases: &[Case] = &[
            (Lang::Es, 2, &[(0, 1), (1, 0), (2, 1), (5, 1), (21, 1)]),
            (Lang::It, 2, &[(0, 1), (1, 0), (2, 1), (11, 1)]),
            (Lang::De, 2, &[(0, 1), (1, 0), (2, 1), (100, 1)]),
            // French: 0 and 1 are singular.
            (Lang::Fr, 2, &[(0, 0), (1, 0), (2, 1), (10, 1)]),
            // Russian: one (1, 21, 101), few (2-4, 22-24), many (0, 5-20, 25, 111).
            (
                Lang::Ru,
                3,
                &[
                    (1, 0),
                    (21, 0),
                    (101, 0),
                    (2, 1),
                    (4, 1),
                    (22, 1),
                    (0, 2),
                    (5, 2),
                    (11, 2),
                    (12, 2),
                    (14, 2),
                    (20, 2),
                    (25, 2),
                    (111, 2),
                ],
            ),
            // Arabic: zero, one, two, few (3-10), many (11-99), other (100-102).
            (
                Lang::Ar,
                6,
                &[
                    (0, 0),
                    (1, 1),
                    (2, 2),
                    (3, 3),
                    (10, 3),
                    (103, 3),
                    (11, 4),
                    (99, 4),
                    (111, 4),
                    (100, 5),
                    (101, 5),
                    (102, 5),
                ],
            ),
            (Lang::ZhHans, 1, &[(0, 0), (1, 0), (7, 0)]),
            (Lang::Ja, 1, &[(0, 0), (1, 0), (7, 0)]),
        ];
        for (lang, n, counts) in cases {
            let c = rule(*lang);
            assert_eq!(c.nplurals(), *n, "{lang:?}");
            for (count, form) in *counts {
                assert_eq!(c.plural_index(*count), *form, "{lang:?} {count}");
            }
        }
    }

    #[test]
    fn plural_rules_follow_c_precedence() {
        let p = |s: &str| Plural::parse(s).unwrap_or_else(|| panic!("{s}"));
        assert_eq!(p("n != 1").index(1), 0);
        assert_eq!(p("n != 1").index(2), 1);
        assert_eq!(p("1 + 2 * 3").index(0), 7);
        assert_eq!(p("(1 + 2) * 3").index(0), 9);
        assert_eq!(p("n == 0 ? 5 : n == 1 ? 6 : 7").index(1), 6);
        assert_eq!(p("!(n > 1)").index(1), 1);
        assert_eq!(p("n % 0").index(5), 0, "no panic on a zero divisor");
        assert!(Plural::parse("n +").is_none());
        assert!(Plural::parse("n ? 1").is_none());
        assert!(Plural::parse("x").is_none());
    }

    #[test]
    fn po_files_are_read_with_contexts_plurals_continuations_and_escapes() {
        let po = r#"
# A comment
msgid ""
msgstr ""
"Content-Type: text/plain; charset=UTF-8\n"
"Plural-Forms: nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);\n"

#: src/ui/mod.rs:1
msgid "Open…"
msgstr "Открыть…"

msgctxt "layer mask"
msgid "Delete"
msgstr "Удалить маску"

msgid "Delete"
msgstr "Удалить"

msgid ""
"Two "
"lines\n"
"and a \"quote\""
msgstr "Две строки\nи \"кавычка\""

msgid "{n} layer"
msgid_plural "{n} layers"
msgstr[0] "{n} слой"
msgstr[1] "{n} слоя"
msgstr[2] "{n} слоёв"

#, fuzzy
msgid "Fuzzy"
msgstr "Нечёткий"

msgid "Untranslated"
msgstr ""

#~ msgid "Old"
#~ msgstr "Старый"
"#;
        let c = Catalog::parse(po);
        let one = |ctx, id| c.get(ctx, id).map(|v| v[0].as_str());
        assert_eq!(one(None, "Open…"), Some("Открыть…"));
        assert_eq!(one(Some("layer mask"), "Delete"), Some("Удалить маску"));
        assert_eq!(one(None, "Delete"), Some("Удалить"));
        assert_eq!(
            one(None, "Two lines\nand a \"quote\""),
            Some("Две строки\nи \"кавычка\"")
        );
        let forms = c.get(None, "{n} layer").expect("plural");
        assert_eq!(forms.len(), 3);
        assert_eq!(forms[c.plural_index(5)], "{n} слоёв");
        assert_eq!(forms[c.plural_index(22)], "{n} слоя");
        assert_eq!(one(None, "Fuzzy"), None, "fuzzy shows English");
        assert_eq!(one(None, "Untranslated"), None);
        assert_eq!(one(None, "Old"), None);
        assert_eq!(c.len(), 5);
    }

    #[test]
    fn placeholders_are_filled_by_name() {
        let five = 5;
        assert_eq!(
            fill(
                "Applied {name} ({n}%) {{x}}",
                &[("name", &"Levels"), ("n", &five)]
            ),
            "Applied Levels (5%) {x}"
        );
        assert_eq!(fill("{missing} stays", &[]), "{missing} stays");
        assert_eq!(placeholders("{b} and {a} {{c}}"), vec!["a", "b"]);
    }

    #[test]
    fn the_pseudo_language_accents_lengthens_and_keeps_placeholders() {
        let p = pseudo("Open…");
        assert!(p.starts_with("[Öpéñ…") && p.ends_with("·]"), "{p}");
        let p = pseudo("Applied {name} at {n}%");
        assert!(p.contains("{name}") && p.contains("{n}"), "{p}");
        assert_eq!(placeholders(&p), placeholders("Applied {name} at {n}%"));
        let p = pseudo("Saved %s");
        assert!(p.contains("%s"), "{p}");
        let p = pseudo("Second view\tCtrl+\\");
        assert!(p.ends_with("·]\tCtrl+\\"), "{p}");
        // About 40% longer than the English.
        let s = "Brightness and contrast";
        let grown = pseudo(s).chars().count() as f32 / s.chars().count() as f32;
        assert!((1.35..=1.6).contains(&grown), "{grown}");
        assert!(!pseudo("Layer").contains("Layer"));
    }

    #[test]
    fn the_address_can_ask_for_a_language() {
        assert_eq!(lang_from_query("?lang=es"), Some(Lang::Es));
        assert_eq!(lang_from_query("?from=hero&lang=ja"), Some(Lang::Ja));
        assert_eq!(lang_from_query("?lang=zh"), Some(Lang::ZhHans));
        assert_eq!(lang_from_query("?lang=zh-Hans"), Some(Lang::ZhHans));
        assert_eq!(lang_from_query("?lang=ar&webgl"), Some(Lang::Ar));
        assert_eq!(lang_from_query("?lang=en"), Some(Lang::En));
        assert_eq!(lang_from_query("?lang=pt"), None);
        assert_eq!(lang_from_query("?lang=zh-TW"), None);
        assert_eq!(lang_from_query("?from=hero"), None);
        assert_eq!(lang_from_query(""), None);
    }

    #[test]
    fn system_locales_map_to_the_languages_there_are() {
        assert_eq!(Lang::from_locale("ru_RU.UTF-8"), Some(Lang::Ru));
        assert_eq!(Lang::from_locale("de-AT"), Some(Lang::De));
        assert_eq!(Lang::from_locale("en-US"), Some(Lang::En));
        assert_eq!(Lang::from_locale("zh-CN"), Some(Lang::ZhHans));
        assert_eq!(Lang::from_locale("zh-Hans-SG"), Some(Lang::ZhHans));
        assert_eq!(Lang::from_locale("zh_TW"), None);
        assert_eq!(Lang::from_locale("zh-Hant"), None);
        assert_eq!(Lang::from_locale("pt-BR"), None);
        assert_eq!(Lang::from_locale("C"), None);
        assert_eq!(Lang::from_tag("zh-hans"), Some(Lang::ZhHans));
        assert_eq!(Lang::from_tag("xx"), None);
    }

    /// Every language's file parses, with a usable plural rule.
    #[test]
    fn every_po_file_parses() {
        for l in Lang::ALL {
            if let Some(po) = l.po() {
                let header = parse_po(po)
                    .into_iter()
                    .find(|e| e.id.is_empty())
                    .and_then(|e| e.strs.first().cloned())
                    .unwrap_or_default();
                assert!(plural_forms(&header).is_some(), "{l:?}: Plural-Forms");
            }
        }
    }
}
