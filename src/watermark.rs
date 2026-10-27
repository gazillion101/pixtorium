//! A watermark: a line of text (a name, a web address, ©) put in a corner of
//! the copy that is exported, so a picture shared or sold carries who it is
//! from. It is set once and used by File › Export and Batch convert; the
//! picture itself is not changed (docs/requirements/usability.md, UX-296).

use std::sync::{Mutex, OnceLock};

use crate::core::{Image, Mask};
use crate::text::{self, TextSpec};

/// Where in the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Corner {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
    Center,
}

impl Corner {
    pub const ALL: [Corner; 5] = [
        Corner::BottomRight,
        Corner::BottomLeft,
        Corner::TopRight,
        Corner::TopLeft,
        Corner::Center,
    ];

    /// The name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Corner::BottomRight => "bottom-right",
            Corner::BottomLeft => "bottom-left",
            Corner::TopRight => "top-right",
            Corner::TopLeft => "top-left",
            Corner::Center => "center",
        }
    }

    /// The English name shown (translated where it is drawn).
    pub fn title(self) -> &'static str {
        match self {
            Corner::BottomRight => crate::i18n::n_("Bottom right"),
            Corner::BottomLeft => crate::i18n::n_("Bottom left"),
            Corner::TopRight => crate::i18n::n_("Top right"),
            Corner::TopLeft => crate::i18n::n_("Top left"),
            Corner::Center => crate::i18n::n_("Center"),
        }
    }

    pub fn from_key(s: &str) -> Option<Corner> {
        Corner::ALL.into_iter().find(|c| c.key() == s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Watermark {
    pub text: String,
    pub corner: Corner,
    /// The letters' height as a percent of the picture's shorter side, so
    /// it looks alike on a phone photo and a poster.
    pub size: u8,
    /// How strong, percent.
    pub opacity: u8,
    /// Dark letters (on a light picture) instead of white.
    pub dark: bool,
}

impl Default for Watermark {
    fn default() -> Self {
        Watermark {
            text: String::new(),
            corner: Corner::BottomRight,
            size: 4,
            opacity: 70,
            dark: false,
        }
    }
}

static CURRENT: OnceLock<Mutex<Watermark>> = OnceLock::new();

fn cell() -> &'static Mutex<Watermark> {
    CURRENT.get_or_init(Default::default)
}

/// The watermark exports add (set from the settings before an export runs,
/// which may be on another thread).
pub fn current() -> Watermark {
    cell().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set(w: Watermark) {
    *cell().lock().unwrap_or_else(|e| e.into_inner()) = w;
}

/// The text's box on a `w` × `h` picture: its top-left corner and the
/// letters' size in pixels.
fn placed(wm: &Watermark, w: usize, h: usize) -> (TextSpec, i32) {
    let short = w.min(h) as f32;
    let px = (short * wm.size.clamp(1, 40) as f32 / 100.0).max(8.0);
    let mut spec = TextSpec {
        text: wm.text.clone(),
        size: px,
        ..TextSpec::default()
    };
    let (_, _, bw, bh) = text::bounds(&spec);
    let margin = (px * 0.6).round() as i32;
    let (w, h) = (w as i32, h as i32);
    let (x, y) = match wm.corner {
        Corner::BottomRight => (w - margin - bw, h - margin - bh),
        Corner::BottomLeft => (margin, h - margin - bh),
        Corner::TopRight => (w - margin - bw, margin),
        Corner::TopLeft => (margin, margin),
        Corner::Center => ((w - bw) / 2, (h - bh) / 2),
    };
    spec.x = x.max(0);
    spec.y = y.max(0);
    (spec, margin)
}

/// Puts the watermark on `rgb`; `alpha` (where the picture has some) is
/// raised under the letters so they show on a transparent picture too.
/// Nothing is done for no text or no strength.
pub fn apply(rgb: &mut Image, alpha: &mut Mask, wm: &Watermark) {
    if wm.text.trim().is_empty() || wm.opacity == 0 || rgb.w == 0 || rgb.h == 0 {
        return;
    }
    let (spec, _) = placed(wm, rgb.w, rgb.h);
    let strength = wm.opacity.min(100) as f32 / 100.0;
    let (ink, shade) = if wm.dark {
        ([20u8, 20, 20], [255u8, 255, 255])
    } else {
        ([255u8, 255, 255], [0u8, 0, 0])
    };
    // A soft shade just below and beside the letters keeps them readable
    // on any picture.
    let off = (spec.size / 18.0).round().max(1.0) as i32;
    let shadow = text::coverage(
        &TextSpec {
            x: spec.x + off,
            y: spec.y + off,
            ..spec.clone()
        },
        rgb.w,
        rgb.h,
    );
    let letters = text::coverage(&spec, rgb.w, rgb.h);
    let mut put = |cover: &Mask, color: [u8; 3], k: f32| {
        for (i, &c) in cover.data.iter().enumerate() {
            if c == 0 {
                continue;
            }
            let a = c as f32 / 255.0 * strength * k;
            let p = &mut rgb.px[i];
            for ch in 0..3 {
                p[ch] = (p[ch] as f32 * (1.0 - a) + color[ch] as f32 * a).round() as u8;
            }
            if i < alpha.data.len() {
                alpha.data[i] = alpha.data[i].max((a * 255.0).round() as u8);
            }
        }
    };
    put(&shadow, shade, 0.45);
    put(&letters, ink, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(text: &str, corner: Corner) -> Watermark {
        Watermark {
            text: text.into(),
            corner,
            ..Watermark::default()
        }
    }

    fn changed(a: &Image, b: &Image) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        for y in 0..a.h {
            for x in 0..a.w {
                if a.get(x, y) != b.get(x, y) {
                    v.push((x, y));
                }
            }
        }
        v
    }

    fn run(wm: &Watermark, w: usize, h: usize) -> (Image, Image) {
        let base = Image::new(w, h, [90, 120, 150]);
        let mut out = base.clone();
        let mut alpha = Mask::full(w, h);
        apply(&mut out, &mut alpha, wm);
        (base, out)
    }

    #[test]
    fn the_text_lands_in_its_corner_and_nowhere_else() {
        for (corner, right, bottom) in [
            (Corner::BottomRight, true, true),
            (Corner::BottomLeft, false, true),
            (Corner::TopRight, true, false),
            (Corner::TopLeft, false, false),
        ] {
            let (a, b) = run(&mark("© Igor", corner), 600, 400);
            let px = changed(&a, &b);
            assert!(px.len() > 50, "{corner:?}: {} pixels", px.len());
            for (x, y) in px {
                assert_eq!(x > 300, right, "{corner:?} {x},{y}");
                assert_eq!(y > 200, bottom, "{corner:?} {x},{y}");
            }
        }
        let (a, b) = run(&mark("© Igor", Corner::Center), 600, 400);
        let px = changed(&a, &b);
        assert!(
            px.iter()
                .all(|&(x, y)| (150..450).contains(&x) && (150..250).contains(&y))
        );
    }

    #[test]
    fn no_text_or_no_strength_changes_nothing() {
        let (a, b) = run(&mark("  ", Corner::BottomRight), 200, 100);
        assert!(changed(&a, &b).is_empty());
        let wm = Watermark {
            opacity: 0,
            ..mark("x", Corner::BottomRight)
        };
        let (a, b) = run(&wm, 200, 100);
        assert!(changed(&a, &b).is_empty());
    }

    #[test]
    fn the_letters_scale_with_the_picture_and_stay_inside_it() {
        let (a, b) = run(&mark("www.example.com", Corner::BottomRight), 300, 200);
        let small = changed(&a, &b).len();
        let (a, b) = run(&mark("www.example.com", Corner::BottomRight), 1200, 800);
        let big = changed(&a, &b).len();
        assert!(big > small * 8, "{small} then {big}");
        // A long line on a small picture is kept on it, from the corner.
        let (a, b) = run(&mark(&"W".repeat(60), Corner::BottomRight), 120, 80);
        assert!(!changed(&a, &b).is_empty());
    }

    #[test]
    fn dark_letters_are_dark_and_white_ones_light() {
        let light = Image::new(300, 200, [128, 128, 128]);
        let take = |dark: bool| {
            let mut out = light.clone();
            let mut alpha = Mask::full(300, 200);
            apply(
                &mut out,
                &mut alpha,
                &Watermark {
                    dark,
                    opacity: 100,
                    size: 20,
                    ..mark("MMMM", Corner::Center)
                },
            );
            let all = out.px.iter().map(|p| p[0] as u32);
            if dark {
                all.min().unwrap()
            } else {
                all.max().unwrap()
            }
        };
        assert_eq!(take(false), 255, "white letters lighten");
        assert!(take(true) <= 40, "dark letters darken");
    }

    #[test]
    fn a_transparent_picture_shows_the_letters() {
        let mut rgb = Image::new(300, 200, [0, 0, 0]);
        let mut alpha = Mask::empty(300, 200);
        let wm = Watermark {
            size: 20,
            ..mark("MMMM", Corner::Center)
        };
        apply(&mut rgb, &mut alpha, &wm);
        assert!(alpha.data.iter().any(|&a| a > 150));
        assert!(alpha.data.contains(&0));
    }

    #[test]
    fn the_settings_key_round_trips() {
        for c in Corner::ALL {
            assert_eq!(Corner::from_key(c.key()), Some(c));
        }
        assert_eq!(Corner::from_key("nowhere"), None);
    }
}
