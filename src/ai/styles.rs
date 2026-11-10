//! OM-23: Styles (AI). One small network per style (about 7 MB each), our
//! own, trained on public-domain photographs to paint like one
//! public-domain painting. A network reads the picture at a size of at most
//! 768 pixels on the longest side (a style is a look at one scale: a
//! larger photograph is painted at that size and the painting enlarged) and
//! gives the painted picture; the strength mixes it with the photograph.

use super::{ModelSpec, err, kept, pixels_key, with_session};
use crate::core::Image;
use ort::value::Tensor;

/// The longest side the networks read, in pixels.
pub const SIDE: usize = 768;

/// One style: the name the catalog uses and its network.
pub struct Style {
    pub id: &'static str,
    pub spec: &'static ModelSpec,
}

/// The styles, in the order the panel offers them.
pub const STYLES: &[Style] = &super::STYLE_LIST;

/// The style called `id`.
pub fn find(id: &str) -> Option<&'static Style> {
    STYLES.iter().find(|s| s.id == id)
}

/// The file a style's network is kept in.
pub fn file(id: &str) -> Option<&'static str> {
    find(id).and_then(|s| s.spec.files.first()).map(|f| f.name)
}

/// The size the networks read a picture of `w` by `h` at: at most [`SIDE`]
/// on the longest side, each side a multiple of 4 (the network halves it
/// twice).
pub fn work_size(w: usize, h: usize) -> (usize, usize) {
    let k = (SIDE as f32 / w.max(h).max(1) as f32).min(1.0);
    let s = |v: usize| ((v as f32 * k / 4.0).round() as usize * 4).max(64);
    (s(w), s(h))
}

/// `img` painted in style `id`, at the network's size (see [`work_size`]).
pub fn paint_small(img: &Image, id: &str) -> Result<Image, String> {
    let file = file(id).ok_or_else(|| format!("{id} is not a style"))?;
    let (w, h) = work_size(img.w, img.h);
    let small = if (w, h) == (img.w, img.h) {
        img.clone()
    } else {
        crate::ops::transform::resize(img, w, h)
    };
    let tag = id
        .bytes()
        .fold(0u64, |a, b| a.wrapping_mul(131).wrapping_add(b as u64));
    kept("styles", pixels_key(&small, &[tag]), || {
        run(file, id, &small)
    })
}

fn run(file: &'static str, id: &str, img: &Image) -> Result<Image, String> {
    let (w, h) = (img.w, img.h);
    let mut input = vec![0f32; 3 * w * h];
    for (i, p) in img.px.iter().enumerate() {
        for c in 0..3 {
            input[c * w * h + i] = p[c] as f32 / 255.0;
        }
    }
    let spec = find(id).ok_or("style")?.spec;
    let out = with_session(spec, file, |s| {
        let t = Tensor::from_array(([1usize, 3, h, w], input)).map_err(err)?;
        let out = s.run(ort::inputs![t]).map_err(err)?;
        let (_, data) = out[0].try_extract_tensor::<f32>().map_err(err)?;
        Ok(data.to_vec())
    })?;
    if out.len() != 3 * w * h {
        return Err("the style model answered in an unexpected shape".into());
    }
    let mut painted = Image::new(w, h, [0; 3]);
    for (i, p) in painted.px.iter_mut().enumerate() {
        for c in 0..3 {
            p[c] = (out[c * w * h + i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
    Ok(painted)
}

/// `img` painted in style `id` at its own size.
pub fn paint(img: &Image, id: &str) -> Result<Image, String> {
    let small = paint_small(img, id)?;
    Ok(if (small.w, small.h) == (img.w, img.h) {
        small
    } else {
        crate::ops::transform::resize(&small, img.w, img.h)
    })
}

/// The picture with the painting: `strength` 0..1 of the way from the
/// picture to the painting (same size).
pub fn apply(img: &Image, painted: &Image, strength: f32) -> Image {
    let mut out = img.clone();
    crate::ops::develop::color::par_each(&mut out.px, |i, p| {
        let q = painted.px[i];
        *p = std::array::from_fn(|c| {
            (p[c] as f32 + (q[c] as f32 - p[c] as f32) * strength).round() as u8
        });
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture is read at most 768 pixels on its longest side, each side
    /// a multiple of 4, in the same shape.
    #[test]
    fn the_work_size_is_small_and_divisible() {
        assert_eq!(work_size(4000, 3000), (768, 576));
        assert_eq!(work_size(640, 480), (640, 480));
        assert_eq!(work_size(1024, 768), (768, 576));
        assert_eq!(work_size(641, 479), (640, 480));
        assert_eq!(work_size(3000, 4000), (576, 768));
        for (w, h) in [(1, 1), (5000, 7), (1025, 1025), (333, 777)] {
            let (a, b) = work_size(w, h);
            assert!(a % 4 == 0 && b % 4 == 0 && a.max(b) <= SIDE && a >= 64 && b >= 64);
        }
    }

    #[test]
    fn strength_mixes_the_painting_in() {
        let img = Image::new(4, 3, [100, 100, 100]);
        let painted = Image::new(4, 3, [200, 50, 100]);
        assert_eq!(apply(&img, &painted, 0.0).px, img.px);
        assert_eq!(apply(&img, &painted, 1.0).px, painted.px);
        assert_eq!(apply(&img, &painted, 0.5).px[0], [150, 75, 100]);
    }

    /// Each style has its own file, named for it, on our server, with a
    /// checksum, and the names are the ones the catalog offers.
    #[test]
    fn every_style_is_a_file_of_our_own() {
        let mut seen = std::collections::HashSet::new();
        for s in STYLES {
            assert!(seen.insert(s.id), "{} twice", s.id);
            let [f] = s.spec.files else {
                panic!("{}: one file", s.id)
            };
            assert_eq!(f.name, format!("style-{}.onnx", s.id));
            assert_eq!(
                f.url,
                format!("https://pixtorium.com/downloads/models/style-{}.onnx", s.id)
            );
            assert_eq!(f.sha256.len(), 64, "{}", s.id);
            assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!((5..=10).contains(&s.spec.megabytes), "{}", s.id);
        }
        let op = crate::engine::catalog::find("styles_ai").unwrap();
        let crate::engine::catalog::Kind::Choice { options, .. } = op.params[0].kind else {
            panic!("the first setting is the style")
        };
        let ids: Vec<&str> = STYLES.iter().map(|s| s.id).collect();
        assert_eq!(options, ids.as_slice());
    }
}
