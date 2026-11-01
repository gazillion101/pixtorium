//! OM-13: Line drawing (AI). Informative Drawings turns a photograph into
//! a pen drawing: its fine style reads a picture of any size, its bold
//! style one of 512 by 512 pixels (the picture is squeezed to a square for
//! it and the drawing stretched back).

use super::{LINEART, err, with_session};
use crate::core::{Image, Rect};
use ort::value::Tensor;

/// The longest side the fine style reads, in pixels.
const FINE_SIDE: usize = 1024;
/// The bold style's side.
const BOLD_SIDE: usize = 512;

/// The side of the picture the fine style reads: at most [`FINE_SIDE`] on
/// the longest side, each a multiple of 8 (the model halves it three times).
pub fn fine_size(w: usize, h: usize) -> (usize, usize) {
    let k = fine_scale(w, h);
    (scaled(w, k), scaled(h, k))
}

/// How much the fine style shrinks a picture of `w` by `h`.
fn fine_scale(w: usize, h: usize) -> f32 {
    (FINE_SIDE as f32 / w.max(h) as f32).min(1.0)
}

/// `v` pixels shrunk by `k`, to a multiple of 8 (at least 64).
fn scaled(v: usize, k: f32) -> usize {
    ((v as f32 * k / 8.0).round() as usize * 8).max(64)
}

/// The source pixels around a region the fine style reads with it.
const CONTEXT: usize = 64;

fn run(model: &'static str, img: &Image) -> Result<Vec<f32>, String> {
    super::kept(
        "lineart",
        super::pixels_key(img, &[model.len() as u64]),
        || run_model(model, img),
    )
}

fn run_model(model: &'static str, img: &Image) -> Result<Vec<f32>, String> {
    let (w, h) = (img.w, img.h);
    let mut input = vec![0f32; 3 * w * h];
    for y in 0..h {
        for x in 0..w {
            let p = img.get(x, y);
            for c in 0..3 {
                input[c * w * h + y * w + x] = p[c] as f32 / 255.0;
            }
        }
    }
    let out = with_session(&LINEART, model, |s| {
        let t = Tensor::from_array(([1usize, 3, h, w], input)).map_err(err)?;
        let out = s.run(ort::inputs![t]).map_err(err)?;
        let (_, data) = out[0].try_extract_tensor::<f32>().map_err(err)?;
        Ok(data.to_vec())
    })?;
    if out.len() != w * h {
        return Err("the line drawing model answered in an unexpected shape".into());
    }
    Ok(out)
}

