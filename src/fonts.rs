//! The fonts of the interface's languages (LC-11 to LC-13).
//!
//! The interface font (egui's defaults and the icon font) has Latin and
//! Cyrillic. Chinese, Japanese and Arabic need a font of their own, cut
//! down to the characters the interface uses (assets/fonts/, made by
//! scripts/make_fonts.py), added after the others as a fallback: the
//! interface language's first, then the other scripts' (LC-19: a reply in
//! Japanese is drawn in an English interface), then the symbols (LC-18).
//! On the desktop the fonts are in the program; on the web a font is
//! fetched from the site when first needed (its language is chosen, or the
//! Assistant panel shows text in its script), so others never download it.
//!
//! The text people type (layer names, text layers) is drawn with the
//! system's fonts (`src/text.rs`) and is not touched by any of this.

use crate::i18n::Lang;
use eframe::egui;
use std::sync::Mutex;

/// A script that needs its own font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// Simplified Chinese.
    Sc,
    /// Japanese.
    Jp,
    /// Arabic.
    Ar,
}

impl Script {
    pub const ALL: [Script; 3] = [Script::Sc, Script::Jp, Script::Ar];

    /// The script a language is written in, if it needs a font of its own.
    pub fn of(lang: Lang) -> Option<Script> {
        match lang {
            Lang::ZhHans => Some(Script::Sc),
            Lang::Ja => Some(Script::Jp),
            Lang::Ar => Some(Script::Ar),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Script::Sc => "noto-sc",
            Script::Jp => "noto-jp",
            Script::Ar => "noto-ar",
        }
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    fn slot(self) -> usize {
        self as usize
    }

    /// Where the site serves it (web): the name carries a hash of the
    /// content (build.rs, scripts/build-site.sh).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    fn url(self) -> String {
        match self {
            Script::Sc => format!("/app/fonts/noto-sc-{}.otf", env!("PIXTORIUM_FONT_SC")),
            Script::Jp => format!("/app/fonts/noto-jp-{}.otf", env!("PIXTORIUM_FONT_JP")),
            Script::Ar => format!("/app/fonts/noto-ar-{}.ttf", env!("PIXTORIUM_FONT_AR")),
        }
    }

    /// The font file, if it is in the program (desktop) or has arrived (web).
    pub fn bytes(self) -> Option<&'static [u8]> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Some(match self {
                Script::Sc => include_bytes!("../assets/fonts/noto-sc.otf"),
                Script::Jp => include_bytes!("../assets/fonts/noto-jp.otf"),
                Script::Ar => include_bytes!("../assets/fonts/noto-ar.ttf"),
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            match STATE.lock().unwrap_or_else(|e| e.into_inner())[self.slot()] {
                Fetch::Ready(b) => Some(b),
                _ => None,
            }
        }
    }
}

/// Where a font fetched from the site is (web).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum Fetch {
    Idle,
    Loading,
    Ready(&'static [u8]),
    Failed,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
static STATE: Mutex<[Fetch; 3]> = Mutex::new([Fetch::Idle, Fetch::Idle, Fetch::Idle]);

/// What the context was last given.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Applied {
    /// The interface language's font, if it has one and it is there.
    script: Option<Script>,
    /// LC-19: every script font that is there (a bit per `Script::slot`).
    ready: u8,
    /// Whether a failure to fetch it has been reported.
    reported: bool,
}

const NAMES_SC: &[u8] = include_bytes!("../assets/fonts/names-sc.otf");
const NAMES_AR: &[u8] = include_bytes!("../assets/fonts/names-ar.ttf");
/// LC-18: the symbols models write (arrows, math, primes; shapes, marks,
/// dingbats), and an empty glyph for the variation selectors.
const SYMBOLS: [(&str, &[u8]); 2] = [
    (
        "symbols-math",
        include_bytes!("../assets/fonts/symbols-math.ttf"),
    ),
    ("symbols2", include_bytes!("../assets/fonts/symbols2.ttf")),
];

/// #645: Hebrew, for text layers (small enough to be in the program on the
/// web too).
pub const HEBREW: &[u8] = include_bytes!("../assets/fonts/noto-he.ttf");

