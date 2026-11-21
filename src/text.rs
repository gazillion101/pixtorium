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

/// UX-298: how a text layer is dressed: an outline, a shadow, a plate behind
/// it (a label, a badge). All 0 is plain text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Style {
    /// The outline's width, percent of the size (0: none), and its color.
    pub outline: u8,
    pub outline_color: Rgb,
    /// The shadow's strength, percent (0: none): black, down and to the
    /// right, softened.
    pub shadow: u8,
    /// The plate's strength, percent (0: none), and its color.
    pub plate: u8,
    pub plate_color: Rgb,
}

impl Style {
    pub fn is_plain(&self) -> bool {
        self.outline == 0 && self.shadow == 0 && self.plate == 0
    }

    /// The ready-made style `k` (an index into [`Style::READY`]) for text of
    /// color `text`: its outline and plate in the opposite of the text's color
    /// (black around light letters, white around dark ones), so that whatever
    /// the text color is, the style shows (a fixed black outline round black
    /// text, or a white plate behind white text, shows nothing).
    pub fn ready_for(k: usize, text: Rgb) -> Style {
        let mut s = Style::READY[k.min(Style::READY.len() - 1)].1;
        let light =
            0.299 * text[0] as f32 + 0.587 * text[1] as f32 + 0.114 * text[2] as f32 > 140.0;
        let against = if light { [0, 0, 0] } else { [255, 255, 255] };
        s.outline_color = against;
        s.plate_color = against;
        s
    }

