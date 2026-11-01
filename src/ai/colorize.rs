//! OM-4: Colorize (AI). DDColor sees the picture's lightness at 256 x 256
//! and answers with the two color channels of CIELAB (a, b); they are
//! enlarged to the picture's size, made to follow its own edges (a guided
//! filter with the lightness as the guide), and put together with the
//! picture's lightness, so the detail is all the picture's own.

use super::{COLORIZE, err, with_session};
use crate::core::Image;
use ort::value::Tensor;

/// The model's side.
const SIDE: usize = 256;

/// D65 white, as CIELAB uses it.
const WHITE: [f32; 3] = [0.950_456, 1.0, 1.088_754];

fn f(t: f32) -> f32 {
    if t > 0.008_856 {
        t.cbrt()
    } else {
        7.787 * t + 16.0 / 116.0
    }
}

fn f_inv(t: f32) -> f32 {
    let c = t * t * t;
    if c > 0.008_856 {
        c
    } else {
        (t - 16.0 / 116.0) / 7.787
    }
}

/// An sRGB pixel as CIELAB (L 0..100), as the model was trained.
pub fn lab(p: [u8; 3]) -> [f32; 3] {
    use crate::ops::develop::color::srgb_to_linear;
    let [r, g, b] = p.map(|v| srgb_to_linear(v as f32 / 255.0));
    let x = (0.412_453 * r + 0.357_580 * g + 0.180_423 * b) / WHITE[0];
    let y = (0.212_671 * r + 0.715_160 * g + 0.072_169 * b) / WHITE[1];
    let z = (0.019_334 * r + 0.119_193 * g + 0.950_227 * b) / WHITE[2];
    let (fx, fy, fz) = (f(x), f(y), f(z));
    let l = if y > 0.008_856 {
        116.0 * fy - 16.0
    } else {
        903.3 * y
    };
    [l, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIELAB back to sRGB, cut to the gamut.
pub fn srgb(lab: [f32; 3]) -> [u8; 3] {
    use crate::ops::develop::color::linear_to_srgb;
    let fy = (lab[0] + 16.0) / 116.0;
    let (fx, fz) = (fy + lab[1] / 500.0, fy - lab[2] / 200.0);
    let (x, y, z) = (
        f_inv(fx) * WHITE[0],
        f_inv(fy) * WHITE[1],
        f_inv(fz) * WHITE[2],
    );
    let r = 3.240_479 * x - 1.537_15 * y - 0.498_535 * z;
    let g = -0.969_256 * x + 1.875_992 * y + 0.041_556 * z;
    let b = 0.055_648 * x - 0.204_043 * y + 1.057_311 * z;
    [r, g, b].map(|v| (linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8)
}

/// The model's input: the picture's lightness as a gray picture (CIELAB
/// with no color, back in sRGB), the picture squeezed to 256 x 256 by
/// averaging, as planes 0..1.
fn input(lightness: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut gray = vec![0f32; SIDE * SIDE];
    for (j, g) in gray.iter_mut().enumerate() {
        let (gx, gy) = (j % SIDE, j / SIDE);
        let (x0, x1) = (gx * w / SIDE, ((gx + 1) * w / SIDE).max(gx * w / SIDE + 1));
        let (y0, y1) = (gy * h / SIDE, ((gy + 1) * h / SIDE).max(gy * h / SIDE + 1));
        let (mut sum, mut n) = (0f32, 0f32);
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                sum += lightness[y * w + x];
                n += 1.0;
            }
        }
        let v = srgb([sum / n.max(1.0), 0.0, 0.0])[0];
        *g = v as f32 / 255.0;
    }
    [gray.clone(), gray.clone(), gray].concat()
}

/// A plane of `SIDE` x `SIDE` enlarged to `w` x `h`, bilinear.
fn enlarge(plane: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0f32; w * h];
    crate::ops::develop::color::par_each(&mut out, |i, v| {
        let (x, y) = (i % w, i / w);
        let sx = ((x as f32 + 0.5) * SIDE as f32 / w as f32 - 0.5).clamp(0.0, (SIDE - 1) as f32);
        let sy = ((y as f32 + 0.5) * SIDE as f32 / h as f32 - 0.5).clamp(0.0, (SIDE - 1) as f32);
        let (x0, y0) = (sx as usize, sy as usize);
        let (x1, y1) = ((x0 + 1).min(SIDE - 1), (y0 + 1).min(SIDE - 1));
        let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
        let p = |x: usize, y: usize| plane[y * SIDE + x];
        *v = p(x0, y0) * (1.0 - fx) * (1.0 - fy)
            + p(x1, y0) * fx * (1.0 - fy)
            + p(x0, y1) * (1.0 - fx) * fy
            + p(x1, y1) * fx * fy;
    });
    out
}

