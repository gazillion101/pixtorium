//! Text: text layers (editable, anti-aliased, re-rendered when changed)
//! and text areas, where the text is a kind of selected area (a TrueType
//! font is rasterized with `ab_glyph` and thresholded into a 1-bpp mask).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

use serde_json::{Value, json};

use crate::core::{Image, Mask, Rgb};

/// An installed or bundled font. A font file is read when the font is first
/// used, not when the list is made: a machine with hundreds of fonts
/// (a hundred megabytes) would otherwise hold them all in memory, twice.
#[derive(Clone)]
pub struct FontEntry {
    pub name: String,
    data: Arc<std::sync::OnceLock<Option<Arc<[u8]>>>>,
    path: Option<PathBuf>,
}

impl FontEntry {
    fn bundled(name: &str, data: &'static [u8]) -> FontEntry {
        let cell = std::sync::OnceLock::new();
        let _ = cell.set(Some(Arc::from(data)));
        FontEntry {
            name: name.into(),
            data: Arc::new(cell),
            path: None,
        }
    }

    fn file(name: String, path: PathBuf) -> FontEntry {
        FontEntry {
            name,
            data: Arc::new(std::sync::OnceLock::new()),
            path: Some(path),
        }
    }

    /// The font's bytes, if the file can still be read and is a font.
    pub fn data(&self) -> Option<Arc<[u8]>> {
        self.data
            .get_or_init(|| {
                let bytes = std::fs::read(self.path.as_ref()?).ok()?;
                FontRef::try_from_slice(&bytes).ok()?;
                Some(Arc::from(bytes))
            })
            .clone()
    }
}

impl std::fmt::Debug for FontEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

/// Fonts bundled with the program, followed by TrueType/OpenType fonts found
/// in the usual system font folders.
pub fn available_fonts() -> Vec<FontEntry> {
    let mut fonts = vec![
        FontEntry::bundled("Sans (Ubuntu Light)", epaint_default_fonts::UBUNTU_LIGHT),
        FontEntry::bundled("Mono (Hack)", epaint_default_fonts::HACK_REGULAR),
    ];
    let mut files = Vec::new();
    for dir in system_font_dirs() {
        collect_font_files(&dir, 0, &mut files);
    }
    files.sort();
    files.dedup();
    for path in files {
        let name = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        fonts.push(FontEntry::file(name, path));
    }
    fonts
}

fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "windows") {
        let windir =
            std::env::var_os("WINDIR").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
        dirs.push(windir.join("Fonts"));
    } else if cfg!(target_os = "macos") {
        dirs.extend(["/System/Library/Fonts", "/Library/Fonts"].map(PathBuf::from));
    } else {
        dirs.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        dirs.extend([
            home.join(".fonts"),
            home.join(".local/share/fonts"),
            home.join("Library/Fonts"),
        ]);
    }
    dirs
}

fn collect_font_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_font_files(&p, depth + 1, out);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            let ext = ext.to_ascii_lowercase();
            // Skip font collections and very large files (CJK fonts).
            let small = e.metadata().map(|m| m.len() < 8_000_000).unwrap_or(false);
            if (ext == "ttf" || ext == "otf") && small {
                out.push(p);
            }
        }
    }
}

/// Lines of a text layer line up on the left, center or right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

impl Align {
    pub const ALL: [Align; 3] = [Align::Left, Align::Center, Align::Right];

    pub fn name(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        }
    }

    pub fn parse(s: &str) -> Option<Align> {
        Align::ALL
            .into_iter()
            .find(|a| a.name() == s || (s == "centre" && *a == Align::Center))
    }
}

/// What a text layer shows: its words, font, size and color, and where
/// (the top-left of the text's box, in image pixels).
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpec {
    pub text: String,
    /// A font's name as listed by [`available_fonts`]; empty for the
    /// default.
    pub font: String,
    /// Pixels per em.
    pub size: f32,
    pub color: Rgb,
    pub x: i32,
    pub y: i32,
    pub align: Align,
}

impl Default for TextSpec {
    fn default() -> Self {
        TextSpec {
            text: String::new(),
            font: String::new(),
            size: 48.0,
            color: [0, 0, 0],
            x: 0,
            y: 0,
            align: Align::Left,
        }
    }
}

fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([v(0)?, v(2)?, v(4)?])
}

impl TextSpec {
    pub fn to_json(&self) -> Value {
        json!({
            "text": self.text, "font": self.font, "size": self.size,
            "color": hex(self.color), "x": self.x, "y": self.y, "align": self.align.name(),
        })
    }