    /// Ready-made styles: name, and what they set.
    pub const READY: [(&'static str, Style); 5] = [
        (
            crate::i18n::n_("Plain"),
            Style {
                outline: 0,
                outline_color: [0, 0, 0],
                shadow: 0,
                plate: 0,
                plate_color: [255, 255, 255],
            },
        ),
        (
            crate::i18n::n_("Outlined"),
            Style {
                outline: 9,
                outline_color: [0, 0, 0],
                shadow: 0,
                plate: 0,
                plate_color: [255, 255, 255],
            },
        ),
        (
            crate::i18n::n_("Shadow"),
            Style {
                outline: 0,
                outline_color: [0, 0, 0],
                shadow: 70,
                plate: 0,
                plate_color: [255, 255, 255],
            },
        ),
        (
            crate::i18n::n_("Label"),
            Style {
                outline: 0,
                outline_color: [0, 0, 0],
                shadow: 0,
                plate: 90,
                plate_color: [255, 255, 255],
            },
        ),
        (
            crate::i18n::n_("Sticker"),
            Style {
                outline: 8,
                outline_color: [255, 255, 255],
                shadow: 55,
                plate: 0,
                plate_color: [255, 255, 255],
            },
        ),
    ];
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
    /// UX-298: outline, shadow, plate.
    pub style: Style,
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
            style: Style::default(),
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
            "outline": self.style.outline, "outline_color": hex(self.style.outline_color),
            "shadow": self.style.shadow,
            "plate": self.style.plate, "plate_color": hex(self.style.plate_color),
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
        if let Some(n) = v.get("size").and_then(Value::as_f64) {
            t.size = (n as f32).clamp(4.0, 2000.0);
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
        for (k, field) in [
            ("outline", &mut t.style.outline),
            ("shadow", &mut t.style.shadow),
            ("plate", &mut t.style.plate),
        ] {
            if let Some(n) = v.get(k).and_then(Value::as_f64) {
                *field = n
                    .clamp(0.0, if k == "outline" { 30.0 } else { 100.0 })
                    .round() as u8;
            }
        }
        for (k, field) in [
            ("outline_color", &mut t.style.outline_color),
            ("plate_color", &mut t.style.plate_color),
        ] {
            if let Some(c) = v.get(k).and_then(Value::as_str) {
                *field = parse_hex(c).ok_or_else(|| format!("{k}: `{c}` is not #rrggbb"))?;
            }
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
    let faces = Faces::new(font.clone());
    let laid: Vec<(Vec<Placed>, f32)> = lines.iter().map(|l| lay_out(&faces, px, l)).collect();
    let box_w = laid.iter().map(|l| l.1).fold(0.0, f32::max);
    for (row, (glyphs, width)) in laid.iter().enumerate() {
        let x0 = spec.x as f32
            + match spec.align {
                Align::Left => 0.0,
                Align::Center => (box_w - width) / 2.0,
                Align::Right => box_w - width,
            };
        let base = spec.y as f32 + sf.ascent() + row as f32 * line_h;
        for g in glyphs {
            let f = faces.get(g.face);
            let glyph =
                g.id.with_scale_and_position(px, ab_glyph::point(x0 + g.x, base));
            let Some(o) = f.outline_glyph(glyph) else {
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

/// A glyph to draw: which, in which font (see [`Faces`]), and where along
/// the line.
struct Placed {
    id: ab_glyph::GlyphId,
    face: usize,
    x: f32,
}

/// The fonts a text layer draws with: its own (0), the Arabic one for
/// joined letters (1, #645), then the fallbacks for letters its own font
/// has none of (2 on, #676).
struct Faces<'a> {
    own: FontRef<'a>,
    arabic: Option<FontRef<'static>>,
    more: Vec<FontRef<'static>>,
}

impl<'a> Faces<'a> {
    fn new(own: FontRef<'a>) -> Self {
        Faces {
            own,
            arabic: arabic_font(),
            more: crate::fonts::text_fallbacks(crate::i18n::current())
                .into_iter()
                .filter_map(|b| FontRef::try_from_slice(b).ok())
                .collect(),
        }
    }

    fn get(&self, face: usize) -> &FontRef<'_> {
        match face {
            1 => self.arabic.as_ref().unwrap_or(&self.own),
            0 => &self.own,
            n => self.more.get(n - 2).unwrap_or(&self.own),
        }
    }

    /// The face that draws `ch` when it is not a joined Arabic letter: its
    /// own font, else the first fallback that has it, else its own (a box).
    fn for_char(&self, ch: char) -> usize {
        if ch.is_whitespace() || self.own.glyph_id(ch).0 != 0 {
            return 0;
        }
        self.more
            .iter()
            .position(|f| f.glyph_id(ch).0 != 0)
            .map_or(0, |i| i + 2)
    }
}

/// The Arabic font of the program (desktop) or the one that has arrived
/// (web), for the joined letters of a text layer (#645).
fn arabic_font() -> Option<FontRef<'static>> {
    FontRef::try_from_slice(crate::fonts::Script::Ar.bytes()?).ok()
}

/// One line laid out: Arabic letters joined and the line put in visual order
/// (src/arabic.rs; the letters come from the Arabic font), a letter its own
/// font lacks from a fallback, the rest in its own font; the glyphs with
/// their places, and the line's width.
fn lay_out(faces: &Faces<'_>, px: f32, line: &str) -> (Vec<Placed>, f32) {
    let arabic = faces.arabic.is_some();
    let shaped;
    // (#645: Hebrew is put in visual order too; it has no joined forms.)
    let text = if (arabic && crate::arabic::needs_shaping(line))
        || crate::arabic::needs_reordering(line) && !crate::arabic::needs_shaping(line)
    {
        // UX-418: the line's direction is that of its first strong letter.
        shaped = crate::arabic::shape_paragraph(line);
        shaped.as_str()
    } else {
        line
    };
    let (mut x, mut prev, mut out) = (0.0f32, None::<(usize, ab_glyph::GlyphId)>, Vec::new());
    for ch in text.chars() {
        // #645: the joiners and direction marks are no glyph and no space.
        if invisible(ch) {
            continue;
        }
        let joined = arabic
            && (('\u{F0000}'..='\u{F03FF}').contains(&ch)
                || crate::arabic::needs_shaping(&ch.to_string()));
        let face = if joined { 1 } else { faces.for_char(ch) };
        let f = faces.get(face).as_scaled(PxScale::from(px));
        let id = f.glyph_id(ch);
        if let Some((pf, p)) = prev
            && pf == face
        {
            x += f.kern(p, id);
        }
        out.push(Placed { id, face, x });
        x += f.h_advance(id);
        prev = Some((face, id));
    }
    (out, x)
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
    let px = spec.size.clamp(4.0, 2000.0);
    let faces = Faces::new(font.clone());
    let w = lines
        .iter()
        .map(|l| lay_out(&faces, px, l).1)
        .fold(0.0, f32::max);
    let h = sf.height() + (lines.len().max(1) - 1) as f32 * line_h;
    (spec.x, spec.y, w.ceil() as i32, h.ceil() as i32)
}

/// A text layer's pixels: its color, shown where the text is; with a style,
/// the plate, shadow and outline under it, in their own colors.
pub fn render(spec: &TextSpec, w: usize, h: usize) -> (Image, Mask) {
    let cover = coverage(spec, w, h);
    if spec.style.is_plain() {
        return (Image::new(w, h, spec.color), cover);
    }
    render_styled(spec, w, h, cover)
}

/// Distance in pixels from each pixel to the nearest pixel of `inside`
/// (0 inside), by a two-pass chamfer; capped at `cap`.
fn distance_to(inside: &[bool], w: usize, h: usize, cap: f32) -> Vec<f32> {
    let far = cap + 2.0;
    let mut d: Vec<f32> = inside.iter().map(|&i| if i { 0.0 } else { far }).collect();
    let at = |d: &Vec<f32>, x: isize, y: isize| -> f32 {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            far
        } else {
            d[y as usize * w + x as usize]
        }
    };
    for y in 0..h as isize {
        for x in 0..w as isize {
            let i = y as usize * w + x as usize;
            let v = d[i]
                .min(at(&d, x - 1, y) + 1.0)
                .min(at(&d, x, y - 1) + 1.0)
                .min(at(&d, x - 1, y - 1) + 1.414)
                .min(at(&d, x + 1, y - 1) + 1.414);
            d[i] = v;
        }
    }
    for y in (0..h as isize).rev() {
        for x in (0..w as isize).rev() {
            let i = y as usize * w + x as usize;
            let v = d[i]
                .min(at(&d, x + 1, y) + 1.0)
                .min(at(&d, x, y + 1) + 1.0)
                .min(at(&d, x + 1, y + 1) + 1.414)
                .min(at(&d, x - 1, y + 1) + 1.414);
            d[i] = v;
        }
    }
    d
}

fn render_styled(spec: &TextSpec, w: usize, h: usize, cover: Mask) -> (Image, Mask) {
    let st = spec.style;
    let px = spec.size.clamp(4.0, 2000.0);
    let (bx, by, bw, bh) = bounds(spec);
    let pad = (px * 0.3).round() as i32;
    let reach = (px * st.outline as f32 / 100.0).ceil() as i32 + (px / 6.0).ceil() as i32 + pad + 2;
    // The work area: the text's box and what is drawn around it.
    let x0 = (bx - reach).max(0) as usize;
    let y0 = (by - reach).max(0) as usize;
    let x1 = ((bx + bw + reach).max(0) as usize).min(w);
    let y1 = ((by + bh + reach).max(0) as usize).min(h);
    let (aw, ah) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    // Premultiplied color and coverage of the result, over nothing.
    let mut rgb = vec![[0.0f32; 3]; w * h];
    let mut alpha = vec![0.0f32; w * h];
    let over = |rgb: &mut Vec<[f32; 3]>, alpha: &mut Vec<f32>, i: usize, c: [u8; 3], a: f32| {
        if a <= 0.0 {
            return;
        }
        let k = 1.0 - a;
        for ch in 0..3 {
            rgb[i][ch] = rgb[i][ch] * k + c[ch] as f32 * a;
        }
        alpha[i] = alpha[i] * k + a;
    };
    if aw > 0 && ah > 0 {
        let local = |x: usize, y: usize| (y - y0) * aw + (x - x0);
        // The plate: a rounded box around the text.
        if st.plate > 0 {
            let (rx0, ry0) = (bx as f32 - pad as f32, by as f32 - pad as f32 * 0.6);
            let (rx1, ry1) = (
                (bx + bw) as f32 + pad as f32,
                (by + bh) as f32 + pad as f32 * 0.6,
            );
            let r = ((ry1 - ry0) * 0.28).min(px * 0.6);
            let strength = st.plate as f32 / 100.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                    // Signed distance to a rounded rectangle.
                    let (hx, hy) = ((rx1 - rx0) / 2.0 - r, (ry1 - ry0) / 2.0 - r);
                    let (qx, qy) = (
                        (cx - (rx0 + rx1) / 2.0).abs() - hx,
                        (cy - (ry0 + ry1) / 2.0).abs() - hy,
                    );
                    let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt()
                        + qx.max(qy).min(0.0)
                        - r;
                    let a = (0.5 - dist).clamp(0.0, 1.0) * strength;
                    over(&mut rgb, &mut alpha, y * w + x, st.plate_color, a);
                }
            }
        }
        // The shadow: the letters moved down and right, softened.
        if st.shadow > 0 {
            let off = (px / 14.0).round().max(1.0) as isize;
            let soft = (px / 24.0).round().max(1.0) as isize;
            let mut sh = vec![0.0f32; aw * ah];
            for y in y0..y1 {
                for x in x0..x1 {
                    let (sx, sy) = (x as isize - off, y as isize - off);
                    if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                        sh[local(x, y)] = cover.data[sy as usize * w + sx as usize] as f32 / 255.0;
                    }
                }
            }
            // A box blur, there and back, on rows and columns.
            for _ in 0..2 {
                let src = sh.clone();
                for y in 0..ah {
                    for x in 0..aw {
                        let (lo, hi) = (
                            x.saturating_sub(soft as usize),
                            (x + soft as usize).min(aw - 1),
                        );
                        let sum: f32 = (lo..=hi).map(|k| src[y * aw + k]).sum();
                        sh[y * aw + x] = sum / (hi - lo + 1) as f32;
                    }
                }
                let src = sh.clone();
                for y in 0..ah {
                    let (lo, hi) = (
                        y.saturating_sub(soft as usize),
                        (y + soft as usize).min(ah - 1),
                    );
                    for x in 0..aw {
                        let sum: f32 = (lo..=hi).map(|k| src[k * aw + x]).sum();
                        sh[y * aw + x] = sum / (hi - lo + 1) as f32;
                    }
                }
            }
            let strength = st.shadow as f32 / 100.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    over(
                        &mut rgb,
                        &mut alpha,
                        y * w + x,
                        [0, 0, 0],
                        sh[local(x, y)] * strength,
                    );
                }
            }
        }
        // The outline: everything within its width of a letter.
        if st.outline > 0 {
            let width = px * st.outline as f32 / 100.0;
            let inside: Vec<bool> = (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .map(|(x, y)| cover.data[y * w + x] >= 128)
                .collect();
            let dist = distance_to(&inside, aw, ah, width);
            for y in y0..y1 {
                for x in x0..x1 {
                    let a = (width + 0.5 - dist[local(x, y)]).clamp(0.0, 1.0);
                    over(&mut rgb, &mut alpha, y * w + x, st.outline_color, a);
                }
            }
        }
    }
    // The letters on top.
    for (i, &c) in cover.data.iter().enumerate() {
        over(&mut rgb, &mut alpha, i, spec.color, c as f32 / 255.0);
    }
    let mut img = Image::new(w, h, [0, 0, 0]);
    let mut out = Mask::empty(w, h);
    for i in 0..w * h {
        let a = alpha[i];
        if a > 0.0 {
            for ch in 0..3 {
                img.px[i][ch] = (rgb[i][ch] / a).round().clamp(0.0, 255.0) as u8;
            }
            out.data[i] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    (img, out)
}

/// Rasterize `text` (may contain newlines) at `px` pixels per em into a
/// tight binary mask. Returns `None` for empty text or an unusable font.
/// UX-90: the letters of `text` the font `name` cannot draw (they
/// would show as empty boxes), each once, in order.
/// #645: a character with no glyph of its own: the zero-width non-joiner
/// and joiner (Persian writes the non-joiner inside words, "می‌خواهم"), the
/// direction marks, the word joiner, the byte-order mark.
fn invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{061C}' | '\u{FEFF}' | '\u{202A}'..='\u{202E}'
    )
}

