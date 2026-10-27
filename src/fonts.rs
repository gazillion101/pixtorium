//! The fonts of the interface's languages (LC-11 to LC-13).
//!
//! The interface font (egui's defaults and the icon font) has Latin and
//! Cyrillic. Chinese, Japanese and Arabic need a font of their own, cut
//! down to the characters the interface uses (assets/fonts/, made by
//! scripts/make_fonts.py), added after the others as a fallback when the
//! language is chosen, and taken away when another is. On the desktop the
//! fonts are in the program; on the web a font is fetched from the site
//! when first needed, so people using other languages never download it.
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
    /// The font added, if any.
    script: Option<Script>,
    /// Whether a failure to fetch it has been reported.
    reported: bool,
}

const NAMES_SC: &[u8] = include_bytes!("../assets/fonts/names-sc.otf");
const NAMES_AR: &[u8] = include_bytes!("../assets/fonts/names-ar.ttf");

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
    if let Some(script) = Script::of(lang)
        && let Some(bytes) = script.bytes()
    {
        fonts.font_data.insert(
            script.name().to_string(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
        // After the others: the Latin letters, digits and icons keep
        // their own fonts, and these supply what they lack.
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push(script.name().to_string());
        }
    }
    fonts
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
        reported: false,
    });
    if have.is_none() || now.script != ready {
        ctx.set_fonts(definitions(lang));
        now.script = ready;
        now.reported = false;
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
        assert_eq!(prop.last().map(String::as_str), Some("noto-jp"));
        // The list's names come before it.
        assert!(
            prop.iter().position(|f| f == "names-sc") < prop.iter().position(|f| f == "noto-jp")
        );
        assert!(defs.font_data.contains_key("noto-jp"));
        let en = definitions(Lang::En);
        assert!(!en.font_data.contains_key("noto-jp"));
        assert!(!en.font_data.contains_key("noto-sc"));
        assert!(en.font_data.contains_key("Ubuntu-Light"));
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
    }
}