    /// From JSON; missing fields keep `base`'s values (so an edit can name
    /// only what changes).
    pub fn from_json(v: &Value, base: &TextSpec) -> Result<TextSpec, String> {
        let mut t = base.clone();
        if let Some(s) = v.get("text").and_then(Value::as_str) {
            t.text = s.to_string();
        }
        if let Some(s) = v.get("font").and_then(Value::as_str) {
            t.font = s.to_string();
        }
        if let Some(n) = v.get("size") {
            // AS-94: a size outside 4..2000 points is refused, not cut.
            t.size = n
                .as_f64()
                .filter(|n| (4.0..=2000.0).contains(n))
                .ok_or_else(|| format!("size: give 4 to 2000 points, not {n}"))?
                as f32;
        }
        if let Some(s) = v.get("color").and_then(Value::as_str) {
            t.color = parse_hex(s).ok_or_else(|| format!("color: `{s}` is not #rrggbb"))?;
        }
        for (k, field) in [("x", &mut t.x), ("y", &mut t.y)] {
            if let Some(n) = v.get(k).and_then(Value::as_f64) {
                *field = n.clamp(-100_000.0, 100_000.0).round() as i32;
            }
        }
        if let Some(s) = v.get("align").and_then(Value::as_str) {
            t.align = Align::parse(s)
                .ok_or_else(|| format!("align: `{s}`; one of left, center, right"))?;
        }
        if t.text.trim().is_empty() {
            return Err("give some text".into());
        }
        Ok(t)
    }

    /// The layer's name: its first line, shortened.
    pub fn title(&self) -> String {
        let line = self
            .text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("Text")
            .trim();
        if line.chars().count() > 30 {
            format!("{}…", line.chars().take(29).collect::<String>())
        } else {
            line.to_string()
        }
    }
}

/// A font name for comparing: letters and digits only, lowercase, so
/// "DejaVu Sans", "DejaVuSans" and "dejavu-sans" are one name.
fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn installed() -> &'static [FontEntry] {
    static FONTS: std::sync::OnceLock<Vec<FontEntry>> = std::sync::OnceLock::new();
    FONTS.get_or_init(available_fonts)
}

/// The installed font `name` stands for: the exact name, the same name
/// without regard to case, spaces and dashes, then the general names models
/// and people use (sans, serif, monospace).
fn find_font(name: &str) -> Option<&'static FontEntry> {
    let fonts = installed();
    let want = plain(name);
    let by = |pred: &dyn Fn(&str) -> bool| fonts.iter().find(|f| pred(&f.name));
    by(&|n| n == name)
        .or_else(|| by(&|n| plain(n) == want))
        .or_else(|| match want.as_str() {
            "sans" | "sansserif" => fonts.first(),
            "mono" | "monospace" => fonts.get(1),
            _ => None,
        })
        // "Arial" for a file named "Arial Regular" or "arial-regular".
        .or_else(|| by(&|n| plain(n).strip_suffix("regular").is_some_and(|b| b == want)))
}

/// Is `name` a font that will be used (empty is the default font)?
pub fn font_found(name: &str) -> bool {
    name.is_empty() || find_font(name).is_some_and(|f| f.data().is_some())
}

/// A few installed font names, for saying what can be asked for.
pub fn some_font_names(n: usize) -> Vec<String> {
    installed().iter().take(n).map(|f| f.name.clone()).collect()
}

/// The font called `name` (the default when empty or not found). The
/// system's fonts are looked up once.
pub fn font_for(name: &str) -> Arc<[u8]> {
    if name.is_empty() {
        return Arc::from(epaint_default_fonts::UBUNTU_LIGHT);
    }
    find_font(name)
        .and_then(FontEntry::data)
        .unwrap_or_else(|| Arc::from(epaint_default_fonts::UBUNTU_LIGHT))
}

/// Coverage (0..255) of `spec`'s text, anti-aliased, on a `w` x `h` canvas.
pub fn coverage(spec: &TextSpec, w: usize, h: usize) -> Mask {
    let mut m = Mask::empty(w, h);
    let data = font_for(&spec.font);
    let Ok(font) = FontRef::try_from_slice(&data) else {
        return m;
    };
    let px = spec.size.clamp(4.0, 2000.0);
    let sf = font.as_scaled(PxScale::from(px));
    let line_h = sf.height() + sf.line_gap();
    let lines: Vec<&str> = spec.text.split('\n').collect();
    let width = |line: &str| {
        let (mut x, mut prev) = (0.0f32, None);
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            x += sf.h_advance(id);
            prev = Some(id);
        }
        x
    };
    let widths: Vec<f32> = lines.iter().map(|l| width(l)).collect();
    let box_w = widths.iter().copied().fold(0.0, f32::max);
    for (row, line) in lines.iter().enumerate() {
        let mut x = spec.x as f32
            + match spec.align {
                Align::Left => 0.0,
                Align::Center => (box_w - widths[row]) / 2.0,
                Align::Right => box_w - widths[row],
            };
        let base = spec.y as f32 + sf.ascent() + row as f32 * line_h;
        let mut prev = None;
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            let g = id.with_scale_and_position(px, ab_glyph::point(x, base));
            x += sf.h_advance(id);
            prev = Some(id);
            let Some(o) = font.outline_glyph(g) else {
                continue;
            };
            let b = o.px_bounds();
            if b.max.x < 0.0 || b.max.y < 0.0 || b.min.x > w as f32 || b.min.y > h as f32 {
                continue;
            }
            let (ox, oy) = (b.min.x as i64, b.min.y as i64);
            o.draw(|gx, gy, cov| {
                let (x, y) = (ox + gx as i64, oy + gy as i64);
                if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                    let i = y as usize * w + x as usize;
                    let v = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                    m.data[i] = m.data[i].max(v);
                }
            });
        }
    }
    m
}