pub fn missing_letters(text: &str, name: &str) -> Vec<char> {
    let data = font_for(name);
    let Ok(font) = FontRef::try_from_slice(&data) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let faces = Faces::new(font);
    for ch in text.chars() {
        // (#645: Arabic letters are joined and drawn from the Arabic font;
        // #676: one the font lacks may be in a fallback.)
        let arabic = faces.arabic.is_some() && crate::arabic::needs_shaping(&ch.to_string());
        let drawn = arabic || faces.get(faces.for_char(ch)).glyph_id(ch).0 != 0;
        if !ch.is_whitespace() && !invisible(ch) && !drawn && !out.contains(&ch) {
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
        // (Japanese comes from the program's own font now, #676.)
        // (Thai: no font in the program has it.)
        let m = missing_letters("Hi กขคก ข", "");
        assert_eq!(m, vec!['ก', 'ข', 'ค'], "each once, in order");
        assert!(missing_letters("   \n", "").is_empty());
    }

    /// #676: letters the chosen font lacks come from the program's own
    /// script fonts: Chinese and Japanese in the default (Latin) font are
    /// drawn, not boxes, and are not named as missing; Hebrew, which no
    /// font of the program has, still is.
    #[test]
    fn letters_the_font_lacks_come_from_the_programs_script_fonts() {
        let data = font_for("");
        let faces = Faces::new(FontRef::try_from_slice(&data).unwrap());
        for line in ["你好 世界", "こんにちは 写真", "Pixtorium 照片 2026", "→ ✓"]
        {
            let (placed, w) = lay_out(&faces, 40.0, line);
            let boxes = placed
                .iter()
                .zip(line.chars())
                .filter(|(p, c)| !c.is_whitespace() && p.id.0 == 0)
                .count();
            assert_eq!(boxes, 0, "{line}");
            assert!(w > 0.0);
            assert!(missing_letters(line, "").is_empty(), "{line}");
        }
        let spec = TextSpec {
            text: "你好".into(),
            size: 40.0,
            x: 4,
            y: 4,
            ..TextSpec::default()
        };
        let m = coverage(&spec, 120, 60);
        assert!(m.data.iter().filter(|&&v| v > 128).count() > 100, "inked");
        assert_eq!(missing_letters("กขค", ""), vec!['ก', 'ข', 'ค']);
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
        assert_eq!(
            TextSpec {
                text: "\nA very long headline for the summer sale".into(),
                ..spec
            }
            .title(),
            "A very long headline for the …"
        );
    }

    fn styled(style: Style) -> TextSpec {
        TextSpec {
            text: "Hello".into(),
            size: 60.0,
            color: [255, 255, 255],
            x: 40,
            y: 40,
            style,
            ..TextSpec::default()
        }
    }

    /// UX-298: plain text is as it was; each part of a style adds what it names.
    #[test]
    fn a_style_adds_an_outline_a_shadow_and_a_plate() {
        let (w, h) = (400, 200);
        let (plain_img, plain) = render(&styled(Style::default()), w, h);
        assert!(
            plain_img.px.iter().all(|p| *p == [255, 255, 255]),
            "plain: one color"
        );
        let on = |m: &Mask| m.data.iter().filter(|&&a| a > 0).count();

        // An outline: black around white letters, more covered than plain.
        let outline = Style {
            outline: 10,
            outline_color: [0, 0, 0],
            ..Style::default()
        };
        let (img, m) = render(&styled(outline), w, h);
        assert!(
            on(&m) > on(&plain) * 3 / 2,
            "{} against {}",
            on(&m),
            on(&plain)
        );
        assert!(
            img.px
                .iter()
                .zip(&m.data)
                .any(|(p, &a)| a > 250 && *p == [0, 0, 0])
        );
        assert!(
            img.px
                .iter()
                .zip(&m.data)
                .any(|(p, &a)| a > 250 && *p == [255, 255, 255])
        );

        // A shadow: dark, partly clear, lower right of the letters.
        let shadow = Style {
            shadow: 100,
            ..Style::default()
        };
        let (img, m) = render(&styled(shadow), w, h);
        assert!(on(&m) > on(&plain));
        assert!(
            img.px
                .iter()
                .zip(&m.data)
                .any(|(p, &a)| a > 60 && p[0] < 40)
        );

        // A plate: a box of its color around the whole text.
        let plate = Style {
            plate: 100,
            plate_color: [200, 30, 30],
            ..Style::default()
        };
        let (img, m) = render(&styled(plate), w, h);
        let (bx, by, _, bh) = bounds(&styled(plate));
        assert_eq!(
            m.data[(by + bh / 2) as usize * w + (bx - 6) as usize],
            255,
            "the plate reaches past the letters"
        );
        assert_eq!(
            img.px[(by + 2) as usize * w + (bx - 6) as usize],
            [200, 30, 30]
        );
        assert_eq!(m.data[5 * w + 5], 0, "and stops near them");
    }

    #[test]
    fn a_style_is_kept_in_json_and_edited_by_name() {
        let base = styled(Style::default());
        let v = serde_json::json!({
            "text": "Hi", "outline": 12, "outline_color": "#112233",
            "shadow": 33, "plate": 80, "plate_color": "#ffeedd"
        });
        let t = TextSpec::from_json(&v, &base).unwrap();
        assert_eq!(
            t.style,
            Style {
                outline: 12,
                outline_color: [17, 34, 51],
                shadow: 33,
                plate: 80,
                plate_color: [255, 238, 221]
            }
        );
        // Naming only one part keeps the others.
        let t2 = TextSpec::from_json(&serde_json::json!({"shadow": 5}), &t).unwrap();
        assert_eq!(
            (t2.style.shadow, t2.style.outline, t2.style.plate),
            (5, 12, 80)
        );
        // The JSON a layer reports reads back the same.
        assert_eq!(
            TextSpec::from_json(&t.to_json(), &TextSpec::default())
                .unwrap()
                .style,
            t.style
        );
        // Out of range is cut, a bad color refused.
        let big =
            TextSpec::from_json(&serde_json::json!({"outline": 500, "shadow": 900}), &t).unwrap();
        assert_eq!((big.style.outline, big.style.shadow), (30, 100));
        assert!(TextSpec::from_json(&serde_json::json!({"plate_color": "red"}), &t).is_err());
    }

    /// UX-298: a ready-made style shows for any text color: its outline and
    /// plate are the opposite of the text.
    #[test]
    fn a_ready_made_style_contrasts_with_the_text_color() {
        for (k, (_, base)) in Style::READY.iter().enumerate() {
            for (text, against) in [
                ([0, 0, 0], [255, 255, 255]),
                ([30, 40, 90], [255, 255, 255]),
                ([255, 255, 255], [0, 0, 0]),
                ([240, 220, 120], [0, 0, 0]),
            ] {
                let s = Style::ready_for(k, text);
                assert_eq!(
                    (s.outline, s.shadow, s.plate),
                    (base.outline, base.shadow, base.plate),
                    "{k}: the amounts are the style's"
                );
                assert_eq!(s.outline_color, against, "{k} {text:?}");
                assert_eq!(s.plate_color, against, "{k} {text:?}");
            }
        }
        // Each is still a distinct, non-plain style (the plain one stays plain).
        assert!(Style::ready_for(0, [0, 0, 0]).is_plain());
        assert!(!Style::ready_for(1, [0, 0, 0]).is_plain());
    }

    #[test]
    fn the_ready_made_styles_are_distinct() {
        let kinds: Vec<_> = Style::READY.iter().map(|(_, s)| *s).collect();
        for (i, a) in kinds.iter().enumerate() {
            for b in &kinds[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert!(Style::READY[0].1.is_plain());
        assert!(Style::READY[1..].iter().all(|(_, s)| !s.is_plain()));
    }

    /// #645: Arabic in a text layer is joined and runs right to left: a word
    /// of letters that join on both sides is one connected stroke, narrower
    /// than the same letters drawn apart; Latin words inside it keep their own
    /// order; none of it is a row of empty boxes.
    #[test]
    fn arabic_text_is_joined_and_in_visual_order() {
        let spec = |text: &str| TextSpec {
            text: text.into(),
            size: 64.0,
            x: 10,
            y: 10,
            ..TextSpec::default()
        };
        let ink = |t: &str| {
            let m = coverage(&spec(t), 700, 140);
            let cols: Vec<bool> = (0..700)
                .map(|x| (0..140).any(|y| m.data[y * 700 + x] > 64))
                .collect();
            cols
        };
        let cols = ink("بسم");
        let (first, last) = (
            cols.iter().position(|&c| c).expect("ink"),
            cols.iter().rposition(|&c| c).unwrap(),
        );
        assert!(
            cols[first..=last].iter().all(|&c| c),
            "the joined letters are one stroke with no empty column"
        );
        // Drawn apart (isolated forms) the three letters are wider.
        let apart = bounds(&spec("ب س م")).2;
        assert!(bounds(&spec("بسم")).2 < apart, "{apart}");
        // A Latin word in an Arabic sentence stays left of it (right-to-left
        // paragraph): the first ink is Latin, so it starts at the left edge.
        let mixed = ink("بسم abc");
        let abc = ink("abc");
        let lm = mixed.iter().position(|&c| c).unwrap();
        let la = abc.iter().position(|&c| c).unwrap();
        assert_eq!(lm, la, "abc keeps its place at the left");
        // The letters are all drawable: none is reported missing.
        assert!(missing_letters("بسم", "").is_empty());
        // UX-418: a line that starts with Latin is left to right: "abc" is
        // drawn first, as it is alone, and the Arabic after it.
        let latin_first = ink("abc بسم");
        let end = abc.iter().rposition(|&c| c).unwrap();
        assert_eq!(
            latin_first[..=end],
            abc[..=end],
            "abc at the left, as alone"
        );
        assert!(
            latin_first[end + 1..].iter().any(|&c| c),
            "the Arabic word right of it"
        );
    }

    /// #645: Persian in a text layer: its own letters (pe, tcheh, jeh,
    /// keheh, gaf, farsi yeh) are drawn and join, and the zero-width
    /// non-joiner inside a word ("می‌خواهم") keeps the letters apart there
    /// without a box of its own.
    #[test]
    fn persian_letters_are_drawn_and_joined() {
        let spec = |text: &str| TextSpec {
            text: text.into(),
            size: 64.0,
            x: 10,
            y: 10,
            ..TextSpec::default()
        };
        for word in ["پچژکگی", "می\u{200C}خواهم", "گچ پژوهش"] {
            assert!(
                missing_letters(word, "").is_empty(),
                "{word}: {:?}",
                missing_letters(word, "")
            );
        }
        // پگچ joins on both sides: one stroke, narrower than drawn apart.
        assert!(bounds(&spec("پگپ")).2 < bounds(&spec("پ گ پ")).2);
        // The non-joiner is no glyph: as wide as the two halves side by side.
        let with = bounds(&spec("می\u{200C}خواهم")).2;
        let halves = bounds(&spec("میخواهم")).2;
        assert!(with >= halves, "{with} vs {halves}");
    }

    /// #645: Hebrew in a text layer is drawn (from the program's Hebrew
    /// font) and runs right to left; a Latin word in a Hebrew line stays at
    /// its left end, and a line that starts in Latin keeps it at the left.
    #[test]
    fn hebrew_is_drawn_right_to_left() {
        let spec = |text: &str| TextSpec {
            text: text.into(),
            size: 64.0,
            x: 10,
            y: 10,
            ..TextSpec::default()
        };
        assert!(
            missing_letters("שלום עולם", "").is_empty(),
            "{:?}",
            missing_letters("שלום עולם", "")
        );
        let ink = |t: &str| {
            let m = coverage(&spec(t), 700, 140);
            (0..700)
                .map(|x| (0..140).any(|y| m.data[y * 700 + x] > 64))
                .collect::<Vec<bool>>()
        };
        let abc = ink("abc");
        let end = abc.iter().rposition(|&c| c).unwrap();
        // Hebrew first: right to left, "abc" drawn at the left end.
        assert_eq!(ink("שלום abc")[..=end], abc[..=end]);
        assert_eq!(ink("abc שלום")[..=end], abc[..=end]);
        // The word itself is drawn in reverse of its typed order.
        assert_eq!(crate::arabic::shape_paragraph("שלום"), "םולש");
    }
}
