//! OM-2: Florence-2 base-ft: what words name in a picture (boxes), what is
//! in it (captions, objects) and its text. The picture is read at 768 x 768
//! and kept; the answer is decoded greedily, token by token, with the
//! decoder's cache, as the model's own generation does (no 3-token run
//! repeated).

use std::sync::{Mutex, OnceLock};

use ort::value::Tensor;

use super::bpe::Bpe;
use super::{VISION, err, path, with_session, with_sessions};
use crate::core::Image;

const DIR: &str = "florence-2-base-ft";
const READER: &str = "florence-2-base-ft/vision_encoder.onnx";
const EMBED: &str = "florence-2-base-ft/embed_tokens_quantized.onnx";
const ENCODER: &str = "florence-2-base-ft/encoder_model_quantized.onnx";
const DECODER: &str = "florence-2-base-ft/decoder_model_merged.onnx";
const SIDE: usize = 768;
const DIM: usize = 768;
const LAYERS: usize = 6;
const HEADS: usize = 12;
const HEAD: usize = 64;
/// The longest answer, in tokens (a list of many objects).
const MAX_TOKENS: usize = 1024;

/// What to ask.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task<'a> {
    /// A sentence.
    Caption,
    /// A longer one.
    Detailed,
    /// A paragraph.
    Paragraph,
    /// Every object it knows, with its name.
    Objects,
    /// Where the words are in the picture.
    Ground(&'a str),
    /// The text in the picture, by line.
    Text,
}

impl Task<'_> {
    /// The model's own wording for each task.
    fn prompt(&self) -> String {
        match self {
            Task::Caption => "What does the image describe?".into(),
            Task::Detailed => "Describe in detail what is shown in the image.".into(),
            Task::Paragraph => "Describe with a paragraph what is shown in the image.".into(),
            Task::Objects => "Locate the objects with category name in the image.".into(),
            Task::Ground(words) => format!("Locate the phrases in the caption: {words}"),
            Task::Text => "What is the text in the image, with regions?".into(),
        }
    }
}

/// Something found: its name (or text) and its box, x0, y0, x1, y1 in the
/// picture's pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub label: String,
    pub rect: [f32; 4],
}

/// The answer: its words (without the places) and what it placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    pub found: Vec<Found>,
}

fn tokenizer() -> Result<&'static Bpe, String> {
    static T: OnceLock<Result<Bpe, String>> = OnceLock::new();
    T.get_or_init(|| {
        let p = path(&format!("{DIR}/tokenizer.json")).ok_or("no models folder")?;
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        Bpe::from_json(&text)
    })
    .as_ref()
    .map_err(|e| e.clone())
}

/// The picture as the reader sees it, kept for the last picture.
fn features(img: &Image) -> Result<std::sync::Arc<(Vec<f32>, usize)>, String> {
    use std::hash::Hasher;
    type Kept = Mutex<Option<(u64, std::sync::Arc<(Vec<f32>, usize)>)>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_usize(img.w);
    h.write_usize(img.h);
    h.write(img.px.as_flattened());
    let key = h.finish();
    let kept = KEPT.get_or_init(|| Mutex::new(None));
    if let Some((k, f)) = &*kept.lock().map_err(|_| "model lock")?
        && *k == key
    {
        return Ok(f.clone());
    }
    let small = crate::ops::transform::resize(img, SIDE, SIDE);
    let (mean, std) = ([0.485f32, 0.456, 0.406], [0.229f32, 0.224, 0.225]);
    let mut input = vec![0f32; 3 * SIDE * SIDE];
    for (i, p) in small.px.iter().enumerate() {
        for c in 0..3 {
            input[c * SIDE * SIDE + i] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
        }
    }
    let f = with_session(&VISION, READER, |s| {
        let t = Tensor::from_array(([1usize, 3, SIDE, SIDE], input)).map_err(err)?;
        let out = s.run(ort::inputs!["pixel_values" => t]).map_err(err)?;
        let (shape, d) = out["image_features"]
            .try_extract_tensor::<f32>()
            .map_err(err)?;
        Ok((d.to_vec(), shape[1] as usize))
    })?;
    let f = std::sync::Arc::new(f);
    *kept.lock().map_err(|_| "model lock")? = Some((key, f.clone()));
    Ok(f)
}

