//! Starting layouts (#618, UX-389): a banner, a product card, a post and a
//! flyer as a new picture of ordinary layers (the words are text layers that
//! stay editable, the logo is a layer of its own), in the person's Brand: an
//! accent color, a text color, a font and a logo.

use crate::core::{Image, Mask, Rgb};
use crate::engine::layers::Stack;
use crate::i18n::tr;
use crate::text::{Align, TextSpec};

/// The person's brand: kept in the settings and used by every layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Brand {
    /// The color of the big areas.
    pub accent: Rgb,
    /// The color of the words on the accent.
    pub text: Rgb,
    /// A font's name (empty: the default).
    pub font: String,
    /// A picture with the logo (a file path; empty: none).
    pub logo: String,
}

impl Default for Brand {
    fn default() -> Self {
        Brand {
            accent: [30, 90, 200],
            text: [255, 255, 255],
            font: String::new(),
            logo: String::new(),
        }
    }
}

/// The layouts: name and size.
pub const LAYOUTS: [(&str, usize, usize); 7] = [
    (crate::i18n::n_("Sale banner"), 1200, 628),
    (crate::i18n::n_("Product card"), 1080, 1080),
    (crate::i18n::n_("Social post"), 1080, 1350),
    (crate::i18n::n_("Flyer"), 1240, 1754),
    (crate::i18n::n_("Invitation"), 1080, 1528),
    (crate::i18n::n_("YouTube thumbnail"), 1280, 720),
    (crate::i18n::n_("Story promo"), 1080, 1920),
];

/// The dark of words on a light page.
const INK: Rgb = [32, 32, 36];
const PAGE: Rgb = [247, 247, 244];

fn fill(img: &mut Image, x: usize, y: usize, w: usize, h: usize, c: Rgb) {
    for yy in y..(y + h).min(img.h) {
        for xx in x..(x + w).min(img.w) {
            img.set(xx, yy, c);
        }
    }
}

/// `stack` with a line of words centered across the canvas at height `y`.
fn centered(stack: &mut Stack, brand: &Brand, text: &str, size: f32, color: Rgb, y: i32) {
    let mut spec = TextSpec {
        text: text.to_string(),
        font: brand.font.clone(),
        size,
        color,
        x: 0,
        y,
        align: Align::Center,
        ..TextSpec::default()
    };
    let (_, _, w, _) = crate::text::bounds(&spec);
    spec.x = ((stack.w as i32 - w) / 2).max(0);
    stack.new_text(spec);
}

/// The layout `which` (a place in [`LAYOUTS`]) in `brand`; `logo` is the
/// brand's picture, placed in a corner when there is one.
pub fn compose(which: usize, brand: &Brand, logo: Option<&Image>) -> Stack {
    compose_logo(which, brand, logo.map(|l| (l, None)))
}