/// #676: the fonts a text layer takes a letter from when its own font has
/// none, in order: the Chinese and Japanese ones (the interface language's
/// first), then the symbols (LC-18). On the web a script's font is there
/// once it has arrived.
pub fn text_fallbacks(lang: Lang) -> Vec<&'static [u8]> {
    let cjk = if lang == Lang::Ja {
        [Script::Jp, Script::Sc]
    } else {
        [Script::Sc, Script::Jp]
    };
    cjk.into_iter()
        .filter_map(Script::bytes)
        .chain(std::iter::once(HEBREW))
        .chain(SYMBOLS.iter().map(|(_, b)| *b))
        .collect()
}

/// The fonts for a language: the defaults, the icon font, and the
/// language's own when it has arrived.
pub fn definitions(lang: Lang) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // The names View › Language lists Chinese, Japanese and Arabic by
    // (a few glyphs each), so the list reads in any language.
    for (name, bytes) in [("names-sc", NAMES_SC), ("names-ar", NAMES_AR)] {
        fonts.font_data.insert(
            name.to_string(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push(name.to_string());
        }
    }
    // After the others: the Latin letters, digits and icons keep their own
    // fonts, and these supply what they lack. The language's own comes
    // first (a Japanese interface draws kanji the Japanese way); LC-19: the
    // other scripts' fonts follow, so a reply or a request in Chinese,
    // Japanese or Arabic is drawn in any interface language.
    let own = Script::of(lang);
    let order = own
        .into_iter()
        .chain(Script::ALL.into_iter().filter(|s| Some(*s) != own));
    for script in order {
        let Some(bytes) = script.bytes() else {
            continue;
        };
        fonts.font_data.insert(
            script.name().to_string(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push(script.name().to_string());
        }
    }
    // LC-18: after all the others, so every font keeps its own glyphs.
    for (name, bytes) in SYMBOLS {
        fonts.font_data.insert(
            name.to_string(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push(name.to_string());
        }
    }
    fonts
}

/// The script fonts that are there now, a bit per `Script::slot`.
fn ready_mask() -> u8 {
    Script::ALL
        .iter()
        .filter(|s| s.bytes().is_some())
        .fold(0, |m, s| m | 1 << *s as u8)
}

/// The scripts `text` has letters of that need a font of their own
/// (kana: Japanese; other Han characters: Chinese; Arabic letters).
pub fn scripts_in(text: &str) -> Vec<Script> {
    let mut out = Vec::new();
    for c in text.chars() {
        let s = match c {
            '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' => Script::Jp,
            '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{3000}'..='\u{303F}'
            | '\u{FF00}'..='\u{FFEF}' => Script::Sc,
            '\u{0600}'..='\u{06FF}'
            | '\u{0750}'..='\u{077F}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}' => Script::Ar,
            _ => continue,
        };
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// LC-19: text in another script than the interface's is about to be
/// shown (a request, a reply): on the web its font is fetched; on the
/// desktop every script font is in the program already.
pub fn want_for(text: &str, ctx: &egui::Context) {
    #[cfg(target_arch = "wasm32")]
    for s in scripts_in(text) {
        start_fetch(s, ctx);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (text, ctx);
}

/// Sets the fonts at start-up, for the language then.
pub fn install(ctx: &egui::Context) {
    let lang = crate::i18n::current();
    let script = Script::of(lang).filter(|s| s.bytes().is_some());
    ctx.set_fonts(definitions(lang));
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::NULL.with("fonts-applied"),
            Applied {
                script,
                ready: ready_mask(),
                reported: false,
            },
        )
    });
}

/// The script whose font the context has now (for tests).
pub fn applied(ctx: &egui::Context) -> Option<Script> {
    let a: Option<Applied> = ctx.data(|d| d.get_temp(egui::Id::NULL.with("fonts-applied")));
    a.and_then(|a| a.script)
}

/// Called every frame: puts the current language's font in place when the
/// language has changed (no restart), starts fetching it on the web, and
/// returns a message when it could not be fetched.
pub fn sync(ctx: &egui::Context) -> Option<&'static str> {
    let id = egui::Id::NULL.with("fonts-applied");
    let lang = crate::i18n::current();
    let want = Script::of(lang);
    let have: Option<Applied> = ctx.data(|d| d.get_temp(id));
    if let Some(s) = want {
        start_fetch(s, ctx);
    }
    let ready = want.filter(|s| s.bytes().is_some());
    let failed = want.is_some_and(failed);
    let mut now = have.unwrap_or(Applied {
        script: None,
        ready: 0,
        reported: false,
    });
    let mask = ready_mask();
    if have.is_none() || now.script != ready || now.ready != mask {
        ctx.set_fonts(definitions(lang));
        if now.script != ready {
            now.reported = false;
        }
        now.script = ready;
        now.ready = mask;
    }
    let mut message = None;
    if failed && !now.reported {
        now.reported = true;
        // Not translated: without the font the translation would be boxes.
        message = Some(
            "Could not load the font for this language; its text may show as boxes. Check the connection and choose the language again.",
        );
    }
    ctx.data_mut(|d| d.insert_temp(id, now));
    message
}

#[cfg(not(target_arch = "wasm32"))]
fn start_fetch(_: Script, _: &egui::Context) {}

#[cfg(not(target_arch = "wasm32"))]
fn failed(_: Script) -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
fn failed(s: Script) -> bool {
    matches!(
        STATE.lock().unwrap_or_else(|e| e.into_inner())[s.slot()],
        Fetch::Failed
    )
}

/// Web: fetches the font once (again after a failure, when the language is
/// chosen again).
#[cfg(target_arch = "wasm32")]
fn start_fetch(s: Script, ctx: &egui::Context) {
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        match st[s.slot()] {
            Fetch::Idle => st[s.slot()] = Fetch::Loading,
            _ => return,
        }
    }
    let ctx = ctx.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let result = fetch(&s.url()).await;
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st[s.slot()] = match result {
            Some(bytes) => Fetch::Ready(Box::leak(bytes.into_boxed_slice())),
            None => Fetch::Failed,
        };
        drop(st);
        ctx.request_repaint();
    });
}