/// Steepens the middle of the range: 0.3 and below is ink, 0.7 and above is
/// paper, smooth between.
fn crisp(v: f32) -> f32 {
    let t = ((v - 0.3) / 0.4).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A gray plane (0 to 1) of `w` by `h` as `w2` by `h2`.
fn resized(plane: &[f32], w: usize, h: usize, w2: usize, h2: usize) -> Vec<f32> {
    if (w, h) == (w2, h2) {
        return plane.to_vec();
    }
    let mut g = Image::new(w, h, [0; 3]);
    for (p, v) in g.px.iter_mut().zip(plane) {
        *p = [(v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8; 3];
    }
    crate::ops::transform::resize(&g, w2, h2)
        .px
        .iter()
        .map(|p| p[0] as f32 / 255.0)
        .collect()
}

/// How much paper shows at each pixel of `img` (1 paper, 0 line), in the
/// bold style or the fine one.
pub fn paper(img: &Image, bold: bool) -> Result<Vec<f32>, String> {
    paper_region(img, img.rect(), bold)
}

/// [`paper`] for the pixels of `roi` only (row by row, `roi.w` by `roi.h`).
/// The fine style reads the region with [`CONTEXT`] pixels around it, at the
/// scale the whole picture is drawn at, so its lines are as heavy as the
/// whole picture's; the bold style reads the whole picture at 512 by 512
/// (it cannot do less) and gives the region of that.
pub fn paper_region(img: &Image, roi: Rect, bold: bool) -> Result<Vec<f32>, String> {
    let (w, h) = (img.w, img.h);
    if w == 0 || h == 0 || roi.w == 0 || roi.h == 0 {
        return Err("the picture is empty".into());
    }
    let cut = |plane: &[f32], pw: usize, at: Rect| -> Vec<f32> {
        let mut out = Vec::with_capacity(at.w * at.h);
        for y in at.y..at.y + at.h {
            out.extend_from_slice(&plane[y * pw + at.x..y * pw + at.x + at.w]);
        }
        out
    };
    if bold {
        let small = crate::ops::transform::resize(img, BOLD_SIDE, BOLD_SIDE);
        let out = run("informative-drawings-contour-512.onnx", &small)?;
        // The 512-pixel drawing is enlarged smoothly, which softens its
        // heavy contours: a steep curve through the middle makes them
        // crisp again.
        let plane: Vec<f32> = resized(&out, BOLD_SIDE, BOLD_SIDE, w, h)
            .into_iter()
            .map(crisp)
            .collect();
        return Ok(cut(&plane, w, roi));
    }
    let k = fine_scale(w, h);
    let (x0, y0) = (roi.x.saturating_sub(CONTEXT), roi.y.saturating_sub(CONTEXT));
    let around = Rect {
        x: x0,
        y: y0,
        w: (roi.x + roi.w + CONTEXT).min(w) - x0,
        h: (roi.y + roi.h + CONTEXT).min(h) - y0,
    };
    let (ww, hh) = (scaled(around.w, k), scaled(around.h, k));
    let part = img.crop(around);
    let small = if (ww, hh) == (part.w, part.h) {
        part
    } else {
        crate::ops::transform::resize(&part, ww, hh)
    };
    let out = run("informative-drawings-fine.onnx", &small)?;
    let plane = resized(&out, ww, hh, around.w, around.h);
    Ok(cut(
        &plane,
        around.w,
        Rect {
            x: roi.x - x0,
            y: roi.y - y0,
            w: roi.w,
            h: roi.h,
        },
    ))
}

/// The drawing: each pixel between `ink` (a line) and `paper_color` (none)
/// by `paper`, mixed with the picture by `strength` (0 to 1).
pub fn apply(
    img: &Image,
    paper: &[f32],
    ink: [u8; 3],
    paper_color: [u8; 3],
    strength: f32,
) -> Image {
    let mut out = img.clone();
    for (o, (p, a)) in out.px.iter_mut().zip(img.px.iter().zip(paper)) {
        let a = a.clamp(0.0, 1.0);
        *o = std::array::from_fn(|c| {
            let drawn = ink[c] as f32 + (paper_color[c] as f32 - ink[c] as f32) * a;
            (p[c] as f32 + (drawn - p[c] as f32) * strength).round() as u8
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fine_style_reads_at_most_1024_in_multiples_of_8() {
        for (w, h) in [
            (6000, 4000),
            (1024, 768),
            (100, 100),
            (5, 3000),
            (4000, 4000),
        ] {
            let (a, b) = fine_size(w, h);
            assert!(
                a % 8 == 0 && b % 8 == 0 && a >= 64 && b >= 64,
                "{w}x{h}: {a}x{b}"
            );
            assert!(a.max(b) <= 1024, "{w}x{h}: {a}x{b}");
        }
        assert_eq!(fine_size(1024, 768), (1024, 768));
        assert_eq!(fine_size(6000, 4000), (1024, 680));
    }

    #[test]
    fn crisp_keeps_the_ends_and_steepens_the_middle() {
        assert_eq!(crisp(0.0), 0.0);
        assert_eq!(crisp(1.0), 1.0);
        assert_eq!(crisp(0.3), 0.0);
        assert_eq!(crisp(0.7), 1.0);
        assert!((crisp(0.5) - 0.5).abs() < 1e-6);
        assert!(crisp(0.4) < 0.4 && crisp(0.6) > 0.6);
    }

    #[test]
    fn ink_and_paper_by_strength() {
        let img = Image::new(2, 1, [100, 120, 140]);
        let paper = [0.0, 1.0];
        let full = apply(&img, &paper, [10, 20, 30], [250, 240, 230], 1.0);
        assert_eq!(full.px, vec![[10, 20, 30], [250, 240, 230]]);
        let none = apply(&img, &paper, [10, 20, 30], [250, 240, 230], 0.0);
        assert_eq!(none.px, img.px);
        let half = apply(&img, &paper, [0, 0, 0], [200, 200, 200], 0.5);
        assert_eq!(half.px[0], [50, 60, 70]);
        assert_eq!(half.px[1], [150, 160, 170]);
    }
}
