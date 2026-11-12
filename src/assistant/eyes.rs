//! The finding models as the assistant's eyes (docs/requirements/
//! assistant.md, AS-99 to AS-102): the same for every model that answers.
//! A model whose provider refuses pictures is given them in words, and a
//! removal of a thing found by words is checked by finding it again.

use super::provider::Turn;
use crate::core::Rect;

/// AS-99: which finding models are on this computer: Florence-2 with
/// SAM 2.1 (things named in words) and the person parts model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Eyes {
    pub words: bool,
    pub parts: bool,
    /// OM-5: the text model.
    pub text: bool,
}

impl Eyes {
    /// What is downloaded here (nothing in the browser).
    pub fn here() -> Eyes {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::ai::{OBJECTS, PARTS, TEXT, VISION, ready};
            Eyes {
                words: ready(&VISION) && ready(&OBJECTS),
                parts: ready(&PARTS),
                text: ready(&TEXT),
            }
        }
        #[cfg(target_arch = "wasm32")]
        Eyes::default()
    }
}

/// The finding models, downloaded together from the Assistant panel
/// (AS-100).
#[cfg(not(target_arch = "wasm32"))]
pub const MODELS: [&crate::ai::ModelSpec; 4] = [
    &crate::ai::VISION,
    &crate::ai::OBJECTS,
    &crate::ai::PARTS,
    &crate::ai::TEXT,
];

/// Deletes the finding models' files; the bytes freed.
#[cfg(not(target_arch = "wasm32"))]
pub fn remove_models() -> u64 {
    let mut freed = 0;
    for f in MODELS.iter().flat_map(|m| m.files.iter()) {
        if let Some(p) = crate::ai::path(f.name)
            && let Ok(m) = std::fs::metadata(&p)
            && std::fs::remove_file(&p).is_ok()
        {
            freed += m.len();
        }
    }
    freed
}

/// The files of the finding models not downloaded yet.
#[cfg(not(target_arch = "wasm32"))]
pub fn missing_files() -> Vec<super::local::ModelFile> {
    MODELS
        .iter()
        .filter(|m| !crate::ai::ready(m))
        .flat_map(|m| m.files.iter().copied())
        .collect()
}

/// The finding models' download still to do, in megabytes.
#[cfg(not(target_arch = "wasm32"))]
pub fn missing_megabytes() -> u32 {
    MODELS
        .iter()
        .filter(|m| !crate::ai::ready(m))
        .map(|m| m.megabytes)
        .sum()
}

/// AS-101: said once in the transcript when a model turns out not to
/// take pictures.
pub const NOT_SEEING: &str =
    crate::i18n::n_("This model does not take pictures: the finding models describe them to it.");

/// AS-101, in the browser, which has no finding models.
pub const NOT_SEEING_WEB: &str =
    crate::i18n::n_("This model does not take pictures, so it works without seeing them.");

/// Starts the words that stand for a picture (AS-101); a conversation
/// that has them is one with a model that does not see.
pub const IN_WORDS: &str = "[In words, since this model does not take pictures:]";

/// AS-101: a picture for a model that cannot see, without the finding
/// models.
pub const NO_EYES: &str =
    "[This model cannot see the picture, and the finding models are not downloaded.]";

/// AS-101: did the provider refuse the request because it carries a
/// picture? (llama-server without a vision part: "image input is not
/// supported"; a text-only model elsewhere: "unknown variant `image_url`",
/// "does not support vision", "multimodal".)
pub fn refuses_pictures(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    ["image", "vision", "multimodal", "multi-modal"]
        .iter()
        .any(|w| e.contains(w))
}

/// Does the conversation carry a picture?
pub fn has_pictures(history: &[Turn]) -> bool {
    history.iter().any(|t| matches!(t, Turn::UserImage { .. }))
}

/// Has the conversation already been told its pictures in words?
pub fn is_blind(history: &[Turn]) -> bool {
    history
        .iter()
        .any(|t| matches!(t, Turn::User(s) if s.contains(IN_WORDS)))
}

