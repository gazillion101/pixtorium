//! OM-22: Cartoon portrait (AI). DCT-Net draws a picture in a cartoon style
//! with two networks that share one file: the **background** network
//! reads the whole picture (any size, padded to a multiple of 16) and draws
//! all of it, and the **head** network reads a 288 by 288 crop of a face,
//! turned upright by the face's eyes, nose and mouth corners, and draws it
//! with more care. Each face's drawing is put over the background's through
//! a soft mask, and the result is enlarged back to the picture's size. A
//! picture without a face is the background network's alone.

use super::{
    CARTOON_3D, CARTOON_ANIME, CARTOON_HANDDRAWN, CARTOON_SKETCH, ModelSpec, err, faces,
    with_session,
};
use crate::core::Image;
use ort::value::Tensor;

/// A style of cartoon: its name in the catalog and its model.
pub struct Style {
    pub id: &'static str,
    pub spec: &'static ModelSpec,
    pub file: &'static str,
}

pub const STYLES: [Style; 4] = [
    Style {
        id: "anime",
        spec: &CARTOON_ANIME,
        file: "cartoon-anime.onnx",
    },
    Style {
        id: "3d",
        spec: &CARTOON_3D,
        file: "cartoon-3d.onnx",
    },
    Style {
        id: "hand_drawn",
        spec: &CARTOON_HANDDRAWN,
        file: "cartoon-handdrawn.onnx",
    },
    Style {
        id: "sketch",
        spec: &CARTOON_SKETCH,
        file: "cartoon-sketch.onnx",
    },
];

pub fn style(id: &str) -> Option<&'static Style> {
    STYLES.iter().find(|s| s.id == id)
}

/// The shorter side the networks read, at most: a larger picture is
/// reduced to it and the drawing enlarged back.
const WORK: usize = 720;
/// The head network's input side.
const BOX: usize = 288;
/// How many faces are drawn with the head network: the largest.
const MAX_FACES: usize = 10;

/// The face's eyes, nose and mouth corners where a face crop wants them
/// (112 pixels square), before the crop is made a little wider than the
/// face (see [`RATIO`]).
const REFERENCE: [[f32; 2]; 5] = [
    [39.294_6, 52.696_3],
    [74.531_8, 52.501_4],
    [57.025_2, 72.736_6],
    [42.549_3, 93.365_5],
    [71.729_9, 93.204_1],
];
/// How much of the crop the face takes.
const RATIO: f32 = 0.75;

/// The mask that fades a face's drawing into the background's: 64 by 64,
/// 255 at the middle of the crop.
const MASK: &[u8; 64 * 64] = include_bytes!("../../assets/cartoon_face_mask.bin");

/// The mask at the point (`u`, `v`) of a crop (0 to [`BOX`]).
fn mask(u: f32, v: f32) -> f32 {
    let (x, y) = (
        (u / BOX as f32 * 64.0 - 0.5).clamp(0.0, 63.0),
        (v / BOX as f32 * 64.0 - 0.5).clamp(0.0, 63.0),
    );
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(63), (y0 + 1).min(63));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let at = |x: usize, y: usize| MASK[y * 64 + x] as f32 / 255.0;
    (at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx) * (1.0 - ty)
        + (at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx) * ty
}

/// The picture's size when its shorter side is at most [`WORK`].
pub fn work_size(w: usize, h: usize) -> (usize, usize) {
    let short = w.min(h);
    if short <= WORK {
        return (w, h);
    }
    let k = WORK as f32 / short as f32;
    (
        ((w as f32 * k).round() as usize).max(1),
        ((h as f32 * k).round() as usize).max(1),
    )
}

/// A map between the picture and a face's crop: `a` and `b` turn and scale,
/// (`tx`, `ty`) move: (x, y) goes to (a x - b y + tx, b x + a y + ty).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similarity {
    pub a: f32,
    pub b: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Similarity {
    pub fn apply(&self, p: [f32; 2]) -> [f32; 2] {
        [
            self.a * p[0] - self.b * p[1] + self.tx,
            self.b * p[0] + self.a * p[1] + self.ty,
        ]
    }
}