/// The text's box, in image pixels: (x, y, width, height).
pub fn bounds(spec: &TextSpec) -> (i32, i32, i32, i32) {
    let data = font_for(&spec.font);
    let Ok(font) = FontRef::try_from_slice(&data) else {
        return (spec.x, spec.y, 0, 0);
    };
    let sf = font.as_scaled(PxScale::from(spec.size.clamp(4.0, 2000.0)));
    let line_h = sf.height() + sf.line_gap();
    let lines: Vec<&str> = spec.text.split('\n').collect();
    let w = lines
        .iter()
        .map(|l| l.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum::<f32>())
        .fold(0.0, f32::max);
    let h = sf.height() + (lines.len().max(1) - 1) as f32 * line_h;
    (spec.x, spec.y, w.ceil() as i32, h.ceil() as i32)
}

/// A text layer's pixels: its color, shown where the text is.
pub fn render(spec: &TextSpec, w: usize, h: usize) -> (Image, Mask) {
    (Image::new(w, h, spec.color), coverage(spec, w, h))
}

/// Rasterize `text` (may contain newlines) at `px` pixels per em into a
/// tight binary mask. Returns `None` for empty text or an unusable font.
/// UX-90: the letters of `text` the font `name` cannot draw (they
/// would show as empty boxes), each once, in order.
pub fn missing_letters(text: &str, name: &str) -> Vec<char> {
    let data = font_for(name);
    let Ok(font) = FontRef::try_from_slice(&data) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ch in text.chars() {
        if !ch.is_whitespace() && font.glyph_id(ch).0 == 0 && !out.contains(&ch) {
            out.push(ch);
        }
    }
    out
}

