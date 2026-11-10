//! OM-21: Outline (AI). TEED (a tiny edge detector, 58 thousand weights)
//! finds where a picture has edges that matter to the eye (the borders of
//! things, not every change of texture); the edges are drawn as ink lines
//! on paper.

use super::{OUTLINE, err, with_session};
use crate::core::{Image, Rect};
use ort::value::Tensor;

/// The longest side the model reads, in pixels: a larger picture is read
/// shrunk to it, so its lines are enlarged with the drawing.
const MAX_SIDE: usize = 1024;
/// A smaller picture is read enlarged to this longest side (the model
/// draws a small picture's edges too fine otherwise).
const MIN_SIDE: usize = 512;
/// The source pixels around a region that are read with it.
const CONTEXT: usize = 32;
/// Reflected pixels around what the model reads, so that its borders
/// (which it draws as lines) fall outside the picture.
const PAD: usize = 16;
/// What the model answers where there is no edge (its output is a sigmoid
/// of a function whose smallest value is a little below zero).
const FLOOR: f32 = 0.438;

/// How much the model's reading of a picture of `w` by `h` is scaled.
fn read_scale(w: usize, h: usize) -> f32 {
    let long = w.max(h) as f32;
    if long > MAX_SIDE as f32 {
        MAX_SIDE as f32 / long
    } else if long < MIN_SIDE as f32 {
        MIN_SIDE as f32 / long
    } else {
        1.0
    }
}

/// `v` pixels scaled by `k`, to a multiple of 8 (at least 64).
fn scaled(v: usize, k: f32) -> usize {
    ((v as f32 * k / 8.0).round() as usize * 8).max(64)
}

/// The size the model reads a picture of `w` by `h` at.
pub fn read_size(w: usize, h: usize) -> (usize, usize) {
    let k = read_scale(w, h);
    (scaled(w, k), scaled(h, k))
}

/// The index `i` reflected into `0..n`.
fn reflect(i: isize, n: usize) -> usize {
    let n = n as isize;
    let mut i = i;
    if n == 1 {
        return 0;
    }
    while i < 0 || i >= n {
        i = if i < 0 { -i } else { 2 * (n - 1) - i };
    }
    i as usize
}

/// `img` with `PAD` pixels of itself reflected around it.
fn padded(img: &Image) -> Image {
    let mut out = Image::new(img.w + 2 * PAD, img.h + 2 * PAD, [0; 3]);
    for y in 0..out.h {
        let sy = reflect(y as isize - PAD as isize, img.h);
        for x in 0..out.w {
            let sx = reflect(x as isize - PAD as isize, img.w);
            out.set(x, y, img.get(sx, sy));
        }
    }
    out
}

/// How strong an edge each pixel of `img` has, 0 (none) to 1 (sure).
fn edges_of(img: &Image) -> Result<Vec<f32>, String> {
    super::kept("outline", super::pixels_key(img, &[]), || run_model(img))
}

fn run_model(img: &Image) -> Result<Vec<f32>, String> {
    let big = padded(img);
    let (w, h) = (big.w, big.h);
    // The model reads blue, green, red, each less its mean, in 0 to 255.
    const MEAN: [f32; 3] = [103.939, 116.779, 123.68];
    let mut input = vec![0f32; 3 * w * h];
    for y in 0..h {
        for x in 0..w {
            let p = big.get(x, y);
            for c in 0..3 {
                input[c * w * h + y * w + x] = p[2 - c] as f32 - MEAN[c];
            }
        }
    }
    let out = with_session(&OUTLINE, "teed.onnx", |s| {
        let t = Tensor::from_array(([1usize, 3, h, w], input)).map_err(err)?;
        let out = s.run(ort::inputs![t]).map_err(err)?;
        let (_, data) = out[0].try_extract_tensor::<f32>().map_err(err)?;
        Ok(data.to_vec())
    })?;
    if out.len() != w * h {
        return Err("the outline model answered in an unexpected shape".into());
    }
    let mut edges = Vec::with_capacity(img.w * img.h);
    for y in PAD..PAD + img.h {
        for x in PAD..PAD + img.w {
            edges.push(((out[y * w + x] - FLOOR) / (1.0 - FLOOR)).clamp(0.0, 1.0));
        }
    }
    Ok(edges)
}