/// The turn, scale and shift that bring `from` closest to `to` (least
/// squares over the points).
pub fn similarity(from: &[[f32; 2]], to: &[[f32; 2]]) -> Similarity {
    let n = from.len() as f32;
    let mean = |p: &[[f32; 2]]| {
        let s = p.iter().fold([0.0; 2], |s, q| [s[0] + q[0], s[1] + q[1]]);
        [s[0] / n, s[1] / n]
    };
    let (mf, mt) = (mean(from), mean(to));
    let (mut num_re, mut num_im, mut den) = (0.0, 0.0, 0.0);
    for (f, t) in from.iter().zip(to) {
        let (fx, fy) = (f[0] - mf[0], f[1] - mf[1]);
        let (tx, ty) = (t[0] - mt[0], t[1] - mt[1]);
        num_re += fx * tx + fy * ty;
        num_im += fx * ty - fy * tx;
        den += fx * fx + fy * fy;
    }
    let (a, b) = (num_re / den.max(1e-9), num_im / den.max(1e-9));
    Similarity {
        a,
        b,
        tx: mt[0] - (a * mf[0] - b * mf[1]),
        ty: mt[1] - (b * mf[0] + a * mf[1]),
    }
}

/// The crop's five reference points, where a face of the picture's goes.
fn crop_points() -> [[f32; 2]; 5] {
    REFERENCE.map(|p| {
        [
            ((p[0] - 56.0) * RATIO + 56.0) * BOX as f32 / 112.0,
            ((p[1] - 56.0) * RATIO + 56.0) * BOX as f32 / 112.0,
        ]
    })
}

/// A face's eyes (the irises), nose tip and mouth corners, the picture's
/// left side first, as the head network wants them.
fn five_points(face: &crate::ops::develop::face::Face) -> Option<[[f32; 2]; 5]> {
    let p = &face.points;
    if p.len() < 478 {
        return None;
    }
    Some([p[468], p[473], p[1], p[61], p[291]])
}

/// A pixel of `img` by its position (bilinear), black beyond the edge.
fn sample(img: &Image, x: f32, y: f32) -> [f32; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let at = |xi: f32, yi: f32| -> [f32; 3] {
        if xi < 0.0 || yi < 0.0 || xi >= img.w as f32 || yi >= img.h as f32 {
            [0.0; 3]
        } else {
            img.get(xi as usize, yi as usize).map(|v| v as f32)
        }
    };
    let (a, b, c, d) = (
        at(x0, y0),
        at(x0 + 1.0, y0),
        at(x0, y0 + 1.0),
        at(x0 + 1.0, y0 + 1.0),
    );
    std::array::from_fn(|i| {
        (a[i] * (1.0 - tx) + b[i] * tx) * (1.0 - ty) + (c[i] * (1.0 - tx) + d[i] * tx) * ty
    })
}

/// Runs one of the file's two networks on `img` (blue first, as they read
/// it) and gives its drawing, with the channels in the picture's order.
/// A file with one network (the 3D style's) answers for both.
fn run(style: &Style, background: bool, img: &Image) -> Result<Image, String> {
    let (w, h) = (img.w, img.h);
    let mut input = Vec::with_capacity(w * h * 3);
    for p in &img.px {
        input.extend([p[2] as f32, p[1] as f32, p[0] as f32]);
    }
    with_session(style.spec, style.file, |s| {
        let two = s.inputs().len() > 1;
        let (name, out) = if background && two {
            ("bg_input_image", "bg_output_image")
        } else {
            ("input_image", "output_image")
        };
        let t = Tensor::from_array(([h, w, 3usize], input)).map_err(err)?;
        let res = if two {
            // The network not wanted is given a token picture.
            let other = if background {
                "input_image"
            } else {
                "bg_input_image"
            };
            let dummy =
                Tensor::from_array(([16usize, 16, 3], vec![0f32; 16 * 16 * 3])).map_err(err)?;
            s.run(ort::inputs![name => t, other => dummy])
        } else {
            s.run(ort::inputs![name => t])
        }
        .map_err(err)?;
        let (shape, data) = res[out].try_extract_tensor::<u8>().map_err(err)?;
        if shape.len() != 3 || shape[0] as usize != h || shape[1] as usize != w {
            return Err("the cartoon model answered in an unexpected shape".into());
        }
        let mut drawn = Image::new(w, h, [0; 3]);
        for (p, q) in drawn.px.iter_mut().zip(data.as_chunks::<3>().0) {
            *p = [q[2], q[1], q[0]];
        }
        Ok(drawn)
    })
}