/// [`compose`] with a logo that may have clear areas (its coverage): a
/// transparent PNG or an SVG keeps them, so the page shows through.
pub fn compose_logo(which: usize, brand: &Brand, logo: Option<(&Image, Option<&Mask>)>) -> Stack {
    let (_, w, h) = {
        let l = LAYOUTS[which.min(LAYOUTS.len() - 1)];
        (l.0, l.1, l.2)
    };
    let mut page = Image::new(w, h, PAGE);
    let (a, t) = (brand.accent, brand.text);
    let (wf, hf) = (w as f32, h as f32);
    match which {
        // A banner: the accent all over, a big word and its line.
        0 => fill(&mut page, 0, 0, w, h, a),
        // A card: the accent in a band at the bottom (the price on it).
        1 => fill(&mut page, 0, h * 3 / 4, w, h / 4, a),
        // A post: the accent all over.
        2 => fill(&mut page, 0, 0, w, h, a),
        // A flyer: the accent in a header.
        3 => fill(&mut page, 0, 0, w, h * 3 / 10, a),
        // An invitation: a frame of the accent around a light page.
        4 => {
            fill(&mut page, 0, 0, w, h, a);
            let m = w / 18;
            fill(&mut page, m, m, w - 2 * m, h - 2 * m, PAGE);
        }
        // A thumbnail: the accent all over, a light tag under the title.
        5 => {
            fill(&mut page, 0, 0, w, h, a);
            fill(&mut page, w / 16, h * 68 / 100, w * 3 / 10, h / 8, PAGE);
        }
        // A story: the accent in the top three fifths.
        _ => fill(&mut page, 0, 0, w, h * 3 / 5, a),
    }
    let mut s = Stack::new(page);
    match which {
        0 => {
            centered(&mut s, brand, tr("SALE"), hf * 0.30, t, (hf * 0.14) as i32);
            centered(
                &mut s,
                brand,
                tr("Up to 50% off"),
                hf * 0.10,
                t,
                (hf * 0.52) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("This weekend only"),
                hf * 0.06,
                t,
                (hf * 0.72) as i32,
            );
        }
        1 => {
            centered(
                &mut s,
                brand,
                tr("Product name"),
                hf * 0.07,
                INK,
                (hf * 0.55) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("A short description"),
                hf * 0.04,
                INK,
                (hf * 0.645) as i32,
            );
            centered(&mut s, brand, tr("$19"), hf * 0.10, t, (hf * 0.82) as i32);
        }
        2 => {
            centered(
                &mut s,
                brand,
                tr("Your headline here"),
                wf * 0.09,
                t,
                (hf * 0.38) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("Add a line about it"),
                wf * 0.045,
                t,
                (hf * 0.52) as i32,
            );
        }
        4 => {
            centered(
                &mut s,
                brand,
                tr("You are invited"),
                wf * 0.10,
                a,
                (hf * 0.14) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("Event title"),
                wf * 0.075,
                INK,
                (hf * 0.34) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("Date and place"),
                wf * 0.045,
                INK,
                (hf * 0.52) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("Details"),
                wf * 0.035,
                INK,
                (hf * 0.62) as i32,
            );
        }
        5 => {
            let mut title = TextSpec {
                text: tr("Your video title").to_string(),
                font: brand.font.clone(),
                size: hf * 0.17,
                color: t,
                x: (wf / 16.0) as i32,
                y: (hf * 0.20) as i32,
                align: Align::Left,
                ..TextSpec::default()
            };
            // Shrunk to fit the width, as long titles go.
            let (_, _, tw, _) = crate::text::bounds(&title);
            if tw as f32 > wf * 0.88 {
                title.size *= wf * 0.88 / tw as f32;
            }
            s.new_text(title);
            s.new_text(TextSpec {
                text: tr("Episode 1").to_string(),
                font: brand.font.clone(),
                size: hf * 0.07,
                color: INK,
                x: (wf / 16.0 + wf * 0.02) as i32,
                y: (hf * 0.70) as i32,
                align: Align::Left,
                ..TextSpec::default()
            });
        }
        6 => {
            centered(&mut s, brand, tr("NEW"), hf * 0.20, t, (hf * 0.14) as i32);
            centered(
                &mut s,
                brand,
                tr("Tell your story"),
                hf * 0.05,
                t,
                (hf * 0.38) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("Product name"),
                hf * 0.05,
                INK,
                (hf * 0.68) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("Swipe up"),
                hf * 0.035,
                INK,
                (hf * 0.80) as i32,
            );
        }
        _ => {
            centered(
                &mut s,
                brand,
                tr("Event title"),
                wf * 0.09,
                t,
                (hf * 0.09) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("Date and place"),
                wf * 0.045,
                INK,
                (hf * 0.40) as i32,
            );
            centered(
                &mut s,
                brand,
                tr("Details"),
                wf * 0.035,
                INK,
                (hf * 0.48) as i32,
            );
        }
    }
    if let Some((logo, cover)) = logo {
        // An invitation's logo sits inside its frame, not on it.
        let margin = s.w / 24 + if which == 4 { s.w / 18 } else { 0 };
        add_logo(&mut s, logo, cover, margin);
    }
    s
}