/// The colors DDColor gives `img`: its a and b planes at the picture's
/// size, following its edges.
pub fn colors(img: &Image) -> Result<[Vec<f32>; 2], String> {
    super::kept("colorize", super::pixels_key(img, &[]), || colors_run(img))
}

fn colors_run(img: &Image) -> Result<[Vec<f32>; 2], String> {
    let (w, h) = (img.w, img.h);
    if w == 0 || h == 0 {
        return Err("the picture is empty".into());
    }
    let lightness: Vec<f32> = img.px.iter().map(|p| lab(*p)[0]).collect();
    let ab = with_session(&COLORIZE, "ddcolor.onnx", |s| {
        let t =
            Tensor::from_array(([1usize, 3, SIDE, SIDE], input(&lightness, w, h))).map_err(err)?;
        let out = s.run(ort::inputs!["image" => t]).map_err(err)?;
        let (_, data) = out[0].try_extract_tensor::<f32>().map_err(err)?;
        Ok(data.to_vec())
    })?;
    if ab.len() != 2 * SIDE * SIDE {
        return Err("the colorize model answered in an unexpected shape".into());
    }
    // The model's colors are a 256-pixel picture's: their edges are made
    // to follow the lightness's, over a radius of about one model pixel.
    let guide: Vec<f32> = lightness.iter().map(|l| l / 100.0).collect();
    let r = (w.max(h) / SIDE).max(1);
    let plane = |k: usize| {
        let big = enlarge(&ab[k * SIDE * SIDE..(k + 1) * SIDE * SIDE], w, h);
        crate::ops::develop::guided::guided_gray(&guide, &big, w, h, r * 2, 1e-3)
    };
    Ok([plane(0), plane(1)])
}

/// The picture with the colors: `strength` 0..1 of the way from its own
/// colors to the model's, the model's scaled by `vividness`.
pub fn apply(img: &Image, colors: &[Vec<f32>; 2], strength: f32, vividness: f32) -> Image {
    let mut out = img.clone();
    crate::ops::develop::color::par_each(&mut out.px, |i, p| {
        let [l, a, b] = lab(*p);
        let mix = |own: f32, model: f32| own + (model * vividness - own) * strength;
        *p = srgb([l, mix(a, colors[0][i]), mix(b, colors[1][i])]);
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CIELAB as OpenCV computes it (the model was trained with it), and
    /// back without loss.
    #[test]
    fn lab_matches_the_reference_and_round_trips() {
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 0.2);
        // Reference values (D65, sRGB).
        assert!(
            near(lab([255, 255, 255]), [100.0, 0.0, 0.0]),
            "{:?}",
            lab([255, 255, 255])
        );
        assert!(
            near(lab([255, 0, 0]), [53.24, 80.09, 67.2]),
            "{:?}",
            lab([255, 0, 0])
        );
        assert!(
            near(lab([0, 0, 255]), [32.3, 79.19, -107.86]),
            "{:?}",
            lab([0, 0, 255])
        );
        assert!(
            near(lab([128, 128, 128]), [53.59, 0.0, 0.0]),
            "{:?}",
            lab([128, 128, 128])
        );
        for p in [[12, 200, 90], [250, 240, 10], [3, 4, 5], [128, 64, 32]] {
            let q = srgb(lab(p));
            assert!(
                (0..3).all(|k| (q[k] as i32 - p[k] as i32).abs() <= 1),
                "{p:?} {q:?}"
            );
        }
    }

    /// The model sees a gray picture of the lightness, at its side.
    #[test]
    fn the_input_is_the_lightness_in_gray() {
        let l: Vec<f32> = (0..64 * 32)
            .map(|i| if i % 64 < 32 { 20.0 } else { 80.0 })
            .collect();
        let t = input(&l, 64, 32);
        assert_eq!(t.len(), 3 * SIDE * SIDE);
        let (left, right) = (t[SIDE * 10 + 5], t[SIDE * 10 + 250]);
        assert!(left < right && (t[SIDE * SIDE + 5] - left).abs() < 1e-6);
        assert!((srgb([20.0, 0.0, 0.0])[0] as f32 / 255.0 - left).abs() < 1e-6);
    }

    /// Strength 0 keeps the picture; full strength puts the model's colors
    /// on the picture's lightness.
    #[test]
    fn strength_mixes_the_colors_and_keeps_the_lightness() {
        let img = Image::new(4, 2, [120, 120, 120]);
        let colors = [vec![30.0; 8], vec![-20.0; 8]];
        assert_eq!(apply(&img, &colors, 0.0, 1.0).px, img.px);
        let c = apply(&img, &colors, 1.0, 1.0);
        let got = lab(c.px[0]);
        assert!((got[0] - lab(img.px[0])[0]).abs() < 1.0, "{got:?}");
        assert!(
            (got[1] - 30.0).abs() < 2.0 && (got[2] + 20.0).abs() < 2.0,
            "{got:?}"
        );
    }
}