/// The picture padded on the right and below with white to a multiple of
/// 16 on each side (the background network halves it four times).
fn padded(img: &Image) -> Image {
    let (w, h) = (img.w.div_ceil(16) * 16, img.h.div_ceil(16) * 16);
    if (w, h) == (img.w, img.h) {
        return img.clone();
    }
    let mut out = Image::new(w, h, [255; 3]);
    for y in 0..img.h {
        out.row_mut(y)[..img.w].copy_from_slice(img.row(y));
    }
    out
}

/// What [`draw`] did, for the tests.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Report {
    pub faces: usize,
}

/// `img` drawn in `style`, at its own size.
pub fn draw(img: &Image, style: &Style) -> Result<Image, String> {
    super::kept(
        "cartoon",
        super::pixels_key(
            img,
            &[style
                .id
                .bytes()
                .fold(0u64, |a, b| a.wrapping_mul(131).wrapping_add(b as u64))],
        ),
        || draw_run(img, style).map(|(i, _)| i),
    )
}

/// [`draw`], and how many faces it drew with the head network.
pub fn draw_reported(img: &Image, style: &Style) -> Result<(Image, Report), String> {
    draw_run(img, style)
}

fn draw_run(img: &Image, style: &Style) -> Result<(Image, Report), String> {
    if img.w == 0 || img.h == 0 {
        return Err("the picture is empty".into());
    }
    let (ww, wh) = work_size(img.w, img.h);
    let work = if (ww, wh) == (img.w, img.h) {
        img.clone()
    } else {
        crate::ops::transform::resize(img, ww, wh)
    };
    // The background network draws everything.
    let padded = padded(&work);
    let bg = run(style, true, &padded)?;
    let mut res = Image::new(ww, wh, [0; 3]);
    for y in 0..wh {
        res.row_mut(y).copy_from_slice(&bg.row(y)[..ww]);
    }
    // Then each face, with the head network.
    let mut found = faces::cached(&work)?;
    found.sort_by(|a, b| b.width().total_cmp(&a.width()));
    let mut drawn = 0;
    for face in found.iter().take(MAX_FACES) {
        let Some(five) = five_points(face) else {
            continue;
        };
        // The picture to the crop, and back.
        let to_crop = similarity(&five, &crop_points());
        let to_pic = similarity(&crop_points(), &five);
        let mut crop = Image::new(BOX, BOX, [0; 3]);
        for v in 0..BOX {
            for u in 0..BOX {
                let p = to_pic.apply([u as f32, v as f32]);
                let c = sample(&work, p[0], p[1]);
                crop.set(u, v, c.map(|x| (x + 0.5) as u8));
            }
        }
        let head = run(style, false, &crop)?;
        // Where the crop lands in the picture.
        let corners = [
            [0.0, 0.0],
            [BOX as f32, 0.0],
            [0.0, BOX as f32],
            [BOX as f32; 2],
        ]
        .map(|c| to_pic.apply(c));
        let lo = corners
            .iter()
            .fold([f32::MAX; 2], |m, c| [m[0].min(c[0]), m[1].min(c[1])]);
        let hi = corners
            .iter()
            .fold([f32::MIN; 2], |m, c| [m[0].max(c[0]), m[1].max(c[1])]);
        let (x0, y0) = (
            lo[0].floor().max(0.0) as usize,
            lo[1].floor().max(0.0) as usize,
        );
        let (x1, y1) = (
            (hi[0].ceil().max(0.0) as usize).min(ww),
            (hi[1].ceil().max(0.0) as usize).min(wh),
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let q = to_crop.apply([x as f32, y as f32]);
                if q[0] < 0.0 || q[1] < 0.0 || q[0] >= BOX as f32 || q[1] >= BOX as f32 {
                    continue;
                }
                let m = mask(q[0] + 0.5, q[1] + 0.5);
                if m <= 0.0 {
                    continue;
                }
                let h = sample(&head, q[0], q[1]);
                let under = res.get(x, y);
                res.set(
                    x,
                    y,
                    std::array::from_fn(|i| (under[i] as f32 * (1.0 - m) + h[i] * m + 0.5) as u8),
                );
            }
        }
        drawn += 1;
    }
    let out = if (ww, wh) == (img.w, img.h) {
        res
    } else {
        crate::ops::transform::resize(&res, img.w, img.h)
    };
    Ok((out, Report { faces: drawn }))
}