#[cfg(target_arch = "wasm32")]
async fn fetch(url: &str) -> Option<Vec<u8>> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;
    let window = web_sys::window()?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_str(url))
        .await
        .ok()?
        .dyn_into()
        .ok()?;
    if !resp.ok() {
        return None;
    }
    let buf = JsFuture::from(resp.array_buffer().ok()?).await.ok()?;
    Some(js_sys::Uint8Array::new(&buf).to_vec())
}

/// Forgets a failed fetch so choosing the language again tries again.
pub fn retry_failed() {
    #[cfg(target_arch = "wasm32")]
    for f in STATE.lock().unwrap_or_else(|e| e.into_inner()).iter_mut() {
        if matches!(f, Fetch::Failed) {
            *f = Fetch::Idle;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_glyph::{Font, FontRef};

    /// The characters of `text` the font has no glyph for.
    fn missing(font: &[u8], text: &str) -> Vec<char> {
        let f = FontRef::try_from_slice(font).expect("a font");
        let mut v: Vec<char> = text
            .chars()
            .filter(|c| !c.is_whitespace() && f.glyph_id(*c).0 == 0)
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// The characters of `text` no font of `lang`'s chain draws
    /// (egui's own `has_glyph` says no for every character of the font
    /// that also draws its box, the emoji font).
    fn undrawn(lang: Lang, text: &str) -> Vec<char> {
        let defs = definitions(lang);
        let faces: Vec<FontRef> = defs.families[&egui::FontFamily::Proportional]
            .iter()
            .map(|n| FontRef::try_from_slice(&defs.font_data[n].font).expect("a font"))
            .collect::<Vec<_>>();
        let mut v: Vec<char> = text
            .chars()
            .filter(|c| !c.is_whitespace() && faces.iter().all(|f| f.glyph_id(*c).0 == 0))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    fn font(s: Script) -> &'static [u8] {
        s.bytes().expect("bundled on the desktop")
    }

    /// The characters a language file uses in its translations.
    fn po_text(tag: &str) -> String {
        let text = std::fs::read_to_string(format!("locales/{tag}.po")).unwrap();
        let mut in_str = false;
        let mut out = String::new();
        for l in text.lines() {
            if l.starts_with("msgstr") {
                in_str = true;
            } else if l.starts_with("msg") || l.starts_with('#') || l.trim().is_empty() {
                in_str = false;
            }
            if in_str && let Some((_, rest)) = l.split_once('"') {
                // The toolkit's own fonts draw the check mark of "✔ Apply".
                out.push_str(&rest.replace('\u{2714}', ""));
            }
        }
        out
    }

    const ZH: &str = "文件 编辑 图像 图层 选择 滤镜 视图 窗口 帮助。打开… 保存为 撤销 重做 \
        亮度/对比度 色相/饱和度 高斯模糊 锐化 裁剪画布大小 “已应用” 100% (测试) 第3步，共12步";
    const JA: &str = "ファイル 編集 画像 レイヤー 選択 フィルター 表示 ウィンドウ ヘルプ。開く… 名前を付けて保存 \
        元に戻す やり直し 明るさ・コントラスト 色相・彩度 ぼかし（ガウス） シャープ 「適用済み」 100% 第3段階、全12段階";

    #[test]
    fn the_chinese_font_covers_chinese_text() {
        assert_eq!(missing(font(Script::Sc), ZH), Vec::<char>::new());
        assert_eq!(
            missing(font(Script::Sc), &po_text("zh-Hans")),
            Vec::<char>::new()
        );
    }

    #[test]
    fn the_japanese_font_covers_japanese_text() {
        assert_eq!(missing(font(Script::Jp), JA), Vec::<char>::new());
        assert_eq!(
            missing(font(Script::Jp), &po_text("ja")),
            Vec::<char>::new()
        );
    }

    #[test]
    fn a_missing_glyph_is_reported() {
        // A character in neither level of the common sets.
        assert_eq!(missing(font(Script::Sc), "文\u{20000}"), vec!['\u{20000}']);
        assert_eq!(missing(font(Script::Jp), "文\u{20000}"), vec!['\u{20000}']);
    }

    #[test]
    fn the_arabic_font_has_every_form_the_shaper_emits() {
        let emitted: String = crate::arabic::emitted_chars()
            .into_iter()
            .map(crate::arabic::private)
            .collect();
        assert_eq!(missing(font(Script::Ar), &emitted), Vec::<char>::new());
        // Plain letters, digits, punctuation and tatweel too.
        let plain: String = ('\u{621}'..='\u{64A}')
            .chain(['\u{640}', '\u{60C}', '\u{61F}', '\u{66A}'])
            .chain('0'..='9')
            .collect();
        assert_eq!(missing(font(Script::Ar), &plain), Vec::<char>::new());
        // What the Arabic font must have: the Arabic letters of the
        // translations (Latin, digits and punctuation come from the
        // interface font, which is first).
        let arabic: String = po_text("ar")
            .chars()
            .filter(|c| crate::arabic::needs_shaping(&c.to_string()))
            .collect();
        assert_eq!(missing(font(Script::Ar), &arabic), Vec::<char>::new());
    }

    #[test]
    fn the_language_list_names_are_always_drawable() {
        let zh_ja: String = [Lang::ZhHans, Lang::Ja].map(Lang::native_name).concat();
        assert_eq!(missing(NAMES_SC, &zh_ja), Vec::<char>::new());
        let ar = Lang::Ar.display_name();
        assert_ne!(ar, Lang::Ar.native_name(), "shaped for drawing");
        assert_eq!(missing(NAMES_AR, ar), Vec::<char>::new());
        let defs = definitions(Lang::En);
        assert!(defs.font_data.contains_key("names-sc"));
        assert!(defs.font_data.contains_key("names-ar"));
    }

    #[test]
    fn languages_that_need_a_font_say_which() {
        assert_eq!(Script::of(Lang::ZhHans), Some(Script::Sc));
        assert_eq!(Script::of(Lang::Ja), Some(Script::Jp));
        assert_eq!(Script::of(Lang::Ar), Some(Script::Ar));
        for l in [Lang::En, Lang::Es, Lang::Ru, Lang::Fr, Lang::De, Lang::It] {
            assert_eq!(Script::of(l), None);
        }
    }

    #[test]
    fn the_font_is_a_fallback_after_the_interface_font() {
        let defs = definitions(Lang::Ja);
        let prop = &defs.families[&egui::FontFamily::Proportional];
        let at = |name: &str| prop.iter().position(|f| f == name);
        // After the interface font; only the symbols come after it.
        assert!(at("Ubuntu-Light") < at("noto-jp"));
        assert!(at("noto-jp") < at("symbols-math"));
        assert_eq!(prop.last().map(String::as_str), Some("symbols2"));
        // The list's names come before it.
        assert!(
            prop.iter().position(|f| f == "names-sc") < prop.iter().position(|f| f == "noto-jp")
        );
        assert!(defs.font_data.contains_key("noto-jp"));
        // LC-19: the other scripts' fonts come after the language's own.
        assert!(at("noto-jp") < at("noto-sc"));
        let en = definitions(Lang::En);
        assert!(en.font_data.contains_key("Ubuntu-Light"));
        let en = &en.families[&egui::FontFamily::Proportional];
        let at = |name: &str| en.iter().position(|f| f == name);
        assert!(at("Ubuntu-Light") < at("noto-sc"));
        assert!(at("noto-sc") < at("noto-jp") && at("noto-jp") < at("noto-ar"));
    }

    /// LC-18: what models put in their answers, in every language's fonts.
    const MODEL_SYMBOLS: &str = "→ ← ↑ ↓ ↔ ⇒ ⟶ ➜ ✓ ✗ ✘ ✔ ✅ ❌ ⚠️ ❤️ ✨ ★ ☆ ● ○ ■ □ ▸ ▶ ► ◆ • · \
        ≈ ≠ ≤ ≥ × ÷ ± ° ′ ″ ½ ™ © ‑ – — … « » “ ” ‘ ’ € £ ¥ ① ② ┌─┐";

    #[test]
    fn the_symbols_a_model_writes_are_drawn() {
        // The variation selectors are drawn by an empty glyph.
        for lang in [Lang::En, Lang::Ru, Lang::ZhHans, Lang::Ja, Lang::Ar] {
            assert_eq!(undrawn(lang, MODEL_SYMBOLS), Vec::<char>::new(), "{lang:?}");
        }
        assert_eq!(undrawn(Lang::En, "\u{2192}\u{2011}"), Vec::<char>::new());
        // These are the symbols fonts' (the interface font has none of them).
        assert_eq!(missing(SYMBOLS[0].1, "→⇒′″‑\u{FE0F}"), Vec::<char>::new());
        assert_eq!(missing(SYMBOLS[1].1, "✓✗●▸□◆"), Vec::<char>::new());
    }

    #[test]
    fn a_reply_in_another_script_is_drawn_in_any_interface_language() {
        let replies = [
            "完成了：图片变暖了一些。还需要更暖吗？",
            "できました。写真を少し暖かくしました。",
            "تم: أصبحت الصورة أدفأ قليلا.",
            "Готово: картинка стала теплее.",
        ];
        for lang in [
            Lang::En,
            Lang::Fr,
            Lang::Ru,
            Lang::Ja,
            Lang::ZhHans,
            Lang::Ar,
        ] {
            for reply in replies {
                assert_eq!(
                    undrawn(lang, reply),
                    Vec::<char>::new(),
                    "{lang:?}: {reply}"
                );
            }
        }
    }

    #[test]
    fn the_scripts_of_a_text_are_found() {
        assert_eq!(scripts_in("make it warmer"), vec![]);
        assert_eq!(scripts_in("暖かくして"), vec![Script::Sc, Script::Jp]);
        assert_eq!(scripts_in("变暖"), vec![Script::Sc]);
        assert_eq!(scripts_in("اجعلها أدفأ"), vec![Script::Ar]);
    }

    #[test]
    fn a_variation_selector_takes_no_room() {
        let ctx = egui::Context::default();
        ctx.set_fonts(definitions(Lang::En));
        let _ = ctx.run_ui(Default::default(), |_| {});
        let width = |s: &str| {
            ctx.fonts_mut(|f| {
                f.layout_no_wrap(
                    s.into(),
                    egui::FontId::proportional(14.0),
                    egui::Color32::WHITE,
                )
                .size()
                .x
            })
        };
        assert_eq!(width("⚠\u{FE0F} ok"), width("⚠ ok"));
        assert_eq!(width("a\u{FE0E}\u{FE0F}b"), width("ab"));
    }

    #[test]
    fn the_subsets_are_small() {
        for (s, limit) in [
            (Script::Sc, 1_500_000),
            (Script::Jp, 1_500_000),
            (Script::Ar, 200_000),
        ] {
            assert!(font(s).len() < limit, "{s:?} is {} bytes", font(s).len());
        }
        for (name, bytes) in SYMBOLS {
            assert!(bytes.len() < 150_000, "{name} is {} bytes", bytes.len());
        }
    }
}
