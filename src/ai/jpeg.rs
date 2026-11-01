//! OM-17: Remove JPEG artifacts (AI). FBCNN cleans the blocks and ringing
//! of a compressed JPEG. It reads a tile of 512 by 512 pixels and a number,
//! how damaged the tile is (1 minus the JPEG quality as a fraction); it also
//! estimates that number from the pixels, so the damage is read from the
//! picture and not asked of the person.

use super::{JPEG, err, kept, pixels_key, tiled, with_session};
use crate::core::Image;
use ort::value::Tensor;

const MODEL: &str = "fbcnn-color-512.onnx";
/// The model's tile, and the overlap its tiles are blended over (a multiple
/// of 8, so every tile starts on the JPEG's block grid).
const TILE: usize = 512;
const OVERLAP: usize = 32;

/// `img` with its JPEG artifacts removed at full strength, the damage read
/// from its middle (kept for the last two pictures: a slider's preview and
/// the Apply after it run the model once).
pub fn clean(img: &Image) -> Result<Image, String> {
    kept("jpeg", pixels_key(img, &[]), || clean_run(img))
}

fn clean_run(img: &Image) -> Result<Image, String> {
    let damage = damage(img)?;
    with_session(&JPEG, MODEL, |s| {
        tiled(img, TILE, OVERLAP, |input| Ok(run(s, input, damage)?.0))
    })
}

/// How damaged `img` is, 0 to 1, as the model sees its middle tile.
pub fn damage(img: &Image) -> Result<f32, String> {
    // One tile: the middle of the picture (a smaller picture is mirrored).
    let side = TILE - 2 * OVERLAP;
    let (w, h) = (img.w.min(side), img.h.min(side));
    let (x, y) = ((img.w - w) / 2 / 8 * 8, (img.h - h) / 2 / 8 * 8);
    let middle = img.crop(crate::core::Rect {
        x,
        y,
        w: w.min(img.w - x),
        h: h.min(img.h - y),
    });
    let mut found = 0.0f32;
    with_session(&JPEG, MODEL, |s| {
        tiled(&middle, TILE, OVERLAP, |input| {
            let (out, q) = run(s, input, 0.5)?;
            found = q;
            Ok(out)
        })
    })?;
    // A clean picture reads as nearly 0: the model still works at a floor,
    // so it never leaves the picture altogether alone nor over-smooths it.
    Ok(found.clamp(0.05, 0.95))
}

/// One tile (planar, 0 to 1) cleaned for `damage`, and the model's own
/// estimate of the tile's damage.
fn run(
    s: &mut ort::session::Session,
    input: &[f32],
    damage: f32,
) -> Result<(Vec<f32>, f32), String> {
    let t = Tensor::from_array(([1usize, 3, TILE, TILE], input.to_vec())).map_err(err)?;
    let q = Tensor::from_array(([1usize, 1], vec![damage])).map_err(err)?;
    let out = s.run(ort::inputs!["input" => t, "qf" => q]).map_err(err)?;
    let (_, data) = out[0].try_extract_tensor::<f32>().map_err(err)?;
    let (_, pred) = out[1].try_extract_tensor::<half::f16>().map_err(err)?;
    let pred = pred.first().map_or(0.5, |v| v.to_f32());
    Ok((data.to_vec(), pred))
}