pub fn render_text_mask(text: &str, font_data: &[u8], px: f32) -> Option<Mask> {
    let font = FontRef::try_from_slice(font_data).ok()?;
    let px = px.clamp(4.0, 2000.0);
    let sf = font.as_scaled(PxScale::from(px));
    let line_h = sf.height() + sf.line_gap();

    // Lay out glyphs, remembering their pixel bounds.
    let mut outlined = Vec::new();
    for (row, line) in text.lines().enumerate() {
        let mut x = 0.0f32;
        let mut prev = None;
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            let g = id
                .with_scale_and_position(px, ab_glyph::point(x, sf.ascent() + row as f32 * line_h));
            x += sf.h_advance(id);
            prev = Some(id);
            if let Some(o) = font.outline_glyph(g) {
                outlined.push(o);
            }
        }
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for o in &outlined {
        let b = o.px_bounds();
        x0 = x0.min(b.min.x);
        y0 = y0.min(b.min.y);
        x1 = x1.max(b.max.x);
        y1 = y1.max(b.max.y);
    }
    if outlined.is_empty() || x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = ((x1 - x0).ceil() as usize, (y1 - y0).ceil() as usize);
    // Keep masks within a sane size even for absurd inputs.
    if w == 0 || h == 0 || w.checked_mul(h)? > 64_000_000 {
        return None;
    }
    let mut m = Mask::empty(w, h);
    for o in &outlined {
        let b = o.px_bounds();
        let (ox, oy) = ((b.min.x - x0) as i64, (b.min.y - y0) as i64);
        o.draw(|gx, gy, cov| {
            let (x, y) = (ox + gx as i64, oy + gy as i64);
            if cov >= 0.5 && x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                m.set(x as usize, y as usize, 255);
            }
        });
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_names_are_matched_loosely() {
        assert_eq!(plain("DejaVu Sans"), plain("dejavu-sans"));
        assert!(font_found(""));
        for name in [
            "sans",
            "Sans",
            "sans-serif",
            "Sans (Ubuntu Light)",
            "sans ubuntu light",
        ] {
            assert!(font_found(name), "{name}");
        }
        for name in ["mono", "monospace", "Mono (Hack)", "MONO hack"] {
            assert!(font_found(name), "{name}");
        }
        assert!(!font_found("NoSuchFontAnywhere"));
        assert_eq!(font_for("monospace"), font_for("Mono (Hack)"));
        assert_ne!(font_for("monospace"), font_for("sans"));
        assert_eq!(font_for("NoSuchFontAnywhere"), font_for(""));
    }

    /// A font file is read when first used; a damaged or missing one is no
    /// font (the default is used), and every listed font counts, not only
    /// the first 400.
    #[test]
    fn font_files_are_read_when_used() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("Broken.ttf");
        std::fs::write(&bad, b"not a font").unwrap();
        let e = FontEntry::file("Broken".into(), bad);
        assert!(e.data().is_none());
        assert!(
            FontEntry::file("Gone".into(), dir.path().join("gone.ttf"))
                .data()
                .is_none()
        );
        assert!(
            FontEntry::bundled("B", epaint_default_fonts::HACK_REGULAR)
                .data()
                .is_some()
        );
        let mut files = Vec::new();
        for i in 0..450 {
            let p = dir.path().join(format!("f{i}.ttf"));
            std::fs::write(&p, b"x").unwrap();
            files.push(p);
        }
        let mut found = Vec::new();
        collect_font_files(dir.path(), 0, &mut found);
        assert!(found.len() > 450, "{}", found.len());
    }

    /// UX-90: letters the default font cannot draw are found.
    #[test]
    fn letters_a_font_lacks_are_found() {
        assert!(missing_letters("Hello, world!", "").is_empty());
        let m = missing_letters("Hi 日本 日", "");
        assert_eq!(m, vec!['日', '本'], "each once, in order");
        assert!(missing_letters("   \n", "").is_empty());
    }

    #[test]
    fn renders_text() {
        let m = render_text_mask("PM", epaint_default_fonts::UBUNTU_LIGHT, 40.0).unwrap();
        assert!(m.w > 20 && m.h > 20);
        assert!(m.data.contains(&255));
        assert!(render_text_mask("", epaint_default_fonts::UBUNTU_LIGHT, 40.0).is_none());
        assert!(render_text_mask("x", b"not a font", 40.0).is_none());
    }

    #[test]
    fn text_layers_render_anti_aliased_where_they_are_placed() {
        let spec = TextSpec {
            text: "Hello\nworld".into(),
            size: 40.0,
            color: [200, 10, 10],
            x: 20,
            y: 10,
            ..TextSpec::default()
        };
        let (img, m) = render(&spec, 200, 120);
        assert_eq!(img.get(0, 0), [200, 10, 10]);
        assert!(m.data.iter().any(|&v| v > 0 && v < 255), "soft edges");
        let (x, y, w, h) = bounds(&spec);
        assert_eq!((x, y), (20, 10));
        assert!(w > 60 && h > 70, "{w}x{h}: two lines");
        // Nothing above or left of the box.
        for yy in 0..120 {
            for xx in 0..200 {
                if m.get(xx, yy) > 0 {
                    assert!(xx as i32 >= x - 2 && yy as i32 >= y, "{xx},{yy}");
                }
            }
        }
        // Centered lines: the short line starts further right.
        let first_ink = |m: &Mask, y0: usize, y1: usize| {
            (0..200)
                .find(|&x| (y0..y1).any(|y| m.get(x, y) > 0))
                .unwrap()
        };
        let wide = TextSpec {
            text: "WWWWWW\nii".into(),
            align: Align::Center,
            ..spec.clone()
        };
        let c = coverage(&wide, 400, 120);
        assert!(first_ink(&c, 60, 100) > first_ink(&c, 10, 50) + 40);
    }

    #[test]
    fn text_specs_round_trip_and_edits_name_what_changes() {
        let spec = TextSpec {
            text: "Sale".into(),
            color: [1, 2, 3],
            x: -5,
            align: Align::Right,
            ..TextSpec::default()
        };
        assert_eq!(
            TextSpec::from_json(&spec.to_json(), &TextSpec::default()).unwrap(),
            spec
        );
        let moved = TextSpec::from_json(&json!({"x": 40}), &spec).unwrap();
        assert_eq!((moved.x, moved.text.as_str()), (40, "Sale"));
        assert!(TextSpec::from_json(&json!({"text": "  "}), &spec).is_err());
        assert!(TextSpec::from_json(&json!({"color": "red"}), &spec).is_err());
        for size in [json!(0), json!(-5), json!(1e9), json!("big")] {
            assert!(
                TextSpec::from_json(&json!({"size": size}), &spec).is_err(),
                "{size}"
            );
        }
        assert_eq!(
            TextSpec {
                text: "\nA very long headline for the summer sale".into(),
                ..spec
            }
            .title(),
            "A very long headline for the …"
        );
    }
}