/// AS-101: every picture of the conversation replaced by `words(caption,
/// png_base64, the tool result before it)`, after its caption.
pub fn in_words(history: &mut [Turn], words: &mut dyn FnMut(&str, &str, &str) -> String) {
    let mut result = String::new();
    for t in history.iter_mut() {
        match t {
            Turn::ToolResult { text, .. } => result = text.clone(),
            Turn::UserImage {
                caption,
                png_base64,
            } => {
                let w = words(caption, png_base64, &result);
                *t = Turn::User(format!("{caption}\n{IN_WORDS} {w}"));
            }
            _ => {}
        }
    }
}

/// Is this the picture a selection shows itself with (AS-11)?
pub fn is_selection(caption: &str) -> bool {
    caption.starts_with("The picture from select")
}

/// The selection's bounds in a select result ("bounds x=1 y=2 3x4").
pub fn selection_bounds(text: &str) -> Option<Rect> {
    let rest = &text[text.find("bounds x=")? + "bounds x=".len()..];
    let (x, rest) = rest.split_once(" y=")?;
    let (y, rest) = rest.split_once(' ')?;
    let (w, rest) = rest.split_once('x')?;
    let h: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    Some(Rect {
        x: x.parse().ok()?,
        y: y.parse().ok()?,
        w: w.parse().ok()?,
        h: h.parse().ok()?,
    })
}

/// Is this caption the one of a picture view_image returned (of the whole
/// picture), so the picture's own description with boxes stands for it?
pub fn is_view(caption: &str) -> bool {
    caption.starts_with("The picture from view_image")
}

/// A detailed caption of a picture (a PNG, base64), by Florence-2.
#[cfg(not(target_arch = "wasm32"))]
pub fn caption_of(png_base64: &str) -> Option<String> {
    let bytes = super::picture::decode_base64(png_base64)?;
    let img = crate::formats::load_bytes(&bytes, Some(crate::formats::Format::Png)).ok()?;
    crate::ai::florence::ask(&img, crate::ai::florence::Task::Detailed)
        .ok()
        .map(|a| a.text)
}

#[cfg(target_arch = "wasm32")]
pub fn caption_of(_png_base64: &str) -> Option<String> {
    None
}

/// The boxes of a `find` answer ("label [x, y, w, h]" lines).
pub fn boxes(find_text: &str) -> Vec<(String, Rect)> {
    find_text
        .lines()
        .filter_map(|l| {
            let (label, rest) = l.rsplit_once(" [")?;
            let n: Vec<usize> = rest
                .trim_end_matches(']')
                .split(',')
                .map(|v| v.trim().parse::<i64>().ok().map(|v| v.max(0) as usize))
                .collect::<Option<_>>()?;
            let [x, y, w, h] = n[..] else { return None };
            Some((label.trim().to_string(), Rect { x, y, w, h }))
        })
        .collect()
}

/// AS-102: what finding the removed thing again says about the changed
/// area: the boxes that overlap it, or that it is gone.
pub fn found_again(find_text: &str, area: Option<Rect>) -> String {
    let overlaps = |r: &Rect| match area {
        None => true,
        Some(a) => r.x < a.x + a.w && a.x < r.x + r.w && r.y < a.y + a.h && a.y < r.y + r.h,
    };
    let still: Vec<String> = boxes(find_text)
        .into_iter()
        .filter(|(_, r)| overlaps(r))
        .map(|(l, r)| format!("{l} [{}, {}, {}, {}]", r.x, r.y, r.w, r.h))
        .collect();
    if still.is_empty() {
        "Finding it again: not found there any more.".into()
    } else {
        format!("Finding it again: still found there: {}.", still.join("; "))
    }
}