/// Asks Florence-2 about `img`.
pub fn ask(img: &Image, task: Task) -> Result<Answer, String> {
    let bpe = tokenizer()?;
    let feats = features(img)?;
    let (image, n_img) = (&feats.0, feats.1);
    let prompt: Vec<i64> = bpe
        .encode(&task.prompt())
        .iter()
        .map(|&i| i as i64)
        .collect();
    let n_prompt = prompt.len();
    // The picture's features, then the prompt's embeddings, encoded together.
    let embedded = with_session(&VISION, EMBED, |s| {
        let t = Tensor::from_array(([1usize, n_prompt], prompt)).map_err(err)?;
        let out = s.run(ort::inputs!["input_ids" => t]).map_err(err)?;
        let (_, d) = out["inputs_embeds"]
            .try_extract_tensor::<f32>()
            .map_err(err)?;
        Ok(d.to_vec())
    })?;
    let n = n_img + n_prompt;
    let mut joined = Vec::with_capacity(n * DIM);
    joined.extend_from_slice(image);
    joined.extend_from_slice(&embedded);
    let encoded = with_session(&VISION, ENCODER, |s| {
        let out = s
            .run(ort::inputs![
                "inputs_embeds" => Tensor::from_array(([1usize, n, DIM], joined)).map_err(err)?,
                "attention_mask" => Tensor::from_array(([1usize, n], vec![1i64; n])).map_err(err)?,
            ])
            .map_err(err)?;
        let (_, d) = out["last_hidden_state"]
            .try_extract_tensor::<f32>()
            .map_err(err)?;
        Ok(d.to_vec())
    })?;
    let eos = bpe.id("</s>").unwrap_or(2);
    let ids = with_sessions(&VISION, [DECODER, EMBED], |dec, emb| {
        let hidden = Tensor::from_array(([1usize, n, DIM], encoded)).map_err(err)?;
        let mask = Tensor::from_array(([1usize, n], vec![1i64; n])).map_err(err)?;
        // The cache: the encoder's part is made once, the decoder's grows.
        let mut cross: Vec<Option<Tensor<f32>>> = (0..2 * LAYERS).map(|_| None).collect();
        let mut own: Vec<(Vec<usize>, Vec<f32>)> = (0..2 * LAYERS)
            .map(|_| (vec![1, HEADS, 0, HEAD], Vec::new()))
            .collect();
        let mut ids: Vec<u32> = vec![eos];
        for step in 0..MAX_TOKENS {
            let last = *ids.last().unwrap() as i64;
            let e = {
                let t = Tensor::from_array(([1usize, 1], vec![last])).map_err(err)?;
                let out = emb.run(ort::inputs!["input_ids" => t]).map_err(err)?;
                let (_, d) = out["inputs_embeds"]
                    .try_extract_tensor::<f32>()
                    .map_err(err)?;
                d.to_vec()
            };
            let first = step == 0;
            let mut inputs: Vec<(String, ort::session::SessionInputValue)> = vec![
                ("encoder_attention_mask".into(), (&mask).into()),
                ("encoder_hidden_states".into(), (&hidden).into()),
                (
                    "inputs_embeds".into(),
                    Tensor::from_array(([1usize, 1, DIM], e))
                        .map_err(err)?
                        .into(),
                ),
                (
                    "use_cache_branch".into(),
                    Tensor::from_array(([1usize], vec![!first]))
                        .map_err(err)?
                        .into(),
                ),
            ];
            for l in 0..LAYERS {
                for (k, kind) in ["key", "value"].into_iter().enumerate() {
                    let (shape, data) = &own[2 * l + k];
                    inputs.push((
                        format!("past_key_values.{l}.decoder.{kind}"),
                        Tensor::from_array((shape.clone(), data.clone()))
                            .map_err(err)?
                            .into(),
                    ));
                    let c = match &cross[2 * l + k] {
                        Some(t) => t.into(),
                        None => {
                            Tensor::from_array((vec![1usize, HEADS, 0, HEAD], Vec::<f32>::new()))
                                .map_err(err)?
                                .into()
                        }
                    };
                    inputs.push((format!("past_key_values.{l}.encoder.{kind}"), c));
                }
            }
            let out = dec.run(inputs).map_err(err)?;
            let (shape, logits) = out["logits"].try_extract_tensor::<f32>().map_err(err)?;
            let vocab = shape[shape.len() - 1] as usize;
            let row = &logits[logits.len() - vocab..];
            let banned = banned(&ids);
            let next = (0..vocab)
                .filter(|t| !banned.contains(&(*t as u32)))
                .max_by(|&a, &b| row[a].total_cmp(&row[b]))
                .unwrap_or(eos as usize) as u32;
            for l in 0..LAYERS {
                for (k, kind) in ["key", "value"].into_iter().enumerate() {
                    let (s, d) = out[format!("present.{l}.decoder.{kind}").as_str()]
                        .try_extract_tensor::<f32>()
                        .map_err(err)?;
                    own[2 * l + k] = (s.iter().map(|&v| v as usize).collect(), d.to_vec());
                    if first {
                        let (s, d) = out[format!("present.{l}.encoder.{kind}").as_str()]
                            .try_extract_tensor::<f32>()
                            .map_err(err)?;
                        let shape: Vec<usize> = s.iter().map(|&v| v as usize).collect();
                        cross[2 * l + k] =
                            Some(Tensor::from_array((shape, d.to_vec())).map_err(err)?);
                    }
                }
            }
            ids.push(next);
            if next == eos {
                break;
            }
        }
        Ok(ids)
    })?;
    Ok(parse(&bpe.decode(&ids), task, img.w, img.h))
}