/// The edge strength `e` as ink (0 to 1): nothing below the cut, full a
/// little above it, smooth between. `detail` (0 to 1) lowers the cut: more
/// detail keeps the faint edges, less keeps the sure ones.
fn ink_of(e: f32, detail: f32) -> f32 {
    let cut = 0.6 - 0.55 * detail.clamp(0.0, 1.0);
    let t = ((e - cut) / 0.4).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `plane` (`w` by `h`) with each value the largest of its 3 by 3
/// neighborhood.
fn dilate(plane: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut rows = plane.to_vec();
    for y in 0..h {
        for x in 0..w {
            let a = plane[y * w + x.saturating_sub(1)];
            let b = plane[y * w + (x + 1).min(w - 1)];
            rows[y * w + x] = rows[y * w + x].max(a).max(b);
        }
    }
    let mut out = rows.clone();
    for y in 0..h {
        for x in 0..w {
            let a = rows[y.saturating_sub(1) * w + x];
            let b = rows[(y + 1).min(h - 1) * w + x];
            out[y * w + x] = out[y * w + x].max(a).max(b);
        }
    }
    out
}

/// The ink plane: edges `e` shaped by `detail` and thickened by `weight`
/// (0 to 1, up to three pixels of the model's reading).
fn shaped(e: &[f32], w: usize, h: usize, detail: f32, weight: f32) -> Vec<f32> {
    let mut ink: Vec<f32> = e.iter().map(|&v| ink_of(v, detail)).collect();
    let r = weight.clamp(0.0, 1.0) * 3.0;
    let mut left = r;
    while left > 0.0 {
        let thick = dilate(&ink, w, h);
        if left >= 1.0 {
            ink = thick;
        } else {
            for (a, b) in ink.iter_mut().zip(&thick) {
                *a += (b - *a) * left;
            }
        }
        left -= 1.0;
    }
    ink
}

/// How much paper shows at each pixel of `img` (1 paper, 0 line).
pub fn paper(img: &Image, detail: f32, weight: f32) -> Result<Vec<f32>, String> {
    paper_region(img, img.rect(), detail, weight)
}

/// [`paper`] for the pixels of `roi` only (row by row, `roi.w` by `roi.h`).
/// The model reads the region with [`CONTEXT`] pixels around it at the
/// scale the whole picture is read at, so the lines are as heavy whatever
/// the region.
pub fn paper_region(img: &Image, roi: Rect, detail: f32, weight: f32) -> Result<Vec<f32>, String> {
    let (w, h) = (img.w, img.h);
    if w == 0 || h == 0 || roi.w == 0 || roi.h == 0 {
        return Err("the picture is empty".into());
    }
    let k = read_scale(w, h);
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
    let ink = shaped(&edges_of(&small)?, ww, hh, detail, weight);
    let plane = resized(&ink, ww, hh, around.w, around.h);
    let mut out = Vec::with_capacity(roi.w * roi.h);
    for y in roi.y - y0..roi.y - y0 + roi.h {
        let row = y * around.w + roi.x - x0;
        out.extend(
            plane[row..row + roi.w]
                .iter()
                .map(|v| 1.0 - v.clamp(0.0, 1.0)),
        );
    }
    Ok(out)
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

/// The outline: each pixel between `ink` (a line) and `paper_color` (none)
/// by `paper`, mixed with the picture by `strength` (0 to 1).
pub fn apply(
    img: &Image,
    paper: &[f32],
    ink: [u8; 3],
    paper_color: [u8; 3],
    strength: f32,
) -> Image {
    super::lineart::apply(img, paper, ink, paper_color, strength)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_reads_between_512_and_1024_in_multiples_of_8() {
        for (w, h) in [
            (6000, 4000),
            (1024, 768),
            (100, 100),
            (5, 3000),
            (4000, 4000),
            (700, 300),
        ] {
            let (a, b) = read_size(w, h);
            assert!(a % 8 == 0 && b % 8 == 0 && a >= 64 && b >= 64, "{w}x{h}");
            assert!(a.max(b) <= 1024, "{w}x{h}: {a}x{b}");
        }
        assert_eq!(read_size(1024, 768), (1024, 768));
        assert_eq!(read_size(6000, 4000), (1024, 680));
        assert_eq!(read_size(100, 100), (512, 512));
    }

    #[test]
    fn reflection_stays_inside_and_mirrors() {
        assert_eq!(reflect(-1, 10), 1);
        assert_eq!(reflect(-3, 10), 3);
        assert_eq!(reflect(10, 10), 8);
        assert_eq!(reflect(12, 10), 6);
        assert_eq!(reflect(4, 10), 4);
        assert_eq!(reflect(-5, 1), 0);
        assert_eq!(reflect(-20, 3), 0);
        let mut img = Image::new(4, 3, [0; 3]);
        for (i, p) in img.px.iter_mut().enumerate() {
            *p = [i as u8; 3];
        }
        let p = padded(&img);
        assert_eq!((p.w, p.h), (4 + 2 * PAD, 3 + 2 * PAD));
        assert_eq!(p.get(PAD, PAD), img.get(0, 0));
        assert_eq!(p.get(PAD - 1, PAD), img.get(1, 0));
        assert_eq!(p.get(PAD + 4, PAD + 3), img.get(2, 1));
    }

    #[test]
    fn detail_keeps_fainter_edges() {
        assert_eq!(ink_of(0.0, 1.0), 0.0);
        assert_eq!(ink_of(1.0, 0.0), 1.0);
        assert_eq!(ink_of(0.6, 0.0), 0.0);
        // A middling edge is drawn at high detail and dropped at low.
        assert!(ink_of(0.3, 1.0) > 0.5);
        assert_eq!(ink_of(0.3, 0.0), 0.0);
        // More detail never draws less.
        for i in 0..=20 {
            let e = i as f32 / 20.0;
            assert!(ink_of(e, 0.8) >= ink_of(e, 0.3));
        }
    }

    #[test]
    fn weight_thickens_a_line() {
        let (w, h) = (9, 9);
        let mut e = vec![0.0; w * h];
        for y in 0..h {
            e[y * w + 4] = 1.0;
        }
        let width = |weight: f32| {
            shaped(&e, w, h, 1.0, weight)[4 * w..5 * w]
                .iter()
                .sum::<f32>()
        };
        assert_eq!(width(0.0), 1.0);
        assert!((width(1.0 / 3.0) - 3.0).abs() < 1e-5);
        assert!((width(2.0 / 3.0) - 5.0).abs() < 1e-5);
        assert!((width(0.5) - 4.0).abs() < 1e-5);
        assert!(width(1.0) >= 7.0);
    }

    #[test]
    fn a_picture_of_nothing_is_an_error() {
        let img = Image::new(0, 0, [0; 3]);
        assert!(paper(&img, 0.5, 0.0).is_err());
    }
}