/// The logo, at most a fifth of the canvas wide, in its top left corner, on a
/// layer of its own.
fn add_logo(s: &mut Stack, logo: &Image, cover: Option<&Mask>, margin: usize) {
    let k = (s.w as f32 * 0.2 / logo.w as f32)
        .min(s.h as f32 * 0.2 / logo.h as f32)
        .min(1.0);
    let (lw, lh) = (
        ((logo.w as f32 * k) as usize).max(1),
        ((logo.h as f32 * k) as usize).max(1),
    );
    let small = crate::ops::transform::resize(logo, lw, lh);
    // Its clear areas, resampled with it (a mask is a picture of grays).
    let small_cover = cover.map(|m| {
        let gray = Image {
            w: m.w,
            h: m.h,
            px: m.data.iter().map(|&v| [v, v, v]).collect(),
        };
        crate::ops::transform::resize(&gray, lw, lh)
    });
    let mut img = Image::new(s.w, s.h, [0; 3]);
    let mut alpha = Mask::empty(s.w, s.h);
    for y in 0..lh {
        for x in 0..lw {
            let (px, py) = (margin + x, margin + y);
            if px < s.w && py < s.h {
                img.set(px, py, small.get(x, y));
                alpha.data[py * s.w + px] = small_cover.as_ref().map_or(255, |c| c.get(x, y)[0]);
            }
        }
    }
    s.paste_layer(img, alpha);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UX-389: each layout is its size, in the brand's colors, with the words
    /// as text layers that stay editable, and the logo on a layer of its own.
    #[test]
    fn each_layout_is_ordinary_layers_in_the_brand() {
        let brand = Brand {
            accent: [200, 20, 20],
            text: [250, 250, 10],
            ..Brand::default()
        };
        let logo = Image::new(40, 40, [0, 200, 0]);
        for (i, (_, w, h)) in LAYOUTS.iter().enumerate() {
            let s = compose(i, &brand, Some(&logo));
            assert_eq!((s.w, s.h), (*w, *h), "layout {i}");
            let texts = s.layers.iter().filter(|l| l.text.is_some()).count();
            assert!(texts >= 2, "layout {i}: {texts} text layers");
            // Background, the words, the logo.
            assert_eq!(s.layers.len(), 1 + texts + 1, "layout {i}");
            let flat = s.flattened();
            // The accent is somewhere in the brand's color.
            assert!(flat.px.contains(&[200, 20, 20]), "layout {i}");
            // The logo is in the top left (inside an invitation's frame).
            let m = *w / 24 + if i == 4 { *w / 18 } else { 0 };
            assert_eq!(flat.get(m + 2, m + 2), [0, 200, 0], "layout {i}");
            assert!(s.layers.iter().all(|l| !l.lock.all), "nothing is locked");
        }
        // No logo, no extra layer.
        let plain = compose(1, &brand, None);
        assert_eq!(
            plain.layers.len(),
            1 + plain.layers.iter().filter(|l| l.text.is_some()).count()
        );
    }

    /// Logos of any shape (a dot, a hairline, a banner, a huge one) fit every
    /// layout without a panic, and the page keeps its size.
    #[test]
    fn odd_logos_fit_every_layout() {
        let brand = Brand::default();
        for (lw, lh) in [
            (1usize, 1usize),
            (1, 900),
            (4000, 1),
            (3000, 3000),
            (200, 50),
        ] {
            let logo = Image::new(lw, lh, [200, 30, 30]);
            for which in 0..LAYOUTS.len() {
                let s = compose(which, &brand, Some(&logo));
                let (_, w, h) = LAYOUTS[which];
                assert_eq!((s.w, s.h), (w, h), "{which} with a {lw}x{lh} logo");
                let _ = s.flattened();
            }
        }
    }

    /// QA 2026-11-11: a logo with clear areas (a transparent PNG, an SVG) keeps
    /// them: the layout shows through where the logo is clear.
    #[test]
    fn a_logo_keeps_its_clear_areas() {
        let brand = Brand::default();
        let logo = Image::new(40, 40, [0, 200, 0]);
        let mut cover = Mask::empty(40, 40);
        for y in 0..40 {
            for x in 0..20 {
                cover.data[y * 40 + x] = 255;
            }
        }
        let s = compose_logo(0, &brand, Some((&logo, Some(&cover))));
        let layer = s.layers.last().unwrap();
        let crate::engine::layers::Content::Pixels { alpha, .. } = &layer.content else {
            panic!("a pixel layer for the logo");
        };
        let (opaque, clear) = (
            alpha.data.iter().filter(|&&a| a > 200).count(),
            alpha.data.iter().filter(|&&a| a == 0).count(),
        );
        assert!(opaque > 0, "the opaque half is there");
        // The logo's own clear half adds to the clear page around it: the
        // layer is opaque on about half the logo's box, not all of it.
        let boxed = {
            let k = (s.w as f32 * 0.2 / 40.0)
                .min(s.h as f32 * 0.2 / 40.0)
                .min(1.0);
            ((40.0 * k) as usize).pow(2)
        };
        assert!(opaque < boxed * 6 / 10, "{opaque} of {boxed}");
        assert!(clear > 0);
    }
}
