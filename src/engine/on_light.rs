//! L-122: operations that know light run on a float layer's light, beyond
//! white; the others run on its 8-bit picture and the layer keeps the light
//! of the pixels they leave alone.

use super::catalog::{self, Images, Operation};
use crate::core::{Image, Mask};
use crate::depth::Light;

/// The operations that work on the light itself (they work in linear light
/// and keep values above white).
pub const ON_LIGHT: &[&str] = &[
    "light",
    "white_balance",
    "vibrance",
    "clarity",
    "dehaze",
    "tone_map",
    "merge_to_hdr",
];

/// Merge to HDR makes its layer 32-bit before it runs, so its shots are
/// checked first: a refused merge must leave the layer as it was.
pub fn check_shots(
    op: &Operation,
    params: &serde_json::Map<String, serde_json::Value>,
    images: &Images,
    size: (usize, usize),
) -> Result<(), String> {
    for id in catalog::image_refs(op, params) {
        let shot = images
            .get(&id)
            .ok_or(format!("{}: no open image `{id}`", op.name))?;
        if (shot.w, shot.h) != size {
            return Err(format!(
                "{}: the shots must have the same size ({}x{}); resize one first",
                op.name, size.0, size.1
            ));
        }
    }
    Ok(())
}

/// `op` on the layer's `light` (its 8-bit picture `img`), through
/// `selection`: the new picture and light, or `None` when the operation
/// does not work on light (the caller runs it on the picture).
pub fn run(
    op: &Operation,
    params: &serde_json::Map<String, serde_json::Value>,
    img: &Image,
    light: &Light,
    selection: Option<&Mask>,
    images: &Images,
) -> Option<Result<(Image, Light), String>> {
    if !ON_LIGHT.contains(&op.name) || !light.matches(img) {
        return None;
    }
    let input: Vec<[f32; 3]> = light.px.iter().map(|p| p.map(|v| v.to_f32())).collect();
    let (result, written) = crate::ops::develop::color::on_light(img.w, img.h, input, || {
        catalog::run(op, params, img, None, images)
    });
    if let Err(e) = result {
        return Some(Err(e));
    }
    // An operation that did nothing wrote nothing.
    let written = written?;
    let px = light
        .px
        .iter()
        .zip(&written)
        .enumerate()
        .map(|(i, (old, new))| {
            let m = selection.map_or(1.0, |s| s.data[i] as f32 / 255.0);
            std::array::from_fn(|k| {
                let o = old[k].to_f32();
                half::f16::from_f32(o + (new[k] - o) * m)
            })
        })
        .collect();
    Some(Ok(Light::from_samples(img.w, img.h, px)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bright() -> (Image, Light) {
        let px = (0..64)
            .map(|i| [half::f16::from_f32(0.1 + i as f32 * 0.1); 3])
            .collect();
        Light::from_samples(8, 8, px)
    }

    /// L-122: Exposure on light keeps what is above white, two stops up
    /// four times as bright (no shoulder squeezing it under white).
    #[test]
    fn exposure_works_on_light() {
        let (img, light) = bright();
        let op = catalog::find("light").unwrap();
        let p = json!({"exposure": 2.0}).as_object().unwrap().clone();
        let (out, l2) = run(op, &p, &img, &light, None, &Images::new())
            .unwrap()
            .unwrap();
        for (a, b) in light.px.iter().zip(&l2.px) {
            let (a, b) = (a[0].to_f32(), b[0].to_f32());
            assert!((b / a - 4.0).abs() < 0.08, "{a} -> {b}");
        }
        assert!(l2.matches(&out));
        assert!(l2.px.iter().any(|p| p[0].to_f32() > 20.0));
    }

    /// White balance multiplies the light per channel, highlights too; the
    /// selection limits it.
    #[test]
    fn white_balance_and_the_selection() {
        let (img, light) = bright();
        let op = catalog::find("white_balance").unwrap();
        let p = json!({"method": "manual", "temperature": 40, "tint": 0, "strength": 100})
            .as_object()
            .unwrap()
            .clone();
        let mut sel = Mask::empty(8, 8);
        for v in &mut sel.data[..32] {
            *v = 255;
        }
        let (_, l2) = run(op, &p, &img, &light, Some(&sel), &Images::new())
            .unwrap()
            .unwrap();
        // Inside: warmer, red over blue, above white kept; outside as was.
        let top = l2.px[30];
        assert!(top[0].to_f32() > top[2].to_f32());
        assert_eq!(l2.px[40], light.px[40]);
        assert!(l2.px.iter().any(|p| p[0].to_f32() > 3.0));
    }

    /// Others are left to the picture.
    #[test]
    fn others_are_not_run_on_light() {
        let (img, light) = bright();
        let op = catalog::find("unsharp_mask").unwrap();
        assert!(
            run(
                op,
                &serde_json::Map::new(),
                &img,
                &light,
                None,
                &Images::new()
            )
            .is_none()
        );
    }

    /// A stack whose bottom layer holds light above white.
    fn light_stack() -> crate::engine::layers::Stack {
        let (img, light) = bright();
        let mut st = crate::engine::layers::Stack::new(img);
        st.layers[0].light = Some(light);
        st
    }

    /// L-121: 16 and 8 bits from light cut it at white; 32 from 8 bits is
    /// exact; the mode reads 32.
    #[test]
    fn modes_to_and_from_light() {
        use crate::depth::Bits;
        let mut st = light_stack();
        assert_eq!(st.bits_mode(), Some(Bits::B32));
        assert!(st.set_bits(Bits::B16));
        assert_eq!(st.bits_mode(), Some(Bits::B16));
        assert!(!st.has_light());
        assert!(st.set_bits(Bits::B32));
        let l = st.layers[0].light().unwrap();
        assert!(l.px.iter().all(|p| p[0].to_f32() <= 1.001));
        assert!(!st.set_bits(Bits::B32));
        assert!(st.set_bits(Bits::B8));
        assert_eq!(st.bits_mode(), Some(Bits::B8));
    }

    /// L-123: flattening and merging carry the light; OpenRaster keeps it;
    /// the worker's transport too.
    #[test]
    fn light_is_carried_and_kept() {
        let mut st = light_stack();
        st.apply_cmd(&crate::engine::layers::LayerCmd::New, None)
            .unwrap();
        st.apply_cmd(&crate::engine::layers::LayerCmd::MergeDown, None)
            .unwrap();
        let top = |st: &crate::engine::layers::Stack| {
            st.layers[0]
                .light()
                .map(|l| l.px.iter().map(|p| p[0].to_f32()).fold(0f32, f32::max))
        };
        assert!(top(&st).unwrap() > 6.0, "{:?}", top(&st));
        let mut two = light_stack();
        two.apply_cmd(&crate::engine::layers::LayerCmd::New, None)
            .unwrap();
        assert!(two.flatten());
        assert!(top(&two).unwrap() > 6.0);
        let ora = crate::formats::ora::encode(&st).unwrap();
        let (back, _) = crate::formats::ora::decode_noted(&ora).unwrap();
        assert!(top(&back).unwrap() > 6.0);
        assert_eq!(back.layers[0].light(), st.layers[0].light());
    }

    /// L-122: an 8-bit operation keeps the light where it changes nothing,
    /// and a move by whole pixels moves the light.
    #[test]
    fn eight_bit_operations_and_moves() {
        let mut st = light_stack();
        let mut img = st.active_pixels().unwrap().clone();
        img.px[0] = [10, 20, 30];
        st.set_active_pixels(img).unwrap();
        let l = st.layers[0].light().unwrap();
        assert!(l.px[63][0].to_f32() > 6.0);
        assert!(l.px[0][0].to_f32() < 0.02);
        st.apply_cmd(&crate::engine::layers::LayerCmd::Offset(1, 0), None)
            .unwrap();
        let l = st.layers[0].light().unwrap();
        // The brightest pixel moved one to the right (off the edge: white).
        assert!(l.px.iter().any(|p| p[0].to_f32() > 6.0));
    }
}