/// `drawn` mixed into `img` by `strength` (0 to 1).
pub fn mix(img: &Image, drawn: &Image, strength: f32) -> Image {
    let mut out = img.clone();
    for (o, d) in out.px.iter_mut().zip(&drawn.px) {
        *o = std::array::from_fn(|c| {
            (o[c] as f32 + (d[c] as f32 - o[c] as f32) * strength).round() as u8
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_picture_is_read_at_720_on_its_short_side() {
        assert_eq!(work_size(640, 480), (640, 480));
        assert_eq!(work_size(720, 5000), (720, 5000));
        assert_eq!(work_size(1440, 2160), (720, 1080));
        assert_eq!(work_size(6000, 4000), (1080, 720));
    }

    #[test]
    fn a_similarity_finds_the_turn_scale_and_shift() {
        let from = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        // Scaled by 2, turned by 90 degrees (x, y) -> (-y, x), moved by (5, 7).
        let to = from.map(|p| [-2.0 * p[1] + 5.0, 2.0 * p[0] + 7.0]);
        let s = similarity(&from, &to);
        assert!((s.a).abs() < 1e-4 && (s.b - 2.0).abs() < 1e-4, "{s:?}");
        for (f, t) in from.iter().zip(&to) {
            let q = s.apply(*f);
            assert!((q[0] - t[0]).abs() < 1e-3 && (q[1] - t[1]).abs() < 1e-3);
        }
        // Noisy points: the best fit, and the crop's own points map to
        // themselves.
        let r = crop_points();
        let id = similarity(&r, &r);
        assert!((id.a - 1.0).abs() < 1e-5 && id.b.abs() < 1e-5);
        assert!(id.tx.abs() < 1e-3 && id.ty.abs() < 1e-3);
    }

    #[test]
    fn the_crop_puts_the_eyes_above_the_mouth_in_the_middle() {
        let r = crop_points();
        assert!(r[0][0] < r[1][0] && r[0][1] < r[2][1] && r[2][1] < r[3][1]);
        let mid = (r[0][0] + r[1][0]) / 2.0;
        assert!((mid - BOX as f32 / 2.0).abs() < 2.0, "{mid}");
        assert!(r.iter().all(|p| p[0] > 0.0 && p[0] < BOX as f32));
    }

    #[test]
    fn the_mask_is_solid_in_the_middle_and_gone_at_the_edge() {
        assert!(mask(144.0, 144.0) > 0.95);
        assert!(mask(0.0, 0.0) < 0.01);
        assert!(mask(144.0, 0.0) < 0.2);
        assert!(mask(0.0, 144.0) < 0.01);
    }

    #[test]
    fn padding_to_16_is_white_on_the_right_and_below() {
        let img = Image::new(20, 17, [10, 20, 30]);
        let p = padded(&img);
        assert_eq!((p.w, p.h), (32, 32));
        assert_eq!(p.get(19, 16), [10, 20, 30]);
        assert_eq!(p.get(20, 0), [255; 3]);
        assert_eq!(p.get(0, 17), [255; 3]);
        let same = Image::new(32, 16, [1, 2, 3]);
        assert_eq!(padded(&same), same);
    }

    #[test]
    fn mixing_by_strength() {
        let img = Image::new(2, 1, [100, 100, 100]);
        let drawn = Image::new(2, 1, [200, 0, 100]);
        assert_eq!(mix(&img, &drawn, 0.0), img);
        assert_eq!(mix(&img, &drawn, 1.0), drawn);
        assert_eq!(mix(&img, &drawn, 0.5).get(0, 0), [150, 50, 100]);
    }

    #[test]
    fn the_five_points_are_found_on_a_full_set_only() {
        use crate::ops::develop::face::Face;
        let mut f = Face {
            points: vec![[1.0, 2.0]; 468],
        };
        assert!(five_points(&f).is_none());
        f.points.resize(478, [3.0, 4.0]);
        assert_eq!(five_points(&f).unwrap()[0], [3.0, 4.0]);
    }

    #[test]
    fn every_style_names_its_file() {
        for s in &STYLES {
            assert!(s.spec.files[0].name == s.file, "{}", s.id);
            assert!(style(s.id).is_some());
        }
        assert!(style("oil").is_none());
    }
}