/// Tokens that would repeat a run of three already in `ids`.
fn banned(ids: &[u32]) -> Vec<u32> {
    if ids.len() < 2 {
        return Vec::new();
    }
    let (a, b) = (ids[ids.len() - 2], ids[ids.len() - 1]);
    ids.windows(3)
        .filter(|w| w[0] == a && w[1] == b)
        .map(|w| w[2])
        .collect()
}

/// The answer's words and boxes: `name<loc_a><loc_b><loc_c><loc_d>...`,
/// each place a thousandth of the picture's side; text lines come with
/// four corners (eight places).
pub fn parse(text: &str, task: Task, w: usize, h: usize) -> Answer {
    let clean = text
        .replace("<s>", "")
        .replace("</s>", "")
        .replace("<pad>", "");
    let per = if task == Task::Text { 8 } else { 4 };
    let mut found = Vec::new();
    let mut words = String::new();
    let mut label = String::new();
    let mut locs: Vec<f32> = Vec::new();
    let flush = |label: &str, locs: &mut Vec<f32>, found: &mut Vec<Found>| {
        for q in locs.chunks_exact(per) {
            let (xs, ys): (Vec<f32>, Vec<f32>) = q.chunks(2).map(|p| (p[0], p[1])).unzip();
            let fx = |v: f32| (v + 0.5) / 1000.0 * w as f32;
            let fy = |v: f32| (v + 0.5) / 1000.0 * h as f32;
            found.push(Found {
                label: label.trim().to_string(),
                rect: [
                    fx(xs.iter().cloned().fold(f32::MAX, f32::min)),
                    fy(ys.iter().cloned().fold(f32::MAX, f32::min)),
                    fx(xs.iter().cloned().fold(f32::MIN, f32::max)),
                    fy(ys.iter().cloned().fold(f32::MIN, f32::max)),
                ],
            });
        }
        locs.clear();
    };
    let mut rest = clean.as_str();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<loc_")
            && let Some(end) = after.find('>')
            && let Ok(v) = after[..end].parse::<f32>()
        {
            locs.push(v);
            rest = &after[end + 1..];
            continue;
        }
        if !locs.is_empty() {
            flush(&label, &mut locs, &mut found);
            label.clear();
        }
        let c = rest.chars().next().unwrap();
        label.push(c);
        words.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if !locs.is_empty() {
        flush(&label, &mut locs, &mut found);
    }
    Answer {
        text: words.trim().to_string(),
        found,
    }
}

/// Words of place among several things (OM-2), resolved from the boxes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Left,
    Right,
    Top,
    Bottom,
    Middle,
    Largest,
    Smallest,
}

/// The place `words` name, if any; "all" or "every" means none (all are
/// taken).
pub fn place_in(words: &str) -> Option<Place> {
    let low = words.to_lowercase();
    let has = |ws: &[&str]| {
        low.split(|c: char| !c.is_alphanumeric())
            .any(|w| ws.contains(&w))
    };
    if has(&["all", "every", "each"]) {
        return None;
    }
    [
        (Place::Left, &["left", "leftmost"][..]),
        (Place::Right, &["right", "rightmost"]),
        (Place::Top, &["top", "upper", "topmost", "highest"]),
        (Place::Bottom, &["bottom", "lower", "lowest", "bottommost"]),
        (Place::Middle, &["middle", "center", "centre", "central"]),
        (
            Place::Largest,
            &["largest", "biggest", "nearest", "closest", "front"],
        ),
        (
            Place::Smallest,
            &["smallest", "tiniest", "farthest", "furthest"],
        ),
    ]
    .into_iter()
    .find(|(_, ws)| has(ws))
    .map(|(p, _)| p)
}

/// The boxes `place` picks: one of several, or all when no place is named.
pub fn pick(found: &[Found], place: Option<Place>, w: usize, h: usize) -> Vec<Found> {
    let Some(place) = place.filter(|_| found.len() > 1) else {
        return found.to_vec();
    };
    let cx = |f: &Found| (f.rect[0] + f.rect[2]) / 2.0;
    let cy = |f: &Found| (f.rect[1] + f.rect[3]) / 2.0;
    let area = |f: &Found| (f.rect[2] - f.rect[0]) * (f.rect[3] - f.rect[1]);
    let (mx, my) = (w as f32 / 2.0, h as f32 / 2.0);
    let key = |f: &Found| -> f32 {
        match place {
            Place::Left => cx(f),
            Place::Right => -cx(f),
            Place::Top => cy(f),
            Place::Bottom => -cy(f),
            Place::Middle => (cx(f) - mx).hypot(cy(f) - my),
            Place::Largest => -area(f),
            Place::Smallest => area(f),
        }
    };
    found
        .iter()
        .min_by(|a, b| key(a).total_cmp(&key(b)))
        .cloned()
        .into_iter()
        .collect()
}

