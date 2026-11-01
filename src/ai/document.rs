//! OM-6: Scan document. UVDoc (Tanguy Magne and Pau Ghaffari, MIT; the
//! ONNX file of PaddlePaddle's PaddleOCR, Apache-2.0) takes a photo of a
//! page and gives back the page flattened: the folds and curves of the
//! paper straightened and its perspective undone. It works at any size, so
//! the picture goes in at the size asked and the page comes out at it.

use ort::value::Tensor;

use super::{UVDOC, err, with_session};
use crate::core::Image;

/// The size the model is run at, from the picture's and the longest side
/// asked: no larger than the picture, at least 64 pixels.
pub fn input_size(w: usize, h: usize, long_side: usize) -> (usize, usize) {
    let k = (long_side.max(64) as f32 / w.max(h).max(1) as f32).min(1.0);
    (
        ((w as f32 * k).round() as usize).max(64),
        ((h as f32 * k).round() as usize).max(64),
    )
}

/// The smallest side of a picture that can be a page: the model's own.
pub const MIN_SIDE: usize = 64;

/// The page in `img` flattened, its longest side at most `long_side`.
pub fn scan(img: &Image, long_side: usize) -> Result<Image, String> {
    if img.w.min(img.h) < MIN_SIDE {
        return Err(crate::i18n::en_args(
            "The picture is too small to be a page: it needs at least {n} pixels on both sides.",
            &[("n", &MIN_SIDE)],
        ));
    }
    let (w, h) = input_size(img.w, img.h, long_side);
    let small = if (w, h) == (img.w, img.h) {
        img.clone()
    } else {
        crate::ops::transform::resize(img, w, h)
    };
    let mut input = vec![0f32; 3 * w * h];
    for (i, p) in small.px.iter().enumerate() {
        for c in 0..3 {
            input[c * w * h + i] = p[c] as f32 / 255.0;
        }
    }
    let (shape, data) = with_session(&UVDOC, "uvdoc.onnx", |s| {
        let t = Tensor::from_array(([1usize, 3, h, w], input)).map_err(err)?;
        let out = s.run(ort::inputs!["image" => t]).map_err(err)?;
        let (shape, d) = out[0].try_extract_tensor::<f32>().map_err(err)?;
        Ok((shape.to_vec(), d.to_vec()))
    })?;
    let (oh, ow) = (shape[2] as usize, shape[3] as usize);
    if shape.len() != 4 || shape[1] != 3 || data.len() != 3 * oh * ow {
        return Err("the document model answered in an unexpected shape".into());
    }
    let mut out = Image::new(ow, oh, [0, 0, 0]);
    for (i, p) in out.px.iter_mut().enumerate() {
        for c in 0..3 {
            p[c] = (data[c * oh * ow + i].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{MIN_SIDE, input_size, scan};
    use crate::core::Image;

    /// A picture too small to be a page is said so, not enlarged.
    #[test]
    fn a_tiny_picture_is_not_a_page() {
        for (w, h) in [(1, 1), (63, 500), (500, 63), (3000, 40)] {
            let e = scan(&Image::new(w, h, [9, 9, 9]), 2048).unwrap_err();
            assert!(
                e.contains("too small") && e.contains(&MIN_SIDE.to_string()),
                "{e}"
            );
        }
    }

    /// The picture goes in at the size asked, never enlarged.
    #[test]
    fn the_input_is_no_larger_than_asked_or_than_the_picture() {
        assert_eq!(input_size(4000, 3000, 2000), (2000, 1500));
        assert_eq!(input_size(3000, 4000, 2000), (1500, 2000));
        assert_eq!(input_size(900, 1100, 2048), (900, 1100));
        assert_eq!(input_size(10, 10, 2048), (64, 64));
    }
}
