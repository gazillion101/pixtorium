//! OM-3: a person's parts (hair, face and body skin, clothes, accessories)
//! with MediaPipe's Selfie Multiclass model: the picture at 256 x 256, the
//! answer enlarged smoothly and its edges made to follow the picture.

use std::sync::{Mutex, OnceLock};

use ort::value::Tensor;

use super::{PARTS, err, resize_plane, with_session};
use crate::core::{Image, Mask};

const FILE: &str = "selfie-multiclass-256.onnx";
const S: usize = 256;
/// The model's classes: background, hair, body skin, face skin, clothes,
/// accessories.
const CLASSES: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Person,
    Hair,
    Skin,
    FaceSkin,
    BodySkin,
    Clothes,
    Accessories,
}

impl Part {
    pub const ALL: [Part; 7] = [
        Part::Person,
        Part::Hair,
        Part::Skin,
        Part::FaceSkin,
        Part::BodySkin,
        Part::Clothes,
        Part::Accessories,
    ];

    /// The name agents use.
    pub fn id(self) -> &'static str {
        match self {
            Part::Person => "person",
            Part::Hair => "hair",
            Part::Skin => "skin",
            Part::FaceSkin => "face_skin",
            Part::BodySkin => "body_skin",
            Part::Clothes => "clothes",
            Part::Accessories => "accessories",
        }
    }

    /// The menu's words.
    pub fn title(self) -> &'static str {
        match self {
            Part::Person => crate::i18n::n_("Person"),
            Part::Hair => crate::i18n::n_("Hair"),
            Part::Skin => crate::i18n::n_("Skin"),
            Part::FaceSkin => crate::i18n::n_("Face skin"),
            Part::BodySkin => crate::i18n::n_("Body skin"),
            Part::Clothes => crate::i18n::n_("Clothes"),
            Part::Accessories => crate::i18n::n_("Accessories"),
        }
    }

    pub fn from_id(s: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|p| p.id() == s)
    }

    fn classes(self) -> &'static [usize] {
        match self {
            Part::Person => &[1, 2, 3, 4, 5],
            Part::Hair => &[1],
            Part::Skin => &[2, 3],
            Part::FaceSkin => &[3],
            Part::BodySkin => &[2],
            Part::Clothes => &[4],
            Part::Accessories => &[5],
        }
    }
}

/// The model's chances of each class at each of its 256 x 256 places,
/// kept for the last picture.
fn chances(img: &Image) -> Result<std::sync::Arc<Vec<f32>>, String> {
    use std::hash::Hasher;
    type Kept = Mutex<Option<(u64, std::sync::Arc<Vec<f32>>)>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_usize(img.w);
    h.write_usize(img.h);
    h.write(img.px.as_flattened());
    let key = h.finish();
    let kept = KEPT.get_or_init(|| Mutex::new(None));
    if let Some((k, c)) = &*kept.lock().map_err(|_| "model lock")?
        && *k == key
    {
        return Ok(c.clone());
    }
    let small = crate::ops::transform::resize(img, S, S);
    let input: Vec<f32> = small
        .px
        .iter()
        .flat_map(|p| p.map(|v| v as f32 / 255.0))
        .collect();
    let logits = with_session(&PARTS, FILE, |s| {
        let t = Tensor::from_array(([1usize, S, S, 3], input)).map_err(err)?;
        let name = s.inputs()[0].name().to_string();
        let out = s.run(ort::inputs![name => t]).map_err(err)?;
        let (_, d) = out[0].try_extract_tensor::<f32>().map_err(err)?;
        Ok(d.to_vec())
    })?;
    let c = std::sync::Arc::new(softmax(&logits));
    *kept.lock().map_err(|_| "model lock")? = Some((key, c.clone()));
    Ok(c)
}

/// Each place's logits as chances that add up to 1.
fn softmax(logits: &[f32]) -> Vec<f32> {
    let mut out = vec![0f32; logits.len()];
    for (o, l) in out
        .as_chunks_mut::<CLASSES>()
        .0
        .iter_mut()
        .zip(logits.as_chunks::<CLASSES>().0)
    {
        let m = l.iter().cloned().fold(f32::MIN, f32::max);
        let e: Vec<f32> = l.iter().map(|v| (v - m).exp()).collect();
        let sum: f32 = e.iter().sum();
        for (o, e) in o.iter_mut().zip(e) {
            *o = e / sum;
        }
    }
    out
}

/// The chance of `part` at each of the model's places.
fn part_plane(chances: &[f32], part: Part) -> Vec<f32> {
    chances
        .as_chunks::<CLASSES>()
        .0
        .iter()
        .map(|c| part.classes().iter().map(|&k| c[k]).sum())
        .collect()
}

/// OM-3: `part` of every person in `img`, as a mask whose edges follow the
/// picture; an error saying so when the part is not there.
pub fn part_mask(img: &Image, part: Part) -> Result<Mask, String> {
    let plane = part_plane(&chances(img)?, part);
    if !plane.iter().any(|&v| v > 0.5) {
        return Err(crate::i18n::en_args(
            "No {part} found.",
            &[("part", &part.title().to_lowercase())],
        ));
    }
    let big = resize_plane(&plane, S, S, img.w, img.h);
    let soft = Mask {
        w: img.w,
        h: img.h,
        data: big
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect(),
    };
    // The model's places are a 256th of the picture: the edge follows the
    // picture over about two of them.
    let radius = (img.w.max(img.h) / 128).clamp(2, 32);
    Ok(crate::ops::develop::guided::refine_mask(img, &soft, radius))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chances_add_up_and_parts_sum_their_classes() {
        let logits = [0.0, 2.0, 1.0, 1.0, -1.0, 0.0];
        let c = softmax(&logits);
        assert!((c.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(c[1] > c[2] && c[2] == c[3]);
        let skin = part_plane(&c, Part::Skin)[0];
        assert!((skin - (c[2] + c[3])).abs() < 1e-6);
        let person = part_plane(&c, Part::Person)[0];
        assert!((person - (1.0 - c[0])).abs() < 1e-5);
    }

    #[test]
    fn parts_are_named_for_agents() {
        for p in Part::ALL {
            assert_eq!(Part::from_id(p.id()), Some(p));
        }
        assert_eq!(Part::from_id("feet"), None);
    }
}