/// OM-2: what `words` name in `img`, as a mask: Florence-2's boxes, the one
/// a word of place picks (or all), each outlined by SAM 2.1.
pub fn words_mask(img: &Image, words: &str) -> Result<crate::core::Mask, String> {
    let words = words.trim();
    if words.is_empty() {
        return Err(crate::i18n::en_args("Say what to select.", &[]));
    }
    let found = ask(img, Task::Ground(words))?.found;
    let chosen = pick(&found, place_in(words), img.w, img.h);
    if chosen.is_empty() {
        return Err(crate::i18n::en_args(
            "Nothing found for “{words}”.",
            &[("words", &words)],
        ));
    }
    let mut mask = crate::core::Mask::empty(img.w, img.h);
    for f in chosen {
        let [x0, y0, x1, y1] = f.rect;
        let r = crate::core::Rect {
            x: x0.max(0.0) as usize,
            y: y0.max(0.0) as usize,
            w: ((x1 - x0).max(1.0) as usize).min(img.w),
            h: ((y1 - y0).max(1.0) as usize).min(img.h),
        };
        let m = super::object_mask(img, &[], Some(r))?;
        for (a, b) in mask.data.iter_mut().zip(m.data) {
            *a = (*a).max(b);
        }
    }
    Ok(mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x0: f32, y0: f32, x1: f32, y1: f32) -> Found {
        Found {
            label: "person".into(),
            rect: [x0, y0, x1, y1],
        }
    }

    /// OM-2: words of place pick one box, "all" and no place take every one.
    #[test]
    fn words_of_place_pick_a_box() {
        let boxes = [
            at(10.0, 10.0, 50.0, 90.0),
            at(400.0, 20.0, 600.0, 300.0),
            at(800.0, 5.0, 850.0, 40.0),
        ];
        let one = |w: &str| pick(&boxes, place_in(w), 1000, 400)[0].rect[0];
        assert_eq!(one("the person on the left"), 10.0);
        assert_eq!(one("rightmost person"), 800.0);
        assert_eq!(one("the biggest person"), 400.0);
        assert_eq!(one("the smallest one"), 800.0);
        assert_eq!(one("the person in the middle"), 400.0);
        assert_eq!(pick(&boxes, place_in("all the people"), 1000, 400).len(), 3);
        assert_eq!(pick(&boxes, place_in("people"), 1000, 400).len(), 3);
        // "copyright" is not "right"; one box is taken as it is.
        assert_eq!(place_in("the copyright notice"), None);
        assert_eq!(pick(&boxes[..1], Some(Place::Right), 1000, 400).len(), 1);
    }

    #[test]
    fn boxes_are_read_in_the_pictures_pixels() {
        let a = parse(
            "</s><s>window<loc_667><loc_512><loc_716><loc_610><loc_457><loc_515><loc_503><loc_609></s>",
            Task::Ground("window"),
            1000,
            2000,
        );
        assert_eq!(a.found.len(), 2);
        assert_eq!(a.found[0].label, "window");
        assert_eq!(a.found[0].rect, [667.5, 1025.0, 716.5, 1221.0]);
        assert_eq!(a.found[1].rect[0], 457.5);
    }

    #[test]
    fn objects_keep_their_names_and_captions_their_words() {
        let a = parse(
            "<s>car<loc_1><loc_2><loc_3><loc_4>human face<loc_5><loc_6><loc_7><loc_8></s>",
            Task::Objects,
            1000,
            1000,
        );
        let names: Vec<&str> = a.found.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(names, ["car", "human face"]);
        let c = parse(
            "</s><s>A group of people sitting around a fire.</s>",
            Task::Caption,
            10,
            10,
        );
        assert_eq!(c.text, "A group of people sitting around a fire.");
        assert!(c.found.is_empty());
    }

    #[test]
    fn text_lines_come_with_four_corners() {
        let a = parse(
            "<s>OPEN<loc_10><loc_20><loc_50><loc_22><loc_50><loc_40><loc_10><loc_38></s>",
            Task::Text,
            1000,
            1000,
        );
        assert_eq!(a.found.len(), 1);
        assert_eq!(a.found[0].label, "OPEN");
        assert_eq!(a.found[0].rect, [10.5, 20.5, 50.5, 40.5]);
    }

    #[test]
    fn a_run_of_three_is_not_repeated() {
        assert_eq!(banned(&[5, 6, 7, 5, 6]), vec![7]);
        assert!(banned(&[5]).is_empty());
    }
}