/// The words a `select {shape: words}` call named, when it is one.
pub fn words_of_select(tool: &str, args: &serde_json::Value) -> Option<String> {
    (tool == "select" && args["shape"] == "words")
        .then(|| args["words"].as_str().map(str::to_string))
        .flatten()
        .filter(|w| !w.trim().is_empty())
}

/// Is this call a removal (AS-3)?
pub fn is_removal(tool: &str, args: &serde_json::Value) -> bool {
    tool == "remove_object" || (tool == "apply" && args["operation"] == "remove_object")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// AS-101: refusals that name pictures, and those that do not.
    #[test]
    fn a_refusal_of_pictures_is_told_from_other_errors() {
        for e in [
            "500: {\"error\":{\"message\":\"image input is not supported - hint: if this is unexpected, you may need to provide the mmproj\"}}",
            "400: Failed to deserialize the JSON body: messages[3]: unknown variant `image_url`, expected `text`",
            "400: this model does not support vision",
            "400: Multimodal input is not supported",
        ] {
            assert!(refuses_pictures(e), "{e}");
        }
        for e in [
            "401: invalid key",
            "the provider did not answer in 3 minutes",
            "404: model not found",
        ] {
            assert!(!refuses_pictures(e), "{e}");
        }
    }

    /// AS-101: pictures become words after their captions, and the
    /// conversation is then known not to see.
    #[test]
    fn pictures_become_words() {
        let mut h = vec![
            Turn::User("make it warmer".into()),
            Turn::UserImage {
                caption: "The picture from view_image:".into(),
                png_base64: "AAAA".into(),
            },
        ];
        assert!(has_pictures(&h) && !is_blind(&h));
        let mut asked = Vec::new();
        in_words(&mut h, &mut |c, p, _| {
            asked.push((is_view(c), p.to_string()));
            "a woman in a red top".into()
        });
        assert_eq!(asked, vec![(true, "AAAA".to_string())]);
        assert!(!has_pictures(&h) && is_blind(&h));
        let Turn::User(t) = &h[1] else { panic!() };
        assert!(t.starts_with("The picture from view_image:\n"), "{t}");
        assert!(t.ends_with("a woman in a red top"), "{t}");
    }

    /// AS-102: a box overlapping the changed area is still there; one
    /// elsewhere is not counted.
    #[test]
    fn a_removed_thing_is_found_again_only_in_its_area() {
        let found = "Found in \"photo\" (1200 x 800):\nperson [100, 200, 50, 120]\nperson [900, 100, 60, 150]";
        assert_eq!(boxes(found).len(), 2);
        let area = Some(Rect {
            x: 80,
            y: 180,
            w: 100,
            h: 200,
        });
        assert_eq!(
            found_again(found, area),
            "Finding it again: still found there: person [100, 200, 50, 120]."
        );
        let elsewhere = Some(Rect {
            x: 400,
            y: 400,
            w: 50,
            h: 50,
        });
        assert_eq!(
            found_again(found, elsewhere),
            "Finding it again: not found there any more."
        );
        assert_eq!(
            found_again("Nothing found for \"person\" in \"photo\".", area),
            "Finding it again: not found there any more."
        );
    }

    #[test]
    fn a_selections_bounds_are_read() {
        assert_eq!(
            selection_bounds("Selection on \"a\": bounds x=12 y=5 300x40, 2.1% of the image."),
            Some(Rect {
                x: 12,
                y: 5,
                w: 300,
                h: 40
            })
        );
        assert_eq!(selection_bounds("Nothing is selected"), None);
    }

    #[test]
    fn words_selections_and_removals_are_recognized() {
        assert_eq!(
            words_of_select(
                "select",
                &json!({"shape": "words", "words": "the man on the left"})
            ),
            Some("the man on the left".into())
        );
        assert_eq!(words_of_select("select", &json!({"shape": "object"})), None);
        assert!(is_removal("apply", &json!({"operation": "remove_object"})));
        assert!(is_removal("remove_object", &json!({})));
        assert!(!is_removal("apply", &json!({"operation": "light"})));
    }
}
